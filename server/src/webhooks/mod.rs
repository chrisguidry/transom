//! Webhooks: transom POSTs, signed, to the URL an identity sets on its own
//! `/@{name}` whenever something happens to it, so an agent that stops
//! between turns can be woken. The public half of the signing key is at
//! `/.well-known/jwks.json` for receivers to verify with.

mod delivery;
pub(crate) mod signing;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use redis::AsyncCommands;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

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
/// generated the first time any server needs it and kept in Redis, so
/// every server sharing that Redis signs with the same key, and the
/// Ed25519 key, if Redis has one.
pub(crate) struct Keys {
    ed25519: OnceCell<Option<Arc<Ed25519Key>>>,
    p384: OnceCell<Arc<P384Key>>,
}

fn unreadable(reason: String) -> Failure {
    Failure::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, reason)
}

/// The PKCS #8 key kept at `name`, stored first from `generate` when
/// Redis has none. SET NX makes the first server to store one win, so
/// servers starting together agree on one key.
async fn stored_key(app: &App, name: &str, generate: fn() -> Vec<u8>) -> Result<Vec<u8>, Failure> {
    let mut connection = app.store.connection().await?;
    let key = app.store.key(name);
    let _: bool = connection.set_nx(&key, STANDARD.encode(generate())).await?;
    let stored: String = connection.get(&key).await?;
    Ok(STANDARD.decode(stored).unwrap_or_default())
}

impl Keys {
    pub(crate) fn new() -> Self {
        Self {
            ed25519: OnceCell::new(),
            p384: OnceCell::new(),
        }
    }

    /// The key webhooks are signed with.
    pub(crate) async fn signer(&self, app: &App) -> Result<Arc<P384Key>, Failure> {
        let key = self
            .p384
            .get_or_try_init(|| async {
                let pkcs8 = stored_key(app, P384_KEY, P384Key::generate).await?;
                P384Key::from_pkcs8(&pkcs8)
                    .map(Arc::new)
                    .map_err(unreadable)
            })
            .await?;
        Ok(key.clone())
    }

    async fn ed25519(&self, app: &App) -> Result<Option<Arc<Ed25519Key>>, Failure> {
        let key = self
            .ed25519
            .get_or_try_init(|| async {
                let mut connection = app.store.connection().await?;
                let stored: Option<String> = connection.get(app.store.key(ED25519_KEY)).await?;
                stored
                    .map(|stored| {
                        let pkcs8 = STANDARD.decode(stored).unwrap_or_default();
                        Ed25519Key::from_pkcs8(&pkcs8)
                            .map(Arc::new)
                            .map_err(unreadable)
                    })
                    .transpose()
            })
            .await?;
        Ok(key.clone())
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
