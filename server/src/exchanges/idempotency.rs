//! `Idempotency-Key`: a sender that did not hear how its POST went sends
//! it again with the same key, and transom answers with what the first one
//! did instead of doing it twice.
//!
//! `idempotency:{sender}:{key}` holds what the first POST with the key did,
//! as `{kind}:{id}`, for a week. It is written in the same step as what that
//! POST wrote, so a server that stops while sending leaves both or neither,
//! and of two that race, on one server or two, one writes and the other
//! answers with what it wrote. A POST that was refused writes nothing, so
//! its key can be used again.

use axum::http::{HeaderMap, StatusCode};
use redis::aio::MultiplexedConnection;
use redis::{AsyncCommands, Pipeline, Value};

use super::ongoing::posting::Posted;
use super::records::{self, Found};
use crate::app::{App, Failure};

/// How long a key names what its first POST did.
pub(crate) const KEPT: i64 = 7 * 24 * 60 * 60 * 1000;

const LONGEST: usize = 64;

/// A sender's key, by the name its record has in the store.
#[derive(Clone, Debug)]
pub(crate) struct Key(String);

impl Key {
    /// The key that `headers` give a POST by `sender`, if they give one.
    pub(crate) fn of(headers: &HeaderMap, sender: &str) -> Result<Option<Self>, Failure> {
        let Some(value) = headers.get("idempotency-key") else {
            return Ok(None);
        };
        let printable = |bytes: &[u8]| bytes.iter().all(|byte| matches!(byte, b' '..=b'~'));
        match value.as_bytes() {
            bytes if bytes.is_empty() || bytes.len() > LONGEST || !printable(bytes) => {
                Err(Failure::new(
                    StatusCode::BAD_REQUEST,
                    format!("Idempotency-Key is 1 to {LONGEST} printable ASCII characters"),
                ))
            }
            bytes => {
                let key = String::from_utf8_lossy(bytes);
                Ok(Some(Self(format!("idempotency:{sender}:{key}"))))
            }
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.0
    }
}

/// What the first POST with `key` did, with its exchange as it is now, or
/// `None` when there was none.
pub(crate) async fn earlier(app: &App, key: &Key) -> Result<Option<Posted>, Failure> {
    let mut connection = app.store.connection().await?;
    let recorded: Option<String> = connection.get(app.store.key(key.name())).await?;
    let Some((kind, id)) = recorded.as_deref().and_then(|value| value.split_once(':')) else {
        return Ok(None);
    };
    let posted: fn(_) -> Posted = match kind {
        "ignored" => return Ok(Some(Posted::Ignored)),
        "nothing" => return Ok(Some(Posted::NothingToEnd)),
        "started" => Posted::Started,
        "updated" => Posted::Updated,
        "ended" => Posted::Ended,
        _ => Posted::Sent,
    };
    match records::load(&app.store, id).await? {
        Found::Exchange(exchange) => Ok(Some(posted(*exchange))),
        _ => Err(Failure::new(
            StatusCode::GONE,
            "the exchange that this Idempotency-Key sent has been deleted",
        )),
    }
}

/// Records that the first POST with `key` found nothing to end, and
/// answers whether this was the first.
pub(crate) async fn found_nothing(app: &App, key: &Key) -> Result<bool, Failure> {
    let mut connection = app.store.connection().await?;
    let first: Option<String> = redis::cmd("SET")
        .arg(app.store.key(key.name()))
        .arg("nothing:")
        .arg("NX")
        .arg("PX")
        .arg(KEPT)
        .query_async(&mut connection)
        .await?;
    Ok(first.is_some())
}

/// A watch on a key: the transaction written through it does nothing if
/// another POST used the key first. Redis keeps a watch by connection, so
/// this one is not shared.
pub(crate) struct Claim {
    connection: MultiplexedConnection,
    name: String,
}

impl Claim {
    pub(crate) async fn on(app: &App, key: &Key) -> Result<Self, Failure> {
        let mut connection = app.store.own_connection().await?;
        let name = app.store.key(key.name());
        let () = redis::cmd("WATCH")
            .arg(&name)
            .query_async(&mut connection)
            .await?;
        Ok(Self { connection, name })
    }

    /// Writes `pipe`, a transaction that sends exchange `id`, with the
    /// record of it under the key, and returns its answers, or `None` when
    /// another POST used the key first and nothing was written.
    pub(crate) async fn write(
        mut self,
        pipe: &mut Pipeline,
        id: &str,
    ) -> Result<Option<Vec<Value>>, Failure> {
        // The watch sees only a use of the key that came after it.
        if self.connection.exists(&self.name).await? {
            return Ok(None);
        }
        pipe.cmd("SET")
            .arg(&self.name)
            .arg(format!("sent:{id}"))
            .arg("PX")
            .arg(KEPT);
        Ok(pipe.query_async(&mut self.connection).await?)
    }
}
