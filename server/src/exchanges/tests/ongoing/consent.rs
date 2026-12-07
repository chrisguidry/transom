//! An ongoing exchange held for consent: consent is asked once for the
//! episode, its updates and its end go to it while it is held, and one
//! that ends while held never opens.

use axum::http::StatusCode;
use redis::AsyncCommands;
use serde_json::{Value, json};

use super::super::{JSON, decide, individual, send};
use super::alert;
use crate::app::testing::{TestApp, request};
use crate::exchanges::expiry;
use crate::exchanges::ongoing::outbox::send_due;
use crate::exchanges::records::now;

/// `@chris`, and `@ci-bot`, which he has not allowed.
async fn stranger() -> (TestApp, String, String) {
    let app = TestApp::new().await;
    let bot = individual(&app, "ci-bot").await;
    let chris = individual(&app, "chris").await;
    (app, bot, chris)
}

async fn post(app: &TestApp, token: &str, body: &Value) -> (StatusCode, Value) {
    send(app, token, "/@chris", &[JSON], &body.to_string()).await
}

async fn seen(app: &TestApp, token: &str, exchange: &Value) -> Value {
    let path = format!("/exchanges/{}", exchange["id"].as_str().unwrap());
    let (_, _, text) = request(app, "GET", &path, token, &[], "").await;
    serde_json::from_str(&text).unwrap()
}

/// How many consent requests `@chris` has had.
async fn asked(app: &TestApp, chris: &str) -> usize {
    let (_, _, text) = request(app, "GET", "/@chris/exchanges", chris, &[], "").await;
    let list: Value = serde_json::from_str(&text).unwrap();
    let exchanges = list["exchanges"].as_array().unwrap();
    exchanges
        .iter()
        .filter(|exchange| exchange["from"] == "@transom")
        .count()
}

#[tokio::test]
async fn an_update_goes_to_the_held_exchange_without_asking_again() {
    let (app, bot, chris) = stranger().await;
    let (status, held) = post(&app, &bot, &alert()).await;
    let (_, updated) = post(&app, &bot, &alert()).await;
    assert_eq!(
        (
            status,
            held["state"].clone(),
            updated["id"] == held["id"],
            updated["revision"].clone(),
            asked(&app, &chris).await
        ),
        (StatusCode::CREATED, json!("pending"), true, json!(2), 1)
    );
}

#[tokio::test]
async fn consent_opens_the_held_exchange_at_its_latest_revision() {
    let (app, bot, chris) = stranger().await;
    let (_, held) = post(&app, &bot, &alert()).await;
    post(&app, &bot, &alert()).await;
    decide(&app, &chris, "chris", "allow").await;
    let opened = seen(&app, &chris, &held).await;
    assert_eq!(
        (opened["state"].clone(), opened["revision"].clone()),
        (json!("open"), json!(2))
    );
}

#[tokio::test]
async fn an_exchange_that_ends_while_held_never_opens() {
    let (app, bot, chris) = stranger().await;
    let (_, held) = post(&app, &bot, &alert()).await;
    post(&app, &bot, &json!({ "key": "disk", "end": true })).await;
    decide(&app, &chris, "chris", "allow").await;
    let (_, later) = post(&app, &bot, &alert()).await;
    assert_eq!(
        (
            seen(&app, &chris, &held).await["state"].clone(),
            later["state"].clone()
        ),
        (json!("ended"), json!("open"))
    );
}

#[tokio::test]
async fn a_lease_that_runs_out_while_held_ends_it() {
    let (app, bot, chris) = stranger().await;
    let body = super::with(alert(), &json!({ "ttl": 60 }));
    let (_, held) = post(&app, &bot, &body).await;
    expiry::expire_due(&app.app, now() + 61_000).await.unwrap();
    let ended = seen(&app, &chris, &held).await;
    assert_eq!(
        (ended["state"].clone(), ended["ended_by"].clone()),
        (json!("ended"), json!("deadline"))
    );
}

#[tokio::test]
async fn a_lease_still_runs_out_after_consent_lets_it_through() {
    let (app, bot, chris) = stranger().await;
    let body = super::with(alert(), &json!({ "ttl": 60 }));
    let (_, held) = post(&app, &bot, &body).await;
    decide(&app, &chris, "chris", "allow").await;
    expiry::expire_due(&app.app, now() + 61_000).await.unwrap();
    let ended = seen(&app, &chris, &held).await;
    assert_eq!(
        (ended["state"].clone(), ended["ended_by"].clone()),
        (json!("ended"), json!("deadline"))
    );
}

#[tokio::test]
async fn a_consent_request_retried_after_the_end_asks_nothing() {
    let (app, bot, chris) = stranger().await;
    let (_, held) = post(&app, &bot, &alert()).await;
    post(&app, &bot, &json!({ "key": "disk", "end": true })).await;
    let store = &app.app.store;
    let mut connection = store.connection().await.unwrap();
    let asking: Vec<String> = connection.keys(store.key("consent:*")).await.unwrap();
    let () = connection.del(asking).await.unwrap();
    let item = format!("{}:1:held", held["id"].as_str().unwrap());
    let () = connection
        .zadd(store.key("announcements"), item, now())
        .await
        .unwrap();
    send_due(&app.app, now()).await.unwrap();
    assert_eq!(asked(&app, &chris).await, 1);
}
