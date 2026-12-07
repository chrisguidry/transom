//! What the inbox and a page say of ongoing exchanges, from the JSON view
//! of each: the Ongoing section, and the words of a situation that goes on
//! and of one that ended.

mod section;
mod situation;

use jiff::{Span, Timestamp};
use serde_json::{Value, json};

use super::inbox::{Inbox, Row, inbox};

pub(super) const ME: &str = "@chris";

pub(super) fn now() -> Timestamp {
    "2026-11-05T12:00:00Z".parse().unwrap()
}

/// The time `minutes` before `now`, as the view writes it.
pub(super) fn ago_minutes(minutes: i64) -> String {
    (now() - Span::new().minutes(minutes)).to_string()
}

/// An open ongoing exchange from Alertmanager to `@chris`, unread, that
/// started and was last updated `minutes` before `now`, with `changes`
/// laid over it: a top-level field replaces the exchange's own, and
/// `message` replaces fields of the message.
pub(super) fn going(id: &str, minutes: i64, changes: &Value) -> Value {
    let at = ago_minutes(minutes);
    let mut exchange = json!({
        "id": id, "state": "open", "question": false, "ongoing": true,
        "from": "@alertmanager", "from_name": "Alertmanager", "to": ME,
        "created": at, "started": at, "updated": at, "revision": 1,
        "alerted": 1, "alerted_at": at, "until": null, "ended": null, "ended_by": null,
        "message": {"summary": id, "urgency": "normal"}, "read": false,
        "waiting": false, "replyable": false,
    });
    for (field, value) in changes.as_object().unwrap() {
        if field == "message" {
            for (field, value) in value.as_object().unwrap() {
                exchange["message"][field] = value.clone();
            }
        } else {
            exchange[field] = value.clone();
        }
    }
    exchange
}

/// `exchange`, ended `minutes` before `now` by `by`.
pub(super) fn ended(mut exchange: Value, minutes: i64, by: &str) -> Value {
    exchange["state"] = json!("ended");
    exchange["ended"] = json!(ago_minutes(minutes));
    exchange["updated"] = exchange["ended"].clone();
    exchange["ended_by"] = json!(by);
    exchange
}

/// `exchange` with its `field` set to `value`.
pub(super) fn with(mut exchange: Value, field: &str, value: &Value) -> Value {
    exchange[field] = value.clone();
    exchange
}

pub(super) fn ids(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

pub(super) fn sorted(listed: &[Value]) -> Inbox {
    inbox(listed, ME, now())
}
