//! Replies to an ongoing question: each answers one revision, leaves the
//! exchange open, and a reply with a choice that lasts lapses.

use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::super::{Pair, pair};
use super::{alert, call, now_as, post, start, with};
use crate::app::testing::request;
use crate::exchanges::ongoing::lapses::lapse_due;
use crate::exchanges::records::now;

const HOUR: i64 = 60 * 60 * 1000;

/// Replies `body` to `exchange` as `@chris`.
async fn reply(pair: &Pair, exchange: &Value, body: &Value) -> (StatusCode, Value) {
    let path = format!("/exchanges/{}/reply", exchange["id"].as_str().unwrap());
    call(pair, "PUT", &path, &pair.recipient, body).await
}

fn silence() -> Value {
    json!({ "choice": "silence" })
}

#[tokio::test]
async fn a_reply_answers_the_revision_and_leaves_it_open() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let (status, replied) = reply(&pair, &exchange, &silence()).await;
    assert_eq!(
        (
            status,
            replied["state"].clone(),
            replied["reply"]["choice"].clone(),
            replied["replyable"].clone(),
            replied["expires"] == exchange["expires"],
        ),
        (
            StatusCode::OK,
            json!("open"),
            json!("silence"),
            json!(false),
            true
        )
    );
}

#[tokio::test]
async fn an_update_that_asks_again_clears_the_reply() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    reply(&pair, &exchange, &silence()).await;
    post(&pair, &alert()).await;
    let seen = now_as(&pair, &pair.recipient, &exchange).await;
    assert_eq!(
        (seen["reply"].clone(), seen["replyable"].clone()),
        (Value::Null, json!(true))
    );
}

#[tokio::test]
async fn the_same_reply_again_changes_nothing_and_another_conflicts() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    reply(&pair, &exchange, &silence()).await;
    let again = reply(&pair, &exchange, &silence()).await.0;
    let other = reply(&pair, &exchange, &json!({ "text": "on it" })).await.0;
    assert_eq!((again, other), (StatusCode::OK, StatusCode::CONFLICT));
}

#[tokio::test]
async fn a_reply_to_another_revision_or_a_choice_it_no_longer_offers_conflicts() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let calmer = with(alert(), &json!({ "choices": ["Acknowledge"] }));
    post(&pair, &calmer).await;
    let stale = json!({ "choice": "Acknowledge", "revision": 1 });
    let statuses = [
        reply(&pair, &exchange, &stale).await.0,
        reply(&pair, &exchange, &silence()).await.0,
        reply(
            &pair,
            &exchange,
            &json!({ "choice": "Acknowledge", "revision": 2 }),
        )
        .await
        .0,
    ];
    assert_eq!(
        statuses,
        [StatusCode::CONFLICT, StatusCode::CONFLICT, StatusCode::OK]
    );
}

#[tokio::test]
async fn a_reply_with_a_choice_that_lasts_lapses_as_a_quiet_revision() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    reply(&pair, &exchange, &silence()).await;
    let app = &pair.app.app;
    let early = lapse_due(app, now() + HOUR - 60_000).await.unwrap();
    let lapsed = lapse_due(app, now() + HOUR + 1000).await.unwrap();
    let seen = now_as(&pair, &pair.recipient, &exchange).await;
    assert_eq!(
        (
            early,
            lapsed,
            seen["reply"].clone(),
            seen["revision"].clone(),
            seen["replyable"].clone(),
            seen["alerted"].clone()
        ),
        (0, 1, Value::Null, json!(2), json!(true), json!(1))
    );
}

#[tokio::test]
async fn a_lapse_after_an_update_cleared_the_reply_changes_nothing() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    reply(&pair, &exchange, &silence()).await;
    post(&pair, &alert()).await;
    let lapsed = lapse_due(&pair.app.app, now() + HOUR + 1000).await.unwrap();
    let seen = now_as(&pair, &pair.recipient, &exchange).await;
    assert_eq!((lapsed, seen["revision"].clone()), (0, json!(2)));
}

#[tokio::test]
async fn only_an_ongoing_question_with_a_prompt_waits() {
    let pair = pair().await;
    let actions = start(&pair, &alert()).await;
    let asking = with(alert(), &json!({ "key": "deploy", "prompt": "Why?" }));
    let asks = start(&pair, &asking).await;
    assert_eq!(
        (
            now_as(&pair, &pair.recipient, &actions).await["waiting"].clone(),
            now_as(&pair, &pair.recipient, &asks).await["waiting"].clone(),
        ),
        (json!(false), json!(true))
    );
}

#[tokio::test]
async fn a_wait_on_an_ongoing_send_returns_on_a_reply() {
    let pair = pair().await;
    let asking = with(alert(), &json!({ "prompt": "Why?" })).to_string();
    let sending = request(
        &pair.app,
        "POST",
        "/@chris",
        &pair.sender,
        &[super::super::JSON, ("prefer", "wait=10")],
        asking,
    );
    let replying = async {
        let id = super::super::newest(&pair.app, &pair.recipient, "chris").await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let path = format!("/exchanges/{id}/reply");
        request(&pair.app, "PUT", &path, &pair.recipient, &[], "because").await;
    };
    let ((status, _, text), ()) = tokio::join!(sending, replying);
    let answered: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (
            status,
            answered["state"].clone(),
            answered["reply"]["text"].clone()
        ),
        (StatusCode::OK, json!("open"), json!("because"))
    );
}

#[tokio::test]
async fn a_stopping_server_lapses_nothing() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    reply(&pair, &exchange, &silence()).await;
    pair.app.app.stopping.cancel();
    let lapsed = lapse_due(&pair.app.app, now() + HOUR + 1000).await.unwrap();
    assert_eq!(lapsed, 0);
}

#[tokio::test]
async fn a_form_names_the_revision_a_reply_answers() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let path = format!("/exchanges/{}/reply", exchange["id"].as_str().unwrap());
    let form = ("content-type", "application/x-www-form-urlencoded");
    let mut statuses = Vec::new();
    for body in ["choice=silence&revision=soon", "choice=silence&revision=1"] {
        let (status, _, _) = request(&pair.app, "PUT", &path, &pair.recipient, &[form], body).await;
        statuses.push(status);
    }
    assert_eq!(statuses, [StatusCode::BAD_REQUEST, StatusCode::OK]);
}
