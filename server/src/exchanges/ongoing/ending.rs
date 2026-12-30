//! Ending an ongoing exchange by its URL, which any party may do, and
//! when its lease runs out.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use serde_json::json;

use super::outbox;
use super::posting::{self, Posted, Sending};
use super::script::{self, Change, Mode, Outcome};
use crate::app::{App, Failure};
use crate::exchanges::fields::Fields;
use crate::exchanges::records::{self, Exchange, Found, State as ExchangeState};
use crate::exchanges::{reading, view, visible};
use crate::identities::caller;
use crate::identities::records::{self as identities, Identity};
use crate::metrics::Via;
use crate::signin::Verified;

/// How many times an end reads the exchange again after another change
/// got to it first.
const TRIES: usize = 5;

/// `POST /exchanges/{id}/end`: its sender ends an ongoing exchange, with
/// any final fields of a send, or a recipient ends it, with none. Ending
/// one that has ended answers `{"ended": false}`.
pub(crate) async fn end(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    verified: Verified,
    body: Bytes,
) -> Result<Response, Failure> {
    let viewer = caller(&app, &verified).await?;
    // An end without a body, as a recipient's is, gives no fields,
    // whatever type it claims.
    let fields = if body.is_empty() {
        Fields::default()
    } else {
        reading::read(&headers, None, body)
            .await
            .map_err(|reason| Failure::new(StatusCode::BAD_REQUEST, reason))?
            .fields
    };
    let issuer = app.issuers.name_of(&verified.issuer);
    let ended = end_as(&app, &viewer, &id, fields, issuer).await?;
    Ok(match ended {
        Some(exchange) => Json(view(&app, &exchange, &viewer.id).await?).into_response(),
        None => Json(json!({ "ended": false })).into_response(),
    })
}

/// Ends exchange `id` as `viewer`, its sender or one of its recipients,
/// and returns it, or `None` when it had already ended. A sender's end
/// merges `fields`; a recipient's end gives none.
pub(crate) async fn end_as(
    app: &App,
    viewer: &Identity,
    id: &str,
    mut fields: Fields,
    issuer: &str,
) -> Result<Option<Exchange>, Failure> {
    let exchange = visible(app, id, &viewer.id).await?;
    if exchange.lasting.is_none() {
        return Err(Failure::new(
            StatusCode::CONFLICT,
            "only an ongoing exchange ends; withdraw a message sent in error",
        ));
    }
    if exchange.sender == viewer.id {
        fields.situation.end = Some(true);
        let recipient = identities::identity(&app.store, &exchange.recipient).await?;
        let sending = Sending {
            sender: viewer,
            recipient: &recipient,
            exchange: Some(id),
            issuer,
            via: Via::Http,
            once: None,
        };
        return Ok(
            match posting::post(app, &sending, fields, Vec::new()).await? {
                Posted::Ended(exchange) => Some(exchange),
                _ => None,
            },
        );
    }
    if fields != Fields::default() {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            "a recipient ends an exchange without fields; only its sender gives final ones",
        ));
    }
    by_recipient(app, &viewer.id, id).await
}

/// Ends exchange `id` as `recipient`, one of its recipients.
async fn by_recipient(app: &App, recipient: &str, id: &str) -> Result<Option<Exchange>, Failure> {
    for _ in 0..TRIES {
        let exchange = visible(app, id, recipient).await?;
        if exchange.state.is_final() {
            return Ok(None);
        }
        let message = posting::merged(&exchange.message, &Fields::default(), &[])?;
        let change = Change {
            mode: Mode::End {
                expected: exchange.revision(),
                ended_by: recipient.to_owned(),
            },
            id,
            sender: &exchange.sender,
            recipient: &exchange.recipient,
            message: Some(&message),
            deadline: 0,
            until: None,
            started: None,
            actor: recipient,
            index: None,
            attachments: None,
            once: None,
        };
        if let Outcome::Ended(items) = script::run(app, &change, records::now()).await? {
            outbox::send(app, &items).await?;
            app.metrics
                .ended(exchange.message.is_question(), ExchangeState::Ended);
            return Ok(Some(visible(app, id, recipient).await?));
        }
    }
    Err(Failure::new(
        StatusCode::CONFLICT,
        "other changes reached the exchange first; end it again",
    ))
}

/// Ends exchange `id` with `ended_by: deadline` if it is ongoing and its
/// lease ran out by `now`. Returns `None` for an exchange that is not
/// ongoing, which expires as any other, and otherwise whether it ended: a
/// send that renewed the lease in the meantime keeps it open.
pub(crate) async fn lapse_lease(app: &App, id: &str, now: i64) -> Result<Option<bool>, Failure> {
    let Found::Exchange(exchange) = records::load(&app.store, id).await? else {
        return Ok(None);
    };
    if exchange.lasting.is_none() {
        return Ok(None);
    }
    let change = Change {
        mode: Mode::Deadline,
        id,
        sender: "",
        recipient: "",
        message: None,
        deadline: 0,
        until: None,
        started: None,
        actor: "",
        index: None,
        attachments: None,
        once: None,
    };
    Ok(Some(match script::run(app, &change, now).await? {
        Outcome::Ended(items) => {
            outbox::send(app, &items).await?;
            app.metrics
                .ended(exchange.message.is_question(), ExchangeState::Ended);
            true
        }
        Outcome::Renewed => false,
        // It ended some other way, so it needs no more looking at.
        _ => {
            crate::exchanges::changes::forget_expiry(&app.store, id).await?;
            false
        }
    }))
}
