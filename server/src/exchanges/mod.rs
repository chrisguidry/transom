//! Exchanges: a message and, if there is one, its reply. An exchange lives
//! at `/exchanges/{id}`, and each of its legs has a URL of its own.

pub(crate) mod attachments;
pub(crate) mod changes;
mod consent;
pub(crate) mod contacts;
mod expiry;
mod feed;
pub(crate) mod fields;
pub(crate) mod idempotency;
pub(crate) mod legs;
mod links;
pub(crate) mod listing;
pub(crate) mod marking;
pub(crate) mod message;
pub(crate) mod ongoing;
pub(crate) mod reading;
pub(crate) mod records;
mod repeats;
mod replacing;
mod replying;
pub(crate) mod retention;
pub(crate) mod sending;
#[cfg(test)]
mod tests;
mod waiting;

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde_json::{Value, json};

use crate::app::{App, Failure};
use crate::identities::records as identities;
pub(crate) use consent::{invitation, invite};
pub(crate) use expiry::run as expire;
pub(crate) use listing::list;
use records::{Exchange, Found};
pub(crate) use repeats::repeat_due;
pub(crate) use sending::send;

pub(crate) fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/exchanges/{id}", get(legs::show))
        .route(
            "/exchanges/{id}/message",
            get(legs::message)
                .delete(legs::withdraw)
                .patch(ongoing::patch),
        )
        .route("/exchanges/{id}/end", post(ongoing::ending::end))
        .route(
            "/exchanges/{id}/reply",
            get(legs::reply).put(legs::put_reply),
        )
        .route(
            "/exchanges/{id}/attachments/{name}",
            get(attachments::serve),
        )
        .route(
            "/exchanges/{id}/{target}",
            get(legs::read_state)
                .put(legs::mark_read)
                .delete(legs::mark_unread),
        )
}

/// Whether `viewer` is one of the exchange's recipients: the individual it
/// went to, or a member of the group it went to.
async fn is_recipient(app: &App, exchange: &Exchange, viewer: &str) -> Result<bool, Failure> {
    Ok(exchange.recipient == viewer
        || identities::is_member(&app.store, &exchange.recipient, viewer).await?)
}

/// Whether `viewer` has a read state on `exchange`: each of its recipients
/// does, and so does its sender once someone else has replied.
async fn has_read_state(app: &App, exchange: &Exchange, viewer: &str) -> Result<bool, Failure> {
    let told = exchange.news && exchange.sender == viewer;
    Ok(told || is_recipient(app, exchange, viewer).await?)
}

/// The exchange at `id`, if `viewer` may see it: its sender or one of its
/// recipients. Anyone else gets the same `404` as for no exchange at all,
/// so an id reveals nothing to someone it was not meant for.
pub(crate) async fn visible(app: &App, id: &str, viewer: &str) -> Result<Exchange, Failure> {
    let not_found = || Failure::new(StatusCode::NOT_FOUND, format!("no exchange {id}"));
    match records::load(&app.store, id).await? {
        Found::Exchange(exchange)
            if exchange.sender == viewer || is_recipient(app, &exchange, viewer).await? =>
        {
            Ok(*exchange)
        }
        Found::Gone => Err(Failure::new(
            StatusCode::GONE,
            format!("exchange {id} was deleted"),
        )),
        Found::Exchange(_) | Found::Missing => Err(not_found()),
    }
}

fn timestamp(milliseconds: i64) -> String {
    jiff::Timestamp::from_millisecond(milliseconds)
        .map(|timestamp| timestamp.to_string())
        .unwrap_or_default()
}

/// Names a party to an exchange in `view`: its handle under `field`, as
/// `"@chris"`, and its display name and picture URL, or null for each it
/// has not set, under the same name with `_name` and `_picture`.
async fn party(
    app: &App,
    view: &mut Value,
    field: &str,
    id: &str,
) -> Result<identities::Identity, Failure> {
    let identity = identities::identity(&app.store, id).await?;
    view[field] = json!(format!("@{}", identity.name));
    view[format!("{field}_name")] = json!(identity.display_name);
    view[format!("{field}_picture")] = json!(crate::identities::pictures::url(app, &identity));
    Ok(identity)
}

/// The reply as JSON, naming who replied.
async fn reply_view(app: &App, reply: &records::Reply) -> Result<Value, Failure> {
    let mut view = json!({ "at": timestamp(reply.at) });
    party(app, &mut view, "by", &reply.by).await?;
    if let Some(choice) = &reply.choice {
        view["choice"] = json!(choice);
    }
    if let Some(text) = &reply.text {
        view["text"] = json!(text);
    }
    Ok(view)
}

/// The message as `viewer` sees it: only its sender sees the metadata.
fn message_view(exchange: &Exchange, viewer: &str) -> Value {
    let message = if exchange.sender == viewer {
        exchange.message.clone()
    } else {
        exchange.message.for_recipient()
    };
    let attachments = json!(message.attachments);
    let disposition = message.disposition();
    let mut view = serde_json::to_value(message).expect("a message serializes");
    // The stored record leaves out an empty list, but a client reads the
    // list on every message, so the view always has one.
    view["attachments"] = attachments;
    // The record keeps only a disposition its sender gave, and a client
    // draws one for every message.
    view["disposition"] = json!(disposition.as_str());
    view
}

/// Who ended an ongoing exchange, as the view names them: `sender`,
/// `deadline`, or the handle of the recipient who ended it.
async fn ender(app: &App, ended_by: &str) -> Result<String, Failure> {
    Ok(match ended_by {
        "sender" | "deadline" => ended_by.to_owned(),
        id => format!("@{}", identities::identity(&app.store, id).await?.name),
    })
}

/// The whole exchange as JSON, as `viewer` sees it. Every exchange has
/// these fields, so a client reads one shape:
///
/// - `ongoing`: whether it is an ongoing exchange, about a situation that
///   lasts until it ends.
/// - `started`: when the situation started, which its sender may give;
///   the time it was sent for an exchange that is not ongoing.
/// - `updated`: when its latest revision was written, which its end sets
///   to `ended`; the time it was sent for an exchange that is not ongoing.
/// - `revision`: 1 at the start, and one more for each update, end, and
///   lapsed reply. A client that holds a later revision drops an earlier
///   one.
/// - `until`: the known end its sender gave, or null. It stays after the
///   end, so a client can say how early it ended.
/// - `ended`: when an ongoing exchange ended, or null.
/// - `ended_by`: who ended it: `sender`, the handle of the recipient who
///   ended it, such as `@chris`, or `deadline` when its lease ran out; or
///   null.
/// - `alerted`: the latest revision that made a sound. A client sounds
///   when it is higher than the revision it last sounded for.
/// - `alerted_at`: when that revision was written.
/// - `to_group`: whether `to` names a group, so a client can say whom an
///   end reaches: everyone in the group, or the one person.
/// - `waiting`: whether it waits on the viewer, for "Waiting on you".
/// - `replyable`: whether the viewer may reply now: it is an open
///   question to the viewer, and its current revision has no reply.
///
/// An attachment's `url` names the revision it belongs to, for an ongoing
/// exchange, since attachments are served as immutable.
pub(crate) async fn view(app: &App, exchange: &Exchange, viewer: &str) -> Result<Value, Failure> {
    let reply = match &exchange.reply {
        Some(reply) => reply_view(app, reply).await?,
        None => Value::Null,
    };
    let mut view = json!({
        "id": exchange.id,
        // Absolute when transom knows its public URL, so a webhook's
        // receiver or an agent can follow it from anywhere.
        "url": format!(
            "{}/exchanges/{}",
            app.public_url.as_deref().unwrap_or(""),
            exchange.id
        ),
        "state": exchange.state.as_str(),
        "question": exchange.message.is_question(),
        "created": timestamp(exchange.created),
        "message": message_view(exchange, viewer),
        "reply": reply,
        "waiting": replying::waits_on(exchange, viewer),
        "replyable": replying::replyable(exchange, is_recipient(app, exchange, viewer).await?),
    });
    party(app, &mut view, "from", &exchange.sender).await?;
    let to = party(app, &mut view, "to", &exchange.recipient).await?;
    view["to_group"] = json!(to.kind == identities::Kind::Group);
    if let Some(expires) = exchange.expires {
        view["expires"] = json!(timestamp(expires));
    }
    if let Some(replaces) = &exchange.replaces {
        view["replaces"] = json!(replaces);
    }
    if exchange.repeats > 0 {
        view["repeats"] = json!(exchange.repeats);
    }
    situation(app, exchange, &mut view).await?;
    let url = view["url"].as_str().unwrap_or_default().to_owned();
    let revision = match &exchange.lasting {
        Some(lasting) => format!("?revision={}", lasting.revision),
        None => String::new(),
    };
    for attachment in view["message"]["attachments"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let name = attachment["name"].as_str().unwrap_or_default().to_owned();
        attachment["url"] = json!(format!("{url}/attachments/{name}{revision}"));
    }
    Ok(view)
}

/// Adds what the view says of the situation an exchange is about, as
/// [`view`] lists, to `view`.
async fn situation(app: &App, exchange: &Exchange, view: &mut Value) -> Result<(), Failure> {
    let created = exchange.created;
    let lasting = exchange.lasting.clone().unwrap_or(records::Lasting {
        started: created,
        updated: created,
        revision: 1,
        alerted: 1,
        alerted_at: created,
        ..records::Lasting::default()
    });
    let ended_by = match &lasting.ended_by {
        Some(ended_by) => json!(ender(app, ended_by).await?),
        None => Value::Null,
    };
    view["ongoing"] = json!(exchange.lasting.is_some());
    view["started"] = json!(timestamp(lasting.started));
    view["updated"] = json!(timestamp(lasting.updated));
    view["revision"] = json!(lasting.revision);
    view["until"] = json!(lasting.until.map(timestamp));
    view["ended"] = json!(lasting.ended.map(timestamp));
    view["ended_by"] = ended_by;
    view["alerted"] = json!(lasting.alerted);
    view["alerted_at"] = json!(timestamp(lasting.alerted_at));
    Ok(())
}

/// Deletes every exchange a deleted group received, and closes the
/// notifications of the answers their senders have not read, which would
/// open an exchange that is gone.
pub(crate) async fn bury(app: &App, group: &str) -> Result<(), Failure> {
    let mut answered = Vec::new();
    for id in changes::received(&app.store, group).await? {
        if let Found::Exchange(exchange) = records::load(&app.store, &id).await?
            && exchange.news
        {
            let showing = crate::push::showing(app, &exchange).await?;
            answered.push((exchange, showing));
        }
    }
    changes::bury(&app.store, group).await?;
    for (exchange, showing) in answered {
        crate::push::gone(app, &exchange, &showing).await?;
        // Its sender may be in no such group, so the burial's own events
        // do not reach the sender's feeds.
        changes::publish_gone(&app.store, &exchange).await?;
    }
    Ok(())
}

/// Tells `individual`'s live feeds that it joined or left a group, so each
/// ends and its client reconnects to the groups it has now.
pub(crate) async fn announce_groups(app: &App, individual: &str) -> Result<(), Failure> {
    Ok(changes::publish_groups(&app.store, individual).await?)
}

/// Announces a change to `exchange`: to anything waiting on it or
/// following a feed it is in, and to the webhooks of those it happened to.
/// An exchange that opened is `received` by its recipient, and by each
/// member when the recipient is a group. One that ended has `ended` for its
/// sender. A change that starts the exchange aging schedules its deletion;
/// a server that stops between the change and this schedules it with the
/// backfill at its next start. An urgent exchange that opened schedules
/// its repeats.
pub(crate) async fn announce(app: &App, exchange: &Exchange) -> Result<(), Failure> {
    let mut pipe = redis::pipe();
    pipe.atomic();
    announcing(app, exchange, &mut pipe).await?;
    let mut connection = app.store.connection().await?;
    pipe.query_async::<()>(&mut connection).await?;
    Ok(())
}

/// Adds the writes that [`announce`] makes to `pipe`, so that a change
/// and its announcement are written in one transaction.
pub(crate) async fn announcing(
    app: &App,
    exchange: &Exchange,
    pipe: &mut redis::Pipeline,
) -> Result<(), Failure> {
    let now = records::now();
    changes::publish(pipe, &app.store, exchange);
    retention::schedule(pipe, app, exchange, now);
    repeats::schedule(pipe, app, exchange, now);
    crate::push::announce(app, exchange, pipe).await?;
    if exchange.state == records::State::Open {
        let mut to = vec![exchange.recipient.clone()];
        to.extend(identities::members(&app.store, &exchange.recipient).await?);
        hook(app, exchange, "received", &to, now, pipe).await
    } else if exchange.state.is_final() {
        hook(
            app,
            exchange,
            "ended",
            std::slice::from_ref(&exchange.sender),
            now,
            pipe,
        )
        .await
    } else {
        Ok(())
    }
}

/// Queues `event` about `exchange` for the webhook of each of `to` that
/// has one, at `now`, in `pipe`.
pub(super) async fn hook(
    app: &App,
    exchange: &Exchange,
    event: &str,
    to: &[String],
    now: i64,
    pipe: &mut redis::Pipeline,
) -> Result<(), Failure> {
    for identity in to {
        if let Some(url) = identities::webhook(&app.store, identity).await? {
            let body = json!({ "event": event, "exchange": view(app, exchange, identity).await? });
            crate::webhooks::enqueue(pipe, app, &url, &body.to_string(), now);
        }
    }
    Ok(())
}
