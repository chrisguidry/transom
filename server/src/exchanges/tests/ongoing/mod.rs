//! Ongoing exchanges, end to end: a situation that starts, changes while
//! it lasts, and ends.

mod announcing;
mod consent;
mod ending;
mod lasting;
mod listing;
mod outbox;
mod replying;
mod starting;
mod updating;

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{JSON, Pair, send};
use crate::app::testing::request;

/// Sends `body` as JSON from the pair's sender to `@chris`, and returns the
/// status and the answer.
async fn post(pair: &Pair, body: &Value) -> (StatusCode, Value) {
    send(
        &pair.app,
        &pair.sender,
        "/@chris",
        &[JSON],
        &body.to_string(),
    )
    .await
}

/// Starts an ongoing exchange with `body` and returns it.
async fn start(pair: &Pair, body: &Value) -> Value {
    let (status, exchange) = post(pair, body).await;
    assert_eq!(status, StatusCode::CREATED, "{exchange}");
    exchange
}

/// A firing alert, as the Alertmanager relay will send one: an ongoing
/// problem keyed by its group, with a Silence that lasts an hour.
fn alert() -> Value {
    json!({
        "summary": "Disk hot on node-3",
        "body": "Namespaces: storage",
        "ongoing": true,
        "key": "disk",
        "disposition": "problem",
        "urgency": "high",
        "choices": [{ "label": "Silence 1h", "id": "silence", "for": "1h" }],
    })
}

/// `body` with `fields` set over its own.
fn with(mut body: Value, fields: &Value) -> Value {
    for (name, value) in fields.as_object().unwrap() {
        body[name] = value.clone();
    }
    body
}

/// Requests `method path` with a JSON `body` as `token`, and returns the
/// status and the answer.
async fn call(
    pair: &Pair,
    method: &str,
    path: &str,
    token: &str,
    body: &Value,
) -> (StatusCode, Value) {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let (status, _, text) = request(&pair.app, method, path, token, &[JSON], body).await;
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// Exchange `exchange` as `token` sees it now.
async fn now_as(pair: &Pair, token: &str, exchange: &Value) -> Value {
    let path = format!("/exchanges/{}", exchange["id"].as_str().unwrap());
    call(pair, "GET", &path, token, &Value::Null).await.1
}

/// A time `seconds` from now, as the view writes times.
fn from_now(seconds: i64) -> String {
    let at = crate::exchanges::records::now() + seconds * 1000;
    jiff::Timestamp::from_millisecond(at).unwrap().to_string()
}

/// Milliseconds since the epoch of a time the view wrote.
fn millis(time: &Value) -> i64 {
    time.as_str()
        .unwrap()
        .parse::<jiff::Timestamp>()
        .unwrap()
        .as_millisecond()
}
