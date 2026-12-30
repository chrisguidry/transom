//! Ongoing exchanges: a situation that starts, changes while it lasts, and
//! ends, such as a machine that is overheating or a cluster in
//! maintenance until 15:00. A sender starts one with `ongoing: true`.
//! Every later send under its key, or PATCH of its message, is a new
//! revision of it, until its sender, a recipient, or its lease ends it.
//!
//! - `ongoing:{sender}:{recipient}:{key}`, a hash with the `id` of the
//!   open or held ongoing exchange under that key, and the `started` of
//!   the latest episode under it to end, as `last_ended_started`, so a
//!   relay's late retry of an episode that ended starts nothing.
//! - `announcements`, the outbox, as `outbox.rs` describes.
//! - `lapses`, the replies that lapse, as `lapses.rs` describes.
//!
//! Every lease is in `expiries`, by the time it runs out: the `until` a
//! send gave, or the `ttl` or the `ongoing_ttl` setting from its latest
//! send.

pub(crate) mod ending;
pub(crate) mod lapses;
pub(crate) mod outbox;
pub(crate) mod posting;
pub(super) mod script;
pub(crate) mod situation;

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::header::LOCATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use serde_json::json;

use super::{reading, view, visible, waiting};
use crate::app::{App, Failure};
use crate::identities::{caller, records as identities};
use crate::metrics::Via;
use crate::signin::Verified;
use posting::{Posted, Sending};

/// When the lease of a send at `now` runs out: at its `until`, or its
/// `ttl`, or the `ongoing_ttl` setting, after `now`.
fn lease(app: &App, ttl: Option<u64>, until: Option<i64>, now: i64) -> i64 {
    until.unwrap_or_else(|| {
        let seconds = ttl.unwrap_or(app.ongoing_ttl.as_secs());
        now.saturating_add(i64::try_from(seconds.saturating_mul(1000)).unwrap_or(i64::MAX))
    })
}

/// The answer to a send or a PATCH that did what `posted` says, as
/// `viewer`, its sender, sees it, after waiting up to `wait` for its
/// outcome when it asked to.
pub(crate) async fn respond(
    app: &App,
    viewer: &str,
    posted: Posted,
    wait: Option<std::time::Duration>,
) -> Result<Response, Failure> {
    let (exchange, status) = match posted {
        Posted::Sent(exchange) | Posted::Started(exchange) => (exchange, StatusCode::CREATED),
        Posted::Updated(exchange) | Posted::Ended(exchange) => (exchange, StatusCode::OK),
        Posted::Ignored => return Ok(Json(json!({ "applied": false })).into_response()),
        Posted::NothingToEnd => return Ok(Json(json!({ "ended": false })).into_response()),
    };
    let location = format!("/exchanges/{}", exchange.id);
    let Some(wait) = wait else {
        let body = Json(view(app, &exchange, viewer).await?);
        return Ok((status, [(LOCATION, location)], body).into_response());
    };
    if let Some(outcome) = super::sending::until_outcome(app, &exchange.id, wait).await? {
        return Ok(Json(view(app, &outcome, viewer).await?).into_response());
    }
    let body = Json(view(app, &exchange, viewer).await?);
    Ok((StatusCode::ACCEPTED, [(LOCATION, location)], body).into_response())
}

/// `PATCH /exchanges/{id}/message`: its sender updates or ends an ongoing
/// exchange by its URL, with the fields of a send.
pub(crate) async fn patch(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    verified: Verified,
    body: Bytes,
) -> Result<Response, Failure> {
    let sender = caller(&app, &verified).await?;
    let exchange = visible(&app, &id, &sender.id).await?;
    if exchange.sender != sender.id {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "only the sender may change a message",
        ));
    }
    let wait = waiting::wait(&headers, query.as_deref())?;
    let incoming = reading::read(&headers, query.as_deref(), body)
        .await
        .map_err(|reason| Failure::new(StatusCode::BAD_REQUEST, reason))?;
    let recipient = identities::identity(&app.store, &exchange.recipient).await?;
    let sending = Sending {
        sender: &sender,
        recipient: &recipient,
        exchange: Some(&id),
        issuer: app.issuers.name_of(&verified.issuer),
        via: Via::Http,
        once: None,
    };
    let posted = posting::post(&app, &sending, incoming.fields, incoming.attachments).await?;
    respond(&app, &sender.id, posted, wait).await
}
