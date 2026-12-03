//! Webhooks: transom POSTs, signed, to the URL an identity sets on its own
//! `/@{name}` whenever something happens to it, so an agent that stops
//! between turns can be woken. The public half of the signing key is at
//! `/.well-known/jwks.json` for receivers to verify with.

mod delivery;
#[cfg(test)]
mod key_tests;
pub(crate) mod signing;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use redis::AsyncCommands;
use serde_json::{Value, json};

use crate::app::{App, Failure};
pub(crate) use delivery::{deliver_due, enqueue};
use signing::{Ed25519Key, P384Key};

/// Where the P-384 key that signs webhooks is kept.
const P384_KEY: &str = "signing-key-p384";

/// Where an Ed25519 key that transom publishes but does not sign with is
/// kept. transom never generates one. While servers sharing a Redis run
/// two versions, some of them may still sign with this key, and receivers
/// must find it in the JWKS whichever server they fetch it from.
const ED25519_KEY: &str = "signing-key";

/// The keys of the JWKS: the P-384 key webhooks are signed with,
/// generated the first time any server needs it and kept in Redis, and the
/// Ed25519 key, if Redis has one.
///
/// Redis is read each time a key is used, never remembered for the life of
/// the process. A failover can lose a key that was just stored, and the
/// next server to need one generates a different key. A server that kept
/// the old one would sign with a key the JWKS no longer publishes, and
/// receivers would reject its webhooks until it restarted. Only the parsed
/// P-384 key is kept, under the stored text it came from, so a changed
/// value is parsed again.
pub(crate) struct Keys {
    parsed: Mutex<Option<(String, Arc<P384Key>)>>,
}

fn unreadable(reason: String) -> Failure {
    Failure::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, reason)
}

/// The text of the key stored at `name`. When Redis has none, one is
/// stored first from `generate`: SET NX makes the first server to store one
/// win, so servers starting together agree on one key. The common case is
/// one GET, with no key generated.
async fn stored_text(app: &App, name: &str, generate: fn() -> Vec<u8>) -> Result<String, Failure> {
    let mut connection = app.store.connection().await?;
    let key = app.store.key(name);
    let stored: Option<String> = connection.get(&key).await?;
    if let Some(stored) = stored {
        return Ok(stored);
    }
    let _: bool = connection.set_nx(&key, STANDARD.encode(generate())).await?;
    Ok(connection.get(&key).await?)
}

impl Keys {
    pub(crate) fn new() -> Self {
        Self {
            parsed: Mutex::new(None),
        }
    }

    /// The key webhooks are signed with: the one Redis holds right now.
    pub(crate) async fn signer(&self, app: &App) -> Result<Arc<P384Key>, Failure> {
        let stored = stored_text(app, P384_KEY, P384Key::generate).await?;
        let mut parsed = self.parsed.lock().unwrap();
        if let Some((text, key)) = parsed.as_ref()
            && *text == stored
        {
            return Ok(key.clone());
        }
        let pkcs8 = STANDARD.decode(&stored).unwrap_or_default();
        let key = Arc::new(P384Key::from_pkcs8(&pkcs8).map_err(unreadable)?);
        *parsed = Some((stored, key.clone()));
        Ok(key)
    }

    async fn ed25519(&self, app: &App) -> Result<Option<Ed25519Key>, Failure> {
        let mut connection = app.store.connection().await?;
        let stored: Option<String> = connection.get(app.store.key(ED25519_KEY)).await?;
        stored
            .map(|stored| {
                let pkcs8 = STANDARD.decode(stored).unwrap_or_default();
                Ed25519Key::from_pkcs8(&pkcs8).map_err(unreadable)
            })
            .transpose()
    }

    /// The JWKs of the keys, the one webhooks are signed with first.
    pub(crate) async fn jwks(&self, app: &App) -> Result<Vec<Value>, Failure> {
        let mut keys = vec![self.signer(app).await?.jwk()];
        keys.extend(self.ed25519(app).await?.map(|key| key.jwk()));
        Ok(keys)
    }
}

pub(crate) fn router() -> Router<Arc<App>> {
    Router::new().route("/.well-known/jwks.json", get(jwks))
}

async fn jwks(State(app): State<Arc<App>>) -> Result<impl IntoResponse, Failure> {
    Ok(Json(json!({ "keys": app.webhooks.jwks(&app).await? })))
}
