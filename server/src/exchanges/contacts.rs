//! Whom an individual can write to, at `/@{name}/contacts`: the
//! individuals and groups that listen, and that a message from it reaches
//! without being held. It is no directory: it names only those the
//! individual allowed, the groups it is in, and those it wrote to.

use std::collections::HashSet;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use redis::AsyncCommands;
use serde_json::{Value, json};

use super::records::Exchange;
use super::{consent, records};
use crate::app::{App, Failure};
use crate::identities::listening::listens;
use crate::identities::records::{self as identities, Identity, TRANSOM};
use crate::identities::{Resolved, caller, describe, resolve};
use crate::signin::Verified;

pub(crate) async fn list(
    State(app): State<Arc<App>>,
    Path(path): Path<String>,
    verified: Verified,
) -> Result<Response, Failure> {
    let identity = match resolve(&app, &path).await? {
        Resolved::Current(identity) => identity,
        Resolved::Moved(response) => return Ok(response),
    };
    if identity.id != caller(&app, &verified).await?.id {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "an individual's contacts are its own",
        ));
    }
    let described: Vec<Value> = contacts(&app, &identity)
        .await?
        .iter()
        .map(|contact| describe(&app, contact, true))
        .collect();
    Ok(Json(json!({ "contacts": described })).into_response())
}

/// Whom `sender` can write to: those it wrote to last first, then the
/// rest by name. Each of them listens, so `describe` says that it replies.
pub(crate) async fn contacts(app: &App, sender: &Identity) -> Result<Vec<Identity>, Failure> {
    let mut seen = HashSet::from([sender.id.clone(), TRANSOM.to_owned()]);
    let written = reading(app, sender, written_to(app, sender).await?, &mut seen).await?;
    let mut connection = app.store.connection().await?;
    let mut others: Vec<String> = connection
        .smembers(app.store.key(&format!("accepts:{}", sender.id)))
        .await?;
    others.extend(identities::groups_of(&app.store, &sender.id).await?);
    let mut others = reading(app, sender, others, &mut seen).await?;
    others.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(written.into_iter().chain(others).collect())
}

/// The other party of `exchange`, whom `viewer` sent it to or who sent
/// it, when a message from `viewer` reaches them and they listen.
pub(crate) async fn reaches(
    app: &App,
    viewer: &str,
    exchange: &Exchange,
) -> Result<Option<Identity>, Failure> {
    let other = if exchange.sender == viewer {
        &exchange.recipient
    } else {
        &exchange.sender
    };
    if other == viewer || other == TRANSOM {
        return Ok(None);
    }
    let other = identities::identity(&app.store, other).await?;
    Ok(reads(app, &other, viewer).await?.then_some(other))
}

/// Whether `other` listens, and a message from `sender` reaches it without
/// being held.
async fn reads(app: &App, other: &Identity, sender: &str) -> Result<bool, Failure> {
    Ok(consent::admits(app, other, sender).await? && listens(app, other, sender).await?)
}

/// Those of `ids` not `seen` yet that listen, and that a message from
/// `sender` reaches, in their order.
async fn reading(
    app: &App,
    sender: &Identity,
    ids: Vec<String>,
    seen: &mut HashSet<String>,
) -> Result<Vec<Identity>, Failure> {
    let mut reading = Vec::new();
    for id in ids {
        if seen.insert(id.clone()) {
            let identity = identities::identity(&app.store, &id).await?;
            if reads(app, &identity, &sender.id).await? {
                reading.push(identity);
            }
        }
    }
    Ok(reading)
}

/// Who each exchange that `sender` sent went to, the latest first. One
/// that went to a group deleted since keeps no recipient.
async fn written_to(app: &App, sender: &Identity) -> Result<Vec<String>, Failure> {
    let mut connection = app.store.connection().await?;
    let sent: Vec<String> = connection
        .zrevrange(app.store.key(&format!("sent:{}", sender.id)), 0, -1)
        .await?;
    // Redis refuses a pipeline with no commands in it.
    if sent.is_empty() {
        return Ok(Vec::new());
    }
    let mut recipients = redis::pipe();
    for id in &sent {
        recipients.hget(app.store.key(&records::key(id)), "recipient");
    }
    let recipients: Vec<Option<String>> = recipients.query_async(&mut connection).await?;
    Ok(recipients.into_iter().flatten().collect())
}
