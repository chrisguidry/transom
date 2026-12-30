//! The pages: each builds what its template shows from the same JSON view
//! of an exchange that the API returns, so a page never shows what the
//! API would not.

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use serde_json::Value;

pub(crate) use super::exchange_page::{Role, exchange};
use super::inbox::Inbox;
use super::{markdown, qr};
use crate::app::Failure;
use crate::push::devices::{Device, Wake};
use crate::signin::app::AppSignIn;

pub(super) fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// A time as a page says it in full, `Thu, Nov 5 at 17:29 UTC`, with the
/// RFC 3339 time it came from, which the page's script says again in the
/// browser's own time zone and clock.
pub(crate) struct LongWhen {
    pub(crate) iso: String,
    pub(crate) text: String,
}

pub(super) fn when(value: &Value) -> LongWhen {
    let iso = text(value);
    let text = iso.parse::<jiff::Timestamp>().map_or_else(
        |_| iso.clone(),
        |at| at.strftime("%a, %b %-d at %H:%M UTC").to_string(),
    );
    LongWhen { iso, text }
}

/// Where an exchange in `state` stands, in words, as its page says it, or
/// nothing while it is open. The reply, when there is one, says the rest.
pub(super) fn standing(state: &str, question: bool) -> Option<&'static str> {
    match state {
        "pending" => Some("Waiting to be accepted"),
        "replied" => Some("Answered"),
        "expired" if question => Some("Expired unanswered"),
        "expired" => Some("Expired"),
        "withdrawn" => Some("Withdrawn"),
        "declined" => Some("Declined"),
        "replaced" => Some("Replaced by a newer message"),
        "ended" => Some("Ended"),
        _ => None,
    }
}

/// What a message is called in a list: its summary, or the first line of
/// its body without its Markdown, cut at 80 characters.
pub(super) fn title(message: &Value) -> String {
    let summary = text(&message["summary"]);
    if !summary.is_empty() {
        return summary;
    }
    let line = markdown::first_line(message["body"].as_str().unwrap_or_default());
    let mut title: String = line.chars().take(80).collect();
    if line.chars().count() > 80 {
        title.push('…');
    }
    title
}

pub(super) fn page(template: &impl Template) -> Result<Response, Failure> {
    let html = template
        .render()
        .map_err(|error| Failure::new(StatusCode::INTERNAL_SERVER_ERROR, error))?;
    Ok(Html(html).into_response())
}

/// Up to two letters for a circle that stands in for a missing picture:
/// the first letter of each of the first two words of a name, where a
/// handle's words are split at its dots and hyphens.
pub(super) fn initials(name: &str) -> String {
    let initials: String = name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '.')
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if initials.is_empty() {
        "?".to_owned()
    } else {
        initials
    }
}

/// A picture's URL as a page loads it, from the page's own origin: the
/// page's Content Security Policy allows images from nowhere else, and
/// the browser may have reached transom by another name than its public
/// URL.
pub(super) fn same_origin(url: &str) -> String {
    url::Url::parse(url).map_or_else(
        |_| url.to_owned(),
        |url| url[url::Position::BeforePath..].to_owned(),
    )
}

/// A party to an exchange, as a page shows it: by its display name, or
/// its handle when it has none, and by its picture, or its initials.
#[derive(Clone)]
pub(crate) struct Party {
    pub(super) handle: String,
    pub(super) name: String,
    /// Whether the name is a display name, which the exchange page shows
    /// the handle beside.
    pub(super) named: bool,
    pub(super) picture: Option<String>,
    pub(super) initials: String,
}

impl Party {
    /// The party the exchange view names under `field`.
    pub(super) fn of(exchange: &Value, field: &str) -> Self {
        let handle = text(&exchange[field]);
        let display_name = exchange[format!("{field}_name")].as_str();
        let name = display_name.unwrap_or(&handle).to_owned();
        Self {
            initials: initials(name.trim_start_matches('@')),
            named: display_name.is_some(),
            picture: exchange[format!("{field}_picture")]
                .as_str()
                .map(same_origin),
            handle,
            name,
        }
    }

    /// The party that an identity's own JSON, `described`, is of.
    pub(super) fn described(described: &Value) -> Self {
        let named = described["display_name"].as_str();
        let handle = format!("@{}", text(&described["name"]));
        let name = named.unwrap_or(&handle).to_owned();
        Self {
            initials: initials(name.trim_start_matches('@')),
            named: named.is_some(),
            picture: described["picture"].as_str().map(same_origin),
            handle,
            name,
        }
    }

    /// Its handle without the `@`.
    pub(super) fn bare(&self) -> &str {
        self.handle.trim_start_matches('@')
    }
}

/// The badge a message's disposition puts on the upper right of its
/// sender's picture, which stays when the message is read, so a list of
/// messages shows at a glance which are problems, which resolved, and
/// which ask something. An informational message has none. The Android
/// app draws the same glyphs from the same paths, in `Badge.kt`.
#[derive(Clone, Copy)]
pub(crate) struct Badge {
    /// The disposition, which the stylesheet colors the badge by.
    pub(crate) class: &'static str,
    /// What a screen reader says for the badge.
    pub(crate) word: &'static str,
    /// The glyph as SVG path data, a stroke in a box of 12 units.
    pub(crate) glyph: &'static str,
}

impl Badge {
    pub(super) fn of(message: &Value) -> Option<Self> {
        let (class, word, glyph) = match message["disposition"].as_str()? {
            "problem" => ("problem", "Problem", "M6 2.9v3.9M6 9.1h.01"),
            "resolved" => ("resolved", "Resolved", "M3.2 6.3l1.9 1.9 3.7-4.1"),
            "question" => (
                "question",
                "Question",
                "M4.3 4.7a1.75 1.75 0 1 1 2.6 1.5c-.6.35-.9.7-.9 1.2M6 9.5h.01",
            ),
            _ => return None,
        };
        Some(Self { class, word, glyph })
    }
}

#[derive(Template)]
#[template(path = "inbox.html")]
struct InboxPage {
    me: Option<String>,
    /// The viewer, whose read state the page shows and marks.
    reader: String,
    name: String,
    inbox: Inbox,
    /// The ids Mark all read marks, as the form sends them.
    unread_ids: Vec<String>,
    /// The ids Ongoing's own Mark all read marks.
    ongoing_ids: Vec<String>,
}

/// An identity's list, as `inbox::inbox` sorts it: what waits on the
/// viewer, then what is going on, then what the viewer has not read, then
/// everything earlier.
pub(crate) fn inbox(me: &str, name: &str, exchanges: &[Value]) -> Result<Response, Failure> {
    let inbox = super::inbox::inbox(exchanges, &format!("@{me}"), jiff::Timestamp::now());
    page(&InboxPage {
        me: Some(me.to_owned()),
        reader: me.to_owned(),
        name: name.to_owned(),
        unread_ids: inbox.unread_ids().into_iter().map(str::to_owned).collect(),
        ongoing_ids: inbox
            .unread_ongoing_ids()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        inbox,
    })
}

#[derive(Template)]
#[template(path = "members.html")]
struct MembersPage {
    me: Option<String>,
    group: String,
    members: Vec<String>,
}

pub(crate) fn members(me: &str, group: &str, members: Vec<String>) -> Result<Response, Failure> {
    page(&MembersPage {
        me: Some(me.to_owned()),
        group: group.to_owned(),
        members,
    })
}

pub(crate) struct DeviceRow {
    id: String,
    name: String,
    wakes: &'static str,
}

#[derive(Template)]
#[template(path = "devices.html")]
struct DevicesPage {
    me: Option<String>,
    name: String,
    devices: Vec<DeviceRow>,
    server: String,
    qr: Option<String>,
    /// Whether this server can pair a device that has no browser.
    pairs: bool,
}

/// The identity's devices, each with how it wakes, and the code a phone
/// scans to learn the server's address. The address is all the code
/// holds: the app signs in through the server as a browser does.
pub(crate) fn devices(
    me: &str,
    devices: Vec<(String, Device)>,
    server: String,
    pairs: bool,
) -> Result<Response, Failure> {
    let mut devices: Vec<DeviceRow> = devices
        .into_iter()
        .map(|(id, device)| DeviceRow {
            id,
            name: device.name,
            wakes: match device.wake {
                Wake::WebPush(_) => "Web Push",
                Wake::Connection(_) => "Direct connection",
                Wake::Fcm(_) => "Google Play services",
            },
        })
        .collect();
    devices.sort_by(|one, other| (&one.name, &one.id).cmp(&(&other.name, &other.id)));
    page(&DevicesPage {
        me: Some(me.to_owned()),
        name: me.to_owned(),
        devices,
        qr: qr::svg(&server, "A QR code of this address"),
        server,
        pairs,
    })
}

#[derive(Template)]
#[template(path = "pairing.html")]
struct PairingPage {
    me: Option<String>,
    name: String,
    qr: Option<String>,
}

/// The code that signs a device in as `me`, which holds `text`. The text
/// is a secret, so the page shows it only as the code.
pub(crate) fn pairing(me: &str, text: &str) -> Result<Response, Failure> {
    page(&PairingPage {
        me: Some(me.to_owned()),
        name: me.to_owned(),
        qr: qr::svg(text, "A QR code that signs a device in"),
    })
}

pub(crate) struct IssuerLink {
    name: String,
    label: String,
}

#[derive(Template)]
#[template(path = "login.html")]
struct Login {
    me: Option<String>,
    issuers: Vec<IssuerLink>,
    next: String,
    app: Option<AppSignIn>,
}

pub(crate) fn login(
    issuers: Vec<(String, String)>,
    next: &str,
    app: Option<AppSignIn>,
) -> Result<Response, Failure> {
    page(&Login {
        me: None,
        issuers: issuers
            .into_iter()
            .map(|(name, label)| IssuerLink { name, label })
            .collect(),
        next: next.to_owned(),
        app,
    })
}
