//! Whether an exchange waits on its viewer and whether the viewer may reply,
//! which the view says so that no client works it out for itself, and the
//! states a later server may write.

use axum::http::StatusCode;
use serde_json::Value;

use super::{JSON, Pair, household, individual, pair, send};
use crate::app::testing::{TestApp, request};

async fn get(app: &TestApp, token: &str, path: &str) -> Value {
    let (_, _, text) = request(app, "GET", path, token, &[], "").await;
    serde_json::from_str(&text).unwrap()
}

/// Sends `body` as JSON from the pair's sender to `@chris`, and returns
/// the exchange's id.
async fn sent(pair: &Pair, body: &str) -> String {
    let (status, exchange) = send(&pair.app, &pair.sender, "/@chris", &[JSON], body).await;
    assert_eq!(status, StatusCode::CREATED, "{exchange}");
    exchange["id"].as_str().unwrap().to_owned()
}

/// `waiting` and `replyable` as the sender and as the recipient see them.
async fn seen(pair: &Pair, id: &str) -> [(Option<bool>, Option<bool>); 2] {
    let path = format!("/exchanges/{id}");
    let as_sender = get(&pair.app, &pair.sender, &path).await;
    let as_recipient = get(&pair.app, &pair.recipient, &path).await;
    [as_sender, as_recipient].map(|view| (view["waiting"].as_bool(), view["replyable"].as_bool()))
}

#[tokio::test]
async fn a_question_waits_on_its_recipient_when_it_asks_for_an_answer() {
    let pair = pair().await;
    let cases = [
        (r#"{"summary": "Restart?", "choices": ["Restart"]}"#, true),
        (
            r#"{"summary": "Why?", "prompt": "Why?", "link": [{"href": "https://grafana/d"}]}"#,
            true,
        ),
        (
            r#"{"summary": "Disk hot", "choices": ["Silence"], "link": [{"href": "https://grafana/d"}]}"#,
            false,
        ),
    ];
    for (body, waits) in cases {
        let id = sent(&pair, body).await;
        assert_eq!(
            seen(&pair, &id).await,
            [(Some(false), Some(false)), (Some(waits), Some(true))],
            "{body}"
        );
    }
}

#[tokio::test]
async fn a_notification_neither_waits_nor_takes_a_reply() {
    let pair = pair().await;
    let id = sent(&pair, r#"{"summary": "Disk at 94%"}"#).await;
    assert_eq!(seen(&pair, &id).await, [(Some(false), Some(false)); 2]);
}

#[tokio::test]
async fn nothing_waits_and_nothing_takes_a_reply_once_it_is_answered() {
    let pair = pair().await;
    let id = sent(&pair, r#"{"summary": "Restart?", "choices": ["Restart"]}"#).await;
    let path = format!("/exchanges/{id}/reply");
    request(&pair.app, "PUT", &path, &pair.recipient, &[], "Restart").await;
    assert_eq!(seen(&pair, &id).await, [(Some(false), Some(false)); 2]);
}

#[tokio::test]
async fn a_held_message_takes_no_reply() {
    let app = TestApp::new().await;
    let sender = individual(&app, "grocery-bot").await;
    let recipient = individual(&app, "chris").await;
    let (_, held) = send(&app, &sender, "/@chris", &[], "Milk is low").await;
    let id = held["id"].as_str().unwrap();
    let view = get(&app, &recipient, &format!("/exchanges/{id}")).await;
    assert_eq!(
        (view["state"].as_str(), &view["replyable"]),
        (Some("pending"), &Value::Bool(false))
    );
}

#[tokio::test]
async fn a_member_may_reply_to_what_it_sent_its_own_group() {
    let (app, chris, _) = household().await;
    let body = r#"{"summary": "Trash day?", "choices": ["Yes"]}"#;
    let (_, exchange) = send(&app, &chris, "/@household", &[JSON], body).await;
    let id = exchange["id"].as_str().unwrap();
    let view = get(&app, &chris, &format!("/exchanges/{id}")).await;
    assert_eq!(
        (&view["waiting"], &view["replyable"]),
        (&Value::Bool(false), &Value::Bool(true))
    );
}

/// Writes `state` into exchange `id`'s record, as another server would.
async fn write_state(app: &TestApp, id: &str, state: &str) {
    let store = &app.app.store;
    let mut connection = store.connection().await.unwrap();
    redis::cmd("HSET")
        .arg(store.key(&format!("exchange:{id}")))
        .arg("state")
        .arg(state)
        .query_async::<()>(&mut connection)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_ended_exchange_is_final() {
    let pair = pair().await;
    let id = sent(&pair, r#"{"summary": "Disk hot", "choices": ["Silence"]}"#).await;
    write_state(&pair.app, &id, "ended").await;
    let view = get(&pair.app, &pair.recipient, &format!("/exchanges/{id}")).await;
    let path = format!("/exchanges/{id}/reply");
    let (status, _, text) = request(&pair.app, "PUT", &path, &pair.recipient, &[], "Silence").await;
    assert_eq!(
        (view["state"].as_str(), &view["waiting"], &view["replyable"]),
        (Some("ended"), &Value::Bool(false), &Value::Bool(false))
    );
    assert_eq!(status, StatusCode::CONFLICT, "{text}");
    assert!(text.contains("the exchange is ended"), "{text}");
}

#[tokio::test]
async fn a_reply_to_a_state_this_server_does_not_know_is_refused() {
    let pair = pair().await;
    let id = sent(&pair, r#"{"summary": "Disk hot", "choices": ["Silence"]}"#).await;
    write_state(&pair.app, &id, "snoozed").await;
    let path = format!("/exchanges/{id}/reply");
    let (status, _, text) = request(&pair.app, "PUT", &path, &pair.recipient, &[], "Silence").await;
    assert_eq!(status, StatusCode::CONFLICT, "{text}");
    assert!(text.contains("the exchange is snoozed"), "{text}");
}
