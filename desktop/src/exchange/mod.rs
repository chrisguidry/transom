//! An exchange as the server describes it: the sender's message and, once
//! there is one, the reply. `GET /exchanges/{id}`, the list at
//! `/@{name}/exchanges`, and its live feed all give this shape.

pub mod describe;
pub mod markdown;
pub mod screen;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// transom's own identity, which sends consent requests and invitations.
pub const TRANSOM: &str = "@transom";

/// `ended_by` for an ongoing exchange whose lease ran out.
pub const DEADLINE: &str = "deadline";

/// One exchange. `from` and `to` are names with their `@`. `url` is
/// absolute only when the server knows its public URL. `read` is this
/// person's private read state, which the list gives to the exchange's
/// recipients, and to its sender once someone else has replied.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Exchange {
    pub id: String,
    pub url: String,
    pub state: State,
    pub question: bool,
    pub from: String,
    pub to: String,
    pub created: Timestamp,
    pub message: Message,
    #[serde(default)]
    pub reply: Option<Reply>,
    #[serde(default)]
    pub expires: Option<Timestamp>,
    #[serde(default)]
    pub read: Option<bool>,
    #[serde(default)]
    pub from_name: Option<String>,
    #[serde(default)]
    pub from_picture: Option<String>,
    #[serde(default)]
    pub to_name: Option<String>,
    #[serde(default)]
    pub to_picture: Option<String>,
    /// Whether `to` names a group, whose every member an end reaches.
    #[serde(default)]
    pub to_group: bool,
    /// The exchange with the same key that this one ended as `replaced`.
    #[serde(default)]
    pub replaces: Option<String>,
    /// How many times the server has shown an urgent exchange again
    /// while it went unread.
    #[serde(default)]
    pub repeats: u32,
    /// Whether the exchange waits on this person's answer, and whether
    /// this person may reply to it, as the server decides. A server that
    /// predates them sends neither, and the inbox decides for itself.
    #[serde(default)]
    pub waiting: Option<bool>,
    #[serde(default)]
    pub replyable: Option<bool>,
    /// Whether this is about a situation that lasts until it ends, which
    /// the fields after it describe. A server that predates ongoing
    /// exchanges sends none of them, and each reads as an exchange that
    /// is not ongoing.
    #[serde(default)]
    pub ongoing: bool,
    #[serde(default)]
    pub started: Option<Timestamp>,
    #[serde(default)]
    pub updated: Option<Timestamp>,
    /// 1 at the start, and one more for each update, end, and lapsed
    /// reply.
    #[serde(default = "first")]
    pub revision: u64,
    /// The known end its sender gave, which stays after the end.
    #[serde(default)]
    pub until: Option<Timestamp>,
    #[serde(default)]
    pub ended: Option<Timestamp>,
    /// `sender`, `deadline`, or the handle of the recipient who ended it.
    #[serde(default)]
    pub ended_by: Option<String>,
    /// The latest revision that made a sound, and when it was written.
    #[serde(default = "first")]
    pub alerted: u64,
    #[serde(default)]
    pub alerted_at: Option<Timestamp>,
}

fn first() -> u64 {
    1
}

impl Exchange {
    /// The disposition the exchange's badge shows: the one the server
    /// gives, which turns a problem resolved when someone ends it.
    pub fn disposition(&self) -> Disposition {
        self.message.disposition.unwrap_or(if self.question {
            Disposition::Question
        } else {
            Disposition::Informational
        })
    }

    /// Whether this copy may replace `kept`, the one held before it. A
    /// copy of an earlier revision never does, since a change stream and
    /// an answer to a request can arrive in either order.
    pub fn supersedes(&self, kept: &Exchange) -> bool {
        self.revision >= kept.revision
    }

    /// When the latest revision was written, which the inbox sorts and
    /// dates rows by. An exchange that is not ongoing has one revision.
    pub fn updated(&self) -> Timestamp {
        self.updated.unwrap_or(self.created)
    }

    /// When the situation started, which its sender may have given.
    pub fn started(&self) -> Timestamp {
        self.started.unwrap_or(self.created)
    }

    /// Whether this is an ongoing exchange that has not ended.
    pub fn going_on(&self) -> bool {
        self.ongoing && self.state == State::Open
    }

    /// Whether its sound rose to urgent with an update, so the inbox says
    /// when.
    pub fn rose_to_urgent(&self) -> Option<Timestamp> {
        let urgent = self.going_on() && self.message.urgency == Urgency::Urgent;
        (urgent && self.alerted > 1).then(|| self.alerted_at.unwrap_or(self.updated()))
    }

    /// The handle of the party that is not `me`: whom `me` sent to, or
    /// who sent it.
    pub fn other(&self, me: &str) -> &str {
        if self.from == me {
            &self.to
        } else {
            &self.from
        }
    }

    /// The sender as clients show it: its display name, or its handle.
    pub fn sender(&self) -> &str {
        self.from_name.as_deref().unwrap_or(&self.from)
    }
}

/// Where an exchange stands: `pending` → `open` → one of the final
/// states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Held while the recipient decides whether to accept its sender.
    Pending,
    Open,
    Replied,
    Expired,
    Withdrawn,
    Declined,
    /// Ended by a later message from the same sender, to the same
    /// recipient, with the same key.
    Replaced,
    /// An ongoing situation that is over.
    Ended,
    /// A state from a later server. Each rule that looks for `Open` or
    /// `Pending` reads it as final, so the exchange shows as closed
    /// rather than failing the whole list or the feed's event.
    #[serde(other)]
    Unknown,
}

/// The recipient's leg: a choice, text, or both.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Reply {
    #[serde(default)]
    pub choice: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    pub by: String,
    pub at: Timestamp,
    #[serde(default)]
    pub by_name: Option<String>,
    #[serde(default)]
    pub by_picture: Option<String>,
}

impl Reply {
    /// Who replied as clients show them: their display name, or their
    /// handle.
    pub fn replier(&self) -> &str {
        self.by_name.as_deref().unwrap_or(&self.by)
    }
}

/// The sender's leg, which never changes once sent. A message with
/// choices or a prompt is a question; an empty prompt still makes one,
/// with a text box and no label.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Message {
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub choices: Vec<Choice>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default, rename = "link", deserialize_with = "nullable")]
    pub links: Vec<Link>,
    #[serde(default, deserialize_with = "nullable")]
    pub urgency: Urgency,
    #[serde(default)]
    pub disposition: Option<Disposition>,
    #[serde(default, deserialize_with = "nullable")]
    pub attachments: Vec<Attachment>,
    /// The sender's name for what the message is about. A later message
    /// from the same sender to the same recipient with the same key
    /// replaces this one while it is open.
    #[serde(default)]
    pub key: Option<String>,
}

/// Reads `null` as the field's default: the server writes
/// `"attachments": null` for a message without any.
fn nullable<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// One of a question's choices, with an optional Markdown description.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Choice {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

impl Choice {
    /// What a reply names this choice by: its id, or its label when it
    /// has none.
    pub fn key(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.label)
    }
}

/// A link that goes with the message, and the title that labels it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Link {
    pub href: String,
    #[serde(default)]
    pub rel: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

impl Link {
    /// What a button or a line calls the link: its title, or its address.
    pub fn label(&self) -> &str {
        self.title
            .as_deref()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or(&self.href)
    }
}

/// An image sent with the message, which the server serves behind the
/// same sign-in as the message.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Attachment {
    pub name: String,
    #[serde(rename = "type")]
    pub content_type: String,
    pub size: u64,
    pub url: String,
}

/// What kind of news a message is, which its sender's picture carries as
/// a badge. It is separate from the urgency, which decides how the
/// message is delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Disposition {
    Informational,
    Problem,
    Resolved,
    Question,
}

/// How urgently to deliver a message, from least to most urgent. A level
/// a later server adds reads as `normal`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Urgency {
    VeryLow,
    Low,
    #[default]
    Normal,
    High,
    Urgent,
}

impl<'de> Deserialize<'de> for Urgency {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "very-low" => Self::VeryLow,
            "low" => Self::Low,
            "high" => Self::High,
            "urgent" => Self::Urgent,
            _ => Self::Normal,
        })
    }
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
