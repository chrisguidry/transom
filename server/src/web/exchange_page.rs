//! An exchange's page: its current revision, its reply or the form that
//! answers it, and what its viewer may do with it, from the same JSON
//! view of an exchange that the API returns.

use askama::Template;
use axum::response::Response;
use serde_json::Value;

use super::markdown;
use super::ongoing::Situation;
use super::pages::{Badge, LongWhen, Party, page, same_origin, standing, text, title, when};
use crate::app::Failure;

pub(crate) struct ChoicePage {
    key: String,
    label: String,
    description: String,
}

pub(crate) struct ReplyPage {
    by: String,
    when: LongWhen,
    choice: Option<String>,
    /// Its text, rendered as HTML.
    text: Option<String>,
}

#[derive(Template)]
#[template(path = "exchange.html")]
struct ExchangePage {
    me: Option<String>,
    id: String,
    summary: String,
    body: String,
    /// The images the body did not place: each one's name and URL.
    images: Vec<(String, String)>,
    links: Vec<(String, String)>,
    from: Party,
    to: Party,
    badge: Option<Badge>,
    when: LongWhen,
    /// Where the exchange stands, in words, unless it is still open.
    standing: Option<&'static str>,
    reply: Option<ReplyPage>,
    choices: Vec<ChoicePage>,
    prompt: String,
    /// The viewer, when loading the page reads the exchange.
    reader: Option<String>,
    /// Where the page reads someone else's answer to what the viewer asked,
    /// once the viewer can see it.
    answered: Option<String>,
    can_reply: bool,
    can_withdraw: bool,
    /// What a message held for consent waits for, as its sender reads it.
    held: Option<String>,
    /// The handle of the other party, when the viewer can write to it.
    write_to: Option<String>,
    /// What the confirmation of End asks, when the viewer may end the
    /// exchange: whom it ends for.
    end_for: Option<String>,
    live: bool,
    /// The revision a reply answers, for an ongoing exchange.
    revision: Option<u64>,
    /// What the page says of an ongoing exchange.
    situation: Option<Situation>,
    /// When its latest revision was written, once it has more than one.
    updated: Option<LongWhen>,
}

/// What the viewer may do with an exchange.
pub(crate) struct Role {
    pub(crate) recipient: bool,
    pub(crate) sender: bool,
    /// Whether it is the sender, and someone else's reply is news to it.
    pub(crate) told: bool,
    /// The handle of the exchange's other party, when it can write to them.
    pub(crate) write_to: Option<String>,
}

/// Whom ending `exchange` ends it for, as its confirmation asks, when
/// `me` may end it: any recipient or member, and its sender, while it
/// goes on, or while it waits for consent for its sender.
fn end_for(exchange: &Value, role: &Role) -> Option<String> {
    let state = exchange["state"].as_str().unwrap_or_default();
    let endable = state == "open" || (role.sender && state == "pending");
    if exchange["ongoing"] != true || !endable || !(role.recipient || role.sender) {
        return None;
    }
    let to = text(&exchange["to"]);
    Some(if exchange["to_group"] == true {
        format!("End for everyone in {to}?")
    } else {
        format!("End for {to}?")
    })
}

/// The reply `exchange` has, a choice in it by its label among `choices`.
fn reply(exchange: &Value, choices: &[ChoicePage]) -> Option<ReplyPage> {
    let reply = exchange["reply"].as_object()?;
    let label_of = |key: &str| {
        choices
            .iter()
            .find(|choice| choice.key == key)
            .map_or(key.to_owned(), |choice| choice.label.clone())
    };
    Some(ReplyPage {
        by: reply.get("by_name").and_then(Value::as_str).map_or_else(
            || reply.get("by").map(text).unwrap_or_default(),
            str::to_owned,
        ),
        when: when(reply.get("at").unwrap_or(&Value::Null)),
        choice: reply.get("choice").and_then(Value::as_str).map(label_of),
        text: reply
            .get("text")
            .and_then(Value::as_str)
            .map(markdown::render_reply),
    })
}

pub(crate) fn exchange(me: &str, exchange: &Value, role: &Role) -> Result<Response, Failure> {
    let message = &exchange["message"];
    let id = text(&exchange["id"]);
    // Each attachment's URL names its revision, since attachments are
    // served as immutable, so the page takes it from the view.
    let attached: Vec<(String, String)> = message["attachments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|attachment| {
            let name = text(&attachment["name"]);
            (name, same_origin(&text(&attachment["url"])))
        })
        .collect();
    let (body, shown) =
        markdown::render_with(message["body"].as_str().unwrap_or_default(), &attached);
    // The images the body did not place are shown after it.
    let images = attached
        .into_iter()
        .filter(|(name, _)| !shown.contains(name))
        .collect();
    let state = text(&exchange["state"]);
    let choices: Vec<ChoicePage> = message["choices"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|choice| ChoicePage {
            key: choice["id"]
                .as_str()
                .unwrap_or(choice["label"].as_str().unwrap_or_default())
                .to_owned(),
            label: text(&choice["label"]),
            description: markdown::render(choice["description"].as_str().unwrap_or_default()),
        })
        .collect();
    let reply = reply(exchange, &choices);
    let links = message["link"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|link| {
            let href = text(&link["href"]);
            let label = match (link["title"].as_str(), link["rel"].as_str()) {
                (Some(title), _) => title.to_owned(),
                (None, Some(rel)) => format!("{rel}: {href}"),
                (None, None) => href.clone(),
            };
            (href, label)
        })
        .collect();
    let open = state == "open";
    let ongoing = exchange["ongoing"] == true;
    let situation = super::ongoing::situation(exchange, None, jiff::Timestamp::now());
    page(&ExchangePage {
        me: Some(me.to_owned()),
        answered: role.told.then(|| format!("/exchanges/{id}/@{me}")),
        id,
        summary: title(message),
        body,
        images,
        links,
        from: Party::of(exchange, "from"),
        to: Party::of(exchange, "to"),
        badge: Badge::of(message),
        when: when(&exchange[if ongoing { "started" } else { "created" }]),
        prompt: message["prompt"]
            .as_str()
            .filter(|prompt| !prompt.is_empty())
            .unwrap_or("Add a note, if you like")
            .to_owned(),
        reader: (role.recipient && !role.told).then(|| me.to_owned()),
        can_reply: exchange["replyable"] == true,
        can_withdraw: role.sender && (open || state == "pending"),
        held: (role.sender && state == "pending").then(|| {
            let to = Party::of(exchange, "to").name;
            format!("Your message waits until {to} allows you.")
        }),
        write_to: role.write_to.clone(),
        end_for: end_for(exchange, role),
        live: open || state == "pending",
        revision: ongoing.then(|| exchange["revision"].as_u64()).flatten(),
        updated: (exchange["revision"].as_u64().unwrap_or(1) > 1)
            .then(|| when(&exchange["updated"])),
        // The situation says how an ongoing exchange ended.
        standing: standing(&state, exchange["question"] == true).filter(|_| {
            situation
                .as_ref()
                .is_none_or(|situation| situation.ending.is_none())
        }),
        situation,
        reply,
        choices,
    })
}
