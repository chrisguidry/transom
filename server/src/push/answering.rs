//! Telling whoever asked that someone answered: a push to each of the
//! sender's browsers and a wake-up for each of its phones, as an arrival
//! reaches a recipient's.

use serde_json::{Value, json};

use super::delivery::Push;
use super::wakes::Priority;
use super::{BODY, KEEP, SUMMARY, called, clip, notify, reading, title, url};
use crate::app::{App, Failure};
use crate::exchanges::records::{self, Exchange, Reply};
use crate::identities::records as identities;

/// Pushes the reply to `exchange` to its sender's devices and wakes the
/// sender's phones, if the reply is news to the sender, by queueing each
/// in `pipe`. A sender who read it on an open page before it was announced
/// has seen it, and the push that cleared it has gone out already.
pub(crate) async fn replied(
    app: &App,
    exchange: &Exchange,
    pipe: &mut redis::Pipeline,
) -> Result<(), Failure> {
    let Some(reply) = exchange.reply.as_ref().filter(|_| exchange.news) else {
        return Ok(());
    };
    if records::is_read(&app.store, &exchange.sender, &exchange.id).await? {
        return Ok(());
    }
    let payload = answer(app, exchange, reply).await?.to_string();
    let push = Push {
        payload: &payload,
        urgency: exchange.message.urgency.web_push(),
        ttl: KEEP,
        topic: &exchange.id,
    };
    let now = records::now();
    let sender = &exchange.sender;
    notify(app, sender, exchange, &push, now, Priority::High, pipe).await
}

/// Clears the notification of a reply to `exchange` that its sender had
/// not read when an update or a lapse cleared the reply, as a read does.
/// The next reply's notification takes its place, so nothing is cleared
/// once there is one.
pub(crate) async fn unanswered(
    app: &App,
    exchange: &Exchange,
    pipe: &mut redis::Pipeline,
) -> Result<(), Failure> {
    if exchange.news {
        return Ok(());
    }
    reading(app, &exchange.sender, exchange, pipe).await
}

/// What a notification of `reply` shows: who replied, with their picture as
/// its icon, and the label of their choice or the start of their text, over
/// what the message was called. It has the fields of an arrival, but no
/// choices, since there is nothing left to answer. Its tag is the
/// exchange, so the next reply to a situation takes its place, and a
/// message with the same key does not.
async fn answer(app: &App, exchange: &Exchange, reply: &Reply) -> Result<Value, Failure> {
    let by = identities::identity(&app.store, &reply.by).await?;
    let reader = identities::identity(&app.store, &exchange.sender).await?;
    let message = &exchange.message;
    let chosen = reply.choice.as_deref().map(|key| {
        let choice = message.choices.iter().find(|choice| choice.key() == key);
        choice.map_or(key, |choice| choice.label.as_str())
    });
    let said = chosen.or(reply.text.as_deref()).unwrap_or_default();
    let mut payload = json!({
        "event": "replied",
        "id": exchange.id,
        "reader": reader.name,
        "url": url(app, exchange),
        "title": format!("{} replied", called(&by)),
        "body": format!("{}\n{}", clip(said, BODY), clip(title(message), SUMMARY)),
        "choices": [],
        "urgency": message.urgency.as_str(),
        "revision": exchange.revision(),
        "tag": exchange.id,
    });
    if let Some(icon) = crate::identities::pictures::url(app, &by) {
        payload["icon"] = json!(icon);
    }
    Ok(payload)
}
