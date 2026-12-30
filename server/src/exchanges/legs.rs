//! An exchange and its legs: the whole exchange, the message, the reply,
//! and each reader's private read state.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::Event;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use serde_json::json;

use super::changes::{self, Replying, exchange_channel};
use super::reading::Replied;
use super::records::{self, Exchange, Reply, State as ExchangeState};
use super::waiting::{self, Step};
use super::{has_read_state, is_recipient, reply_view, view, visible};
use crate::app::{App, Failure};
use crate::identities::caller;
use crate::signin::Verified;

type Outcome = Result<Response, Failure>;

pub(super) async fn show(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    verified: Verified,
) -> Outcome {
    let me = caller(&app, &verified).await?;
    let viewer = me.id.clone();
    let exchange = visible(&app, &id, &viewer).await?;
    if crate::web::wants_html(&headers) {
        let role = crate::web::pages::Role {
            recipient: is_recipient(&app, &exchange, &viewer).await?,
            sender: exchange.sender == viewer,
            told: exchange.sender == viewer && exchange.news,
            write_to: super::contacts::reaches(&app, &viewer, &exchange)
                .await?
                .map(|other| format!("@{}", other.name)),
        };
        return crate::web::pages::exchange(
            &me.name,
            &view(&app, &exchange, &viewer).await?,
            &role,
        );
    }
    if !waiting::wants_events(&headers) {
        return Ok(Json(view(&app, &exchange, &viewer).await?).into_response());
    }
    let store_app = app.clone();
    // `?changes` leaves out the exchange as it stands when the stream
    // opens. A page that re-renders on each event, and reconnects as it
    // does, would otherwise re-render on its own snapshot without end.
    let changes_only = query
        .as_deref()
        .is_some_and(|query| query.split('&').any(|pair| pair == "changes"));
    let session = verified.session.as_ref();
    let sse = waiting::stream(&app, &[exchange_channel(&id)], session, move |heard| {
        let (app, id, viewer) = (store_app.clone(), id.clone(), viewer.clone());
        async move {
            let exchange = visible(&app, &id, &viewer).await?;
            let done = exchange.state.is_final();
            if changes_only && heard.is_none() {
                return Ok(Step {
                    events: vec![],
                    done,
                });
            }
            let event = Event::default()
                .event("exchange")
                .json_data(view(&app, &exchange, &viewer).await?);
            Ok(Step {
                events: vec![event.expect("a view serializes")],
                done,
            })
        }
    })
    .await?;
    Ok(sse.into_response())
}

pub(super) async fn message(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    verified: Verified,
) -> Outcome {
    let viewer = caller(&app, &verified).await?.id;
    let exchange = visible(&app, &id, &viewer).await?;
    let status = if exchange.state == ExchangeState::Withdrawn {
        StatusCode::GONE
    } else {
        StatusCode::OK
    };
    Ok((status, Json(super::message_view(&exchange, &viewer))).into_response())
}

pub(super) async fn withdraw(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    verified: Verified,
) -> Outcome {
    let viewer = caller(&app, &verified).await?.id;
    let exchange = withdraw_as(&app, &viewer, &id).await?;
    Ok(Json(view(&app, &exchange, &viewer).await?).into_response())
}

/// Withdraws the message of exchange `id`, as its sender `viewer`.
/// Withdrawing again changes nothing.
pub(crate) async fn withdraw_as(app: &App, viewer: &str, id: &str) -> Result<Exchange, Failure> {
    let exchange = visible(app, id, viewer).await?;
    if exchange.sender != viewer {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "only the sender may withdraw a message",
        ));
    }
    let (moved, was) = changes::transition(
        &app.store,
        id,
        &[ExchangeState::Open, ExchangeState::Pending],
        ExchangeState::Withdrawn,
    )
    .await?;
    if !moved && was != Some(ExchangeState::Withdrawn) {
        let was = was.map_or("gone", ExchangeState::as_str);
        return Err(Failure::new(
            StatusCode::CONFLICT,
            format!("the exchange is already {was}"),
        ));
    }
    let exchange = visible(app, id, viewer).await?;
    if moved {
        app.metrics
            .ended(exchange.message.is_question(), ExchangeState::Withdrawn);
        super::announce(app, &exchange).await?;
    }
    Ok(exchange)
}

/// The reply, once there is one, or what ended the exchange without one.
async fn reply_or_end(
    app: &App,
    id: &str,
    viewer: &str,
) -> Result<Option<Result<Reply, ExchangeState>>, Failure> {
    let exchange = visible(app, id, viewer).await?;
    Ok(match exchange.reply {
        Some(reply) => Some(Ok(reply)),
        None if exchange.state.is_final() => Some(Err(exchange.state)),
        None => None,
    })
}

pub(super) async fn reply(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    verified: Verified,
) -> Outcome {
    let viewer = caller(&app, &verified).await?.id;
    visible(&app, &id, &viewer).await?;
    if waiting::wants_events(&headers) {
        let stream_app = app.clone();
        let session = verified.session.as_ref();
        let sse = waiting::stream(&app, &[exchange_channel(&id)], session, move |_| {
            let (app, id, viewer) = (stream_app.clone(), id.clone(), viewer.clone());
            async move {
                let event = match reply_or_end(&app, &id, &viewer).await? {
                    Some(Ok(reply)) => Event::default()
                        .event("reply")
                        .json_data(reply_view(&app, &reply).await?),
                    Some(Err(state)) => Event::default()
                        .event("ended")
                        .json_data(json!({ "state": state.as_str() })),
                    None => {
                        return Ok(Step {
                            events: vec![],
                            done: false,
                        });
                    }
                };
                Ok(Step {
                    events: vec![event.expect("a reply serializes")],
                    done: true,
                })
            }
        })
        .await?;
        return Ok(sse.into_response());
    }
    let wait = waiting::wait(&headers, query.as_deref())?.unwrap_or_default();
    let (waiting_app, waiting_id, waiting_viewer) = (&*app, id.as_str(), viewer.as_str());
    let found = waiting::until(&app, &[exchange_channel(&id)], wait, move || async move {
        reply_or_end(waiting_app, waiting_id, waiting_viewer).await
    })
    .await?;
    match found {
        Some(Ok(reply)) => Ok(Json(reply_view(&app, &reply).await?).into_response()),
        Some(Err(state)) => Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!("the exchange ended {} without a reply", state.as_str()),
        )),
        None => Err(Failure::new(StatusCode::NOT_FOUND, "there is no reply yet")),
    }
}

/// The choice a reply names, as its key, and how long a reply with it
/// lasts in milliseconds, if the message offers it. An ongoing exchange's
/// choices change with its revisions, so a choice it no longer offers is
/// a conflict rather than a mistake.
fn chosen(
    exchange: &Exchange,
    choice: Option<String>,
) -> Result<(Option<String>, Option<i64>), Failure> {
    let Some(choice) = choice else {
        return Ok((None, None));
    };
    let status = if exchange.lasting.is_some() {
        StatusCode::CONFLICT
    } else {
        StatusCode::BAD_REQUEST
    };
    exchange
        .message
        .choices
        .iter()
        .find(|offered| offered.key() == choice || offered.label == choice)
        .map(|offered| {
            let lasts = offered
                .lasts
                .map(|seconds| i64::try_from(seconds.saturating_mul(1000)).unwrap_or(i64::MAX));
            (Some(offered.key().to_owned()), lasts)
        })
        .ok_or_else(|| Failure::new(status, format!("{choice:?} is not one of the choices")))
}

pub(super) async fn put_reply(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    verified: Verified,
    body: Bytes,
) -> Outcome {
    let viewer = caller(&app, &verified).await?.id;
    let replied = super::reading::read_reply(&headers, &body)
        .map_err(|reason| Failure::new(StatusCode::BAD_REQUEST, reason))?;
    let strict = headers
        .get("if-none-match")
        .is_some_and(|value| value.as_bytes() == b"*");
    let exchange = reply_as(&app, &viewer, &id, replied, strict).await?;
    Ok(Json(view(&app, &exchange, &viewer).await?).into_response())
}

/// Replies to exchange `id` as its recipient `viewer`. Repeating the same
/// reply changes nothing; a different reply after the first is refused,
/// with the first, and so is any reply after the first when `strict`. A
/// reply to an ongoing exchange answers its current revision, which must
/// be the `revision` the reply names, when it names one.
pub(crate) async fn reply_as(
    app: &App,
    viewer: &str,
    id: &str,
    replied: Replied,
    strict: bool,
) -> Result<Exchange, Failure> {
    let Replied {
        choice,
        text,
        revision,
    } = replied;
    let exchange = visible(app, id, viewer).await?;
    if !is_recipient(app, &exchange, viewer).await? {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "only a recipient may reply",
        ));
    }
    if !exchange.message.is_question() {
        return Err(Failure::new(
            StatusCode::CONFLICT,
            "This message asks no question",
        ));
    }
    let (choice, lasts) = chosen(&exchange, choice)?;
    if exchange.purpose.is_some() && choice.is_none() {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            "this asks for a decision: reply with one of its choices",
        ));
    }
    if choice.is_none() && text.is_none() {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            "a reply needs a choice or text",
        ));
    }
    if strict && exchange.reply.is_some() {
        return Err(Failure::new(
            StatusCode::PRECONDITION_FAILED,
            "the exchange already has a reply",
        ));
    }
    let reply = Reply {
        choice,
        text,
        by: viewer.to_owned(),
        at: records::now(),
    };
    // The script checks the revision, so a reply never answers a revision
    // its replier did not read, even one written since this read.
    let revision = revision.unwrap_or(exchange.revision());
    let replying = changes::reply(&app.store, id, &reply, revision, lasts).await?;
    match replying {
        Replying::Accepted(Some(announcement)) => {
            // An ongoing exchange stays open: its announcement tells the
            // sender, and the replier has read what it answered.
            records::set_read(&app.store, viewer, id, true).await?;
            super::ongoing::outbox::send(app, &[announcement]).await?;
            visible(app, id, viewer).await
        }
        Replying::Accepted(None) => {
            let exchange = visible(app, id, viewer).await?;
            app.metrics
                .ended(exchange.message.is_question(), ExchangeState::Replied);
            if let Some(choice) = &reply.choice {
                super::consent::settle(app, &exchange, choice).await?;
            }
            // Announcing the reply's end clears the notification on every
            // recipient's devices and reaches the replier's feeds, so the
            // read a reply implies announces nothing more.
            records::set_read(&app.store, viewer, id, true).await?;
            super::announce(app, &exchange).await?;
            Ok(exchange)
        }
        Replying::Refused(_, Some(existing))
            if !strict
                && existing.by == reply.by
                && existing.choice == reply.choice
                && existing.text == reply.text =>
        {
            visible(app, id, viewer).await
        }
        Replying::Refused(ExchangeState::Replied, Some(existing)) => Err(Failure::new(
            StatusCode::CONFLICT,
            "the exchange already has a reply",
        )
        .with("reply", reply_view(app, &existing).await?)),
        Replying::Refused(ExchangeState::Pending, _) => Err(Failure::new(
            StatusCode::CONFLICT,
            "the exchange is waiting for the recipient's consent",
        )),
        Replying::Stale => Err(Failure::new(
            StatusCode::CONFLICT,
            "the reply answers a revision that is not the exchange's current one: read it again",
        )),
        Replying::Refused(state, _) => Err(Failure::new(
            StatusCode::CONFLICT,
            format!("the exchange is {}", state.as_str()),
        )),
        Replying::Unknown(state) => Err(Failure::new(
            StatusCode::CONFLICT,
            format!("the exchange is {state}"),
        )),
    }
}

/// The identity named by `target` in `/exchanges/{id}/@{name}`, which must
/// be the caller: read state is private to each recipient, and to the
/// sender once someone else has replied. Returns its id, the exchange, and
/// whether it has a read state on it now.
async fn reader(
    app: &App,
    id: &str,
    target: &str,
    verified: &Verified,
) -> Result<(String, Exchange, bool), Failure> {
    let caller = caller(app, verified).await?;
    let name = target
        .strip_prefix('@')
        .ok_or_else(|| Failure::new(StatusCode::NOT_FOUND, "not found"))?;
    if name != caller.name {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "read state is private to each reader",
        ));
    }
    let exchange = visible(app, id, &caller.id).await?;
    let has = has_read_state(app, &exchange, &caller.id).await?;
    Ok((caller.id, exchange, has))
}

fn no_read_state() -> Failure {
    Failure::new(
        StatusCode::NOT_FOUND,
        "only a recipient has read state, and the sender once someone else replies",
    )
}

pub(super) async fn read_state(
    State(app): State<Arc<App>>,
    Path((id, target)): Path<(String, String)>,
    verified: Verified,
) -> Outcome {
    let (reader, _, has) = reader(&app, &id, &target, &verified).await?;
    if !has {
        return Err(no_read_state());
    }
    let read = records::read_ids(&app.store, &reader).await?.contains(&id);
    Ok(Json(json!({ "read": read })).into_response())
}

/// Marks the exchange read or unread for the caller. A change reaches the
/// caller's feeds, and a read clears the notification on the caller's
/// devices. A mark that changes nothing announces nothing, so a page that
/// marks its exchange read each time it opens pushes only the first time.
/// A sender may dismiss a notification of an answer that an update or a
/// lapse has cleared, so its read of an exchange with no answer succeeds
/// and changes nothing.
async fn set_read(app: &App, id: &str, target: &str, verified: &Verified, read: bool) -> Outcome {
    let (reader, exchange, has) = reader(app, id, target, verified).await?;
    if !(has || read && exchange.sender == reader) {
        return Err(no_read_state());
    }
    if has && records::set_read(&app.store, &reader, id, read).await? {
        changes::publish_read(&app.store, &reader, id).await?;
        if read {
            crate::push::read(app, &reader, &exchange).await?;
        }
    }
    Ok(Json(json!({ "read": read })).into_response())
}

pub(super) async fn mark_read(
    State(app): State<Arc<App>>,
    Path((id, target)): Path<(String, String)>,
    verified: Verified,
) -> Outcome {
    set_read(&app, &id, &target, &verified, true).await
}

pub(super) async fn mark_unread(
    State(app): State<Arc<App>>,
    Path((id, target)): Path<(String, String)>,
    verified: Verified,
) -> Outcome {
    set_read(&app, &id, &target, &verified, false).await
}
