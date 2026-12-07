//! The outbox: an announcement waits in Redis until a server sends it, so
//! one that a stopped server left behind is sent by the next pass, and
//! replicas that race on one key leave one exchange.

use axum::http::StatusCode;
use redis::AsyncCommands;
use serde_json::{Value, json};

use super::super::{JSON, Pair, pair, send};
use super::{alert, post, start};
use crate::app::testing::{TestApp, request};
use crate::exchanges::ongoing::outbox::send_due;
use crate::exchanges::records::now;

/// How many webhook deliveries are queued.
async fn queued(app: &TestApp) -> usize {
    let store = &app.app.store;
    let mut connection = store.connection().await.unwrap();
    connection.zcard(store.key("deliveries")).await.unwrap()
}

/// Queues announcement `item` by hand, due at `due`, as a server that
/// stopped before sending it leaves it.
async fn left(app: &TestApp, item: &str, due: i64) {
    let store = &app.app.store;
    let mut connection = store.connection().await.unwrap();
    let () = connection
        .hset(store.key(&format!("announcement:{item}")), "actor", "")
        .await
        .unwrap();
    let () = connection
        .zadd(store.key("announcements"), item, due)
        .await
        .unwrap();
}

async fn hooked() -> (Pair, Value) {
    let pair = pair().await;
    let hook = json!({ "webhook": "https://hooks.example.com/chris" }).to_string();
    request(
        &pair.app,
        "PATCH",
        "/@chris",
        &pair.recipient,
        &[JSON],
        hook,
    )
    .await;
    let exchange = start(&pair, &alert()).await;
    (pair, exchange)
}

#[tokio::test]
async fn an_announcement_left_behind_is_sent_by_the_next_pass() {
    let (pair, exchange) = hooked().await;
    let before = queued(&pair.app).await;
    let id = exchange["id"].as_str().unwrap();
    left(&pair.app, &format!("{id}:1:start"), now()).await;
    let sent = send_due(&pair.app.app, now()).await.unwrap();
    assert_eq!((sent, queued(&pair.app).await), (1, before + 1));
}

#[tokio::test]
async fn a_quiet_update_a_later_revision_overtook_sends_nothing() {
    let (pair, exchange) = hooked().await;
    post(&pair, &alert()).await;
    let before = queued(&pair.app).await;
    let id = exchange["id"].as_str().unwrap();
    left(&pair.app, &format!("{id}:1:quiet"), now()).await;
    let sent = send_due(&pair.app.app, now()).await.unwrap();
    assert_eq!((sent, queued(&pair.app).await), (1, before));
}

#[tokio::test]
async fn an_announcement_another_server_holds_is_left_to_it() {
    let (pair, exchange) = hooked().await;
    let id = exchange["id"].as_str().unwrap();
    left(&pair.app, &format!("{id}:1:start"), now() + 60_000).await;
    assert_eq!(send_due(&pair.app.app, now()).await.unwrap(), 0);
}

#[tokio::test]
async fn an_announcement_of_an_exchange_that_is_gone_is_dropped() {
    let pair = pair().await;
    left(&pair.app, "01JUNKJUNKJUNKJUNKJUNKJUNK:1:start", now()).await;
    let sent = send_due(&pair.app.app, now()).await.unwrap();
    assert_eq!(sent, 1);
}

#[tokio::test]
async fn replicas_racing_on_one_key_start_one_exchange() {
    let pair = pair().await;
    let other = pair.app.replica();
    let body = alert().to_string();
    let (first, second) = tokio::join!(
        send(&pair.app, &pair.sender, "/@chris", &[JSON], &body),
        send(&other, &pair.sender, "/@chris", &[JSON], &body),
    );
    let mut statuses = [first.0, second.0];
    statuses.sort();
    assert_eq!(
        (statuses, first.1["id"] == second.1["id"]),
        ([StatusCode::OK, StatusCode::CREATED], true)
    );
}
