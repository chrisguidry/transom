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
    reader: Option<String>,
    can_reply: bool,
    can_withdraw: bool,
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
    let label_of = |key: &str| {
        choices
            .iter()
            .find(|choice| choice.key == key)
            .map_or(key.to_owned(), |choice| choice.label.clone())
    };
    let reply = exchange["reply"].as_object().map(|reply| ReplyPage {
        by: reply.get("by_name").and_then(Value::as_str).map_or_else(
            || reply.get("by").map(text).unwrap_or_default(),
            str::to_owned,
        ),
        when: when(reply.get("at").unwrap_or(&Value::Null)),
        choice: reply.get("choice").and_then(Value::as_str).map(label_of),
        text: reply.get("text").and_then(Value::as_str).map(str::to_owned),
    });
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
        reader: role.recipient.then(|| me.to_owned()),
        can_reply: exchange["replyable"] == true,
        can_withdraw: role.sender && (open || state == "pending"),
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
