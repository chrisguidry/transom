//! The one script that starts, updates, and ends an ongoing exchange, in
//! `change.lua`. Rust reads the exchange first and works out the message
//! to store, since an end merges fields into the stored message; the
//! script checks that what Rust read is still so, and decides the rest:
//! the revision, the lease, the sound, the urgent repeats, read state,
//! retention, the key's index, and the announcements to queue.

use std::sync::LazyLock;

use redis::Script;

use super::super::attachments::Attachment;
use super::super::idempotency;
use super::super::message::Message;
use super::super::records::{self, State};
use crate::app::{App, Failure};

static CHANGE: LazyLock<Script> = LazyLock::new(|| Script::new(include_str!("change.lua")));

/// What the script does.
pub(super) enum Mode {
    /// Creates the exchange, `opening` as `open` or `pending`, and
    /// replaces the open exchange in `keyed`, the index of a key that is
    /// not ongoing, if there is one.
    Start {
        opening: State,
        keyed: Option<String>,
    },
    /// Replaces the message whole, at its revision `expected`, which the
    /// lease the update keeps was read from.
    Update { expected: u64 },
    /// Ends the exchange at its revision `expected`, which the stored
    /// message was merged from.
    End { expected: u64, ended_by: String },
    /// Ends the exchange because its lease ran out, unless a send renewed
    /// it.
    Deadline,
}

impl Mode {
    fn name(&self) -> &'static str {
        match self {
            Mode::Start { .. } => "start",
            Mode::Update { .. } => "update",
            Mode::End { .. } => "end",
            Mode::Deadline => "deadline",
        }
    }
}

/// One change to one exchange.
pub(super) struct Change<'a> {
    pub(super) mode: Mode,
    pub(super) id: &'a str,
    pub(super) sender: &'a str,
    pub(super) recipient: &'a str,
    /// The message to store, which a deadline leaves as it is.
    pub(super) message: Option<&'a Message>,
    /// When the lease runs out.
    pub(super) deadline: i64,
    pub(super) until: Option<i64>,
    pub(super) started: Option<i64>,
    /// Who made the change, whose own webhook hears nothing of it.
    pub(super) actor: &'a str,
    /// The name of the key's index, for a start.
    pub(super) index: Option<String>,
    /// The revision's attachments, which replace the stored ones, or
    /// `None` to keep those.
    pub(super) attachments: Option<&'a [Attachment]>,
    /// The key under which to record what the script did, unless a send
    /// with that key did something already.
    pub(super) once: Option<&'a idempotency::Key>,
}

/// What the script did.
pub(super) enum Outcome {
    /// It started, updated, or ended the exchange, and queued these
    /// announcements.
    Created(Vec<String>),
    Updated(Vec<String>),
    Ended(Vec<String>),
    /// The send belongs to an earlier episode than the exchange.
    Ignored,
    /// A send renewed the lease before it ran out.
    Renewed,
    /// The exchange is not what the caller read, or an earlier send had
    /// the same idempotency key.
    Stale,
}

/// Runs `change` at `now`.
pub(super) async fn run(app: &App, change: &Change<'_>, now: i64) -> Result<Outcome, Failure> {
    let mut invocation = CHANGE.prepare_invoke();
    let message = change
        .message
        .map(|message| serde_json::to_string(message).expect("a message serializes"));
    let (opening, keyed, expected, ended_by) = match &change.mode {
        Mode::Start { opening, keyed } => (opening.as_str(), keyed.clone(), None, ""),
        Mode::End { expected, ended_by } => ("", None, Some(*expected), ended_by.as_str()),
        Mode::Deadline => ("", None, None, "deadline"),
        Mode::Update { expected } => ("", None, Some(*expected), ""),
    };
    let urgency = change.message.map_or(0, |message| message.urgency as u8);
    let after: Vec<String> = super::super::repeats::AFTER
        .iter()
        .map(i64::to_string)
        .collect();
    let optional = |value: Option<i64>| value.map(|value| value.to_string()).unwrap_or_default();
    invocation
        .arg(app.store.key(""))
        .arg(change.mode.name())
        .arg(change.id)
        .arg(optional(expected.map(u64::cast_signed)))
        .arg(now)
        .arg(message.unwrap_or_default())
        .arg(change.deadline)
        .arg(optional(change.until))
        .arg(optional(change.started))
        .arg(urgency)
        .arg(if change.message.is_some_and(Message::is_question) {
            "1"
        } else {
            "0"
        })
        .arg(change.actor)
        .arg(ended_by)
        .arg(app.retention.milliseconds())
        .arg(change.index.as_deref().unwrap_or_default())
        .arg(change.sender)
        .arg(change.recipient)
        .arg(opening)
        .arg(keyed.unwrap_or_default())
        .arg(after.join(","))
        .arg(if change.attachments.is_some() {
            "1"
        } else {
            "0"
        })
        .arg(change.once.map_or("", idempotency::Key::name))
        .arg(idempotency::KEPT);
    for attachment in change.attachments.unwrap_or_default() {
        invocation
            .arg(&attachment.name)
            .arg(attachment.bytes.as_ref());
    }
    let mut connection = app.store.connection().await?;
    let answer: Vec<String> = invocation.invoke_async(&mut connection).await?;
    let mut answer = answer.into_iter();
    let outcome = answer.next().unwrap_or_default();
    let items = answer.collect();
    Ok(match outcome.as_str() {
        "created" => Outcome::Created(items),
        "updated" => Outcome::Updated(items),
        "ended" => Outcome::Ended(items),
        "ignored" => Outcome::Ignored,
        "renewed" => Outcome::Renewed,
        _ => Outcome::Stale,
    })
}

/// The name of the index of `key` from `sender` to `recipient`.
pub(in crate::exchanges) fn index(sender: &str, recipient: &str, key: &str) -> String {
    format!("ongoing:{sender}:{recipient}:{key}")
}

/// The exchange the index of `key` names, if it names one that is open
/// or held.
pub(super) async fn under_key(
    app: &App,
    index: &str,
) -> Result<Option<records::Exchange>, Failure> {
    use redis::AsyncCommands;
    let mut connection = app.store.connection().await?;
    let id: Option<String> = connection.hget(app.store.key(index), "id").await?;
    let Some(id) = id else {
        return Ok(None);
    };
    Ok(match records::load(&app.store, &id).await? {
        records::Found::Exchange(exchange) if !exchange.state.is_final() => Some(*exchange),
        _ => None,
    })
}
