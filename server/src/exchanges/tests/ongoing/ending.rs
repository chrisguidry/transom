//! Ending an ongoing exchange: by its sender, by a recipient, or by its
//! lease, and the episodes of one key.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::super::{Pair, pair};
use super::{alert, call, from_now, now_as, post, start, with};
use crate::exchanges::expiry;
use crate::exchanges::records::now;

/// `POST /exchanges/{id}/end` on `exchange`, as `token`, with `body`.
async fn end(pair: &Pair, token: &str, exchange: &Value, body: &Value) -> (StatusCode, Value) {
    let path = format!("/exchanges/{}/end", exchange["id"].as_str().unwrap());
    call(pair, "POST", &path, token, body).await
}

#[tokio::test]
async fn an_end_by_key_merges_its_fields_into_the_message() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let ending = json!({ "key": "disk", "end": true, "summary": "Resolved after 38 minutes" });
    let (status, ended) = post(&pair, &ending).await;
    let message = &ended["message"];
    assert_eq!(
        (
            status,
            ended["id"].clone(),
            ended["state"].clone(),
            ended["ended_by"].clone(),
            ended["updated"] == ended["ended"],
            message["summary"].clone(),
            message["body"].clone(),
            message["disposition"].clone(),
            ended["revision"].clone(),
        ),
        (
            StatusCode::OK,
            exchange["id"].clone(),
            json!("ended"),
            json!("sender"),
            true,
            json!("Resolved after 38 minutes"),
            json!("Namespaces: storage"),
            json!("resolved"),
            json!(2),
        )
    );
}

#[tokio::test]
async fn an_end_that_names_its_disposition_keeps_it() {
    let pair = pair().await;
    start(&pair, &alert()).await;
    let ending = json!({ "key": "disk", "end": true, "disposition": "informational" });
    let (_, ended) = post(&pair, &ending).await;
    assert_eq!(ended["message"]["disposition"], "informational");
}

#[tokio::test]
async fn an_end_that_finds_nothing_open_ends_nothing() {
    let pair = pair().await;
    let ending = json!({ "key": "build", "end": true, "summary": "Build passed" });
    assert_eq!(
        post(&pair, &ending).await,
        (StatusCode::OK, json!({ "ended": false }))
    );
}

#[tokio::test]
async fn a_recipient_ends_it_by_its_url_and_an_end_again_ends_nothing() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let (status, ended) = end(&pair, &pair.recipient, &exchange, &Value::Null).await;
    let again = end(&pair, &pair.recipient, &exchange, &Value::Null).await;
    assert_eq!(
        (status, ended["ended_by"].clone(), again),
        (
            StatusCode::OK,
            json!("@chris"),
            (StatusCode::OK, json!({ "ended": false }))
        )
    );
}

#[tokio::test]
async fn a_recipients_end_gives_no_fields() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let body = json!({ "summary": "Fixed it" });
    let (status, _) = end(&pair, &pair.recipient, &exchange, &body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn its_sender_ends_it_by_its_url_with_final_fields() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let body = json!({ "body": "Fan replaced" });
    let (_, ended) = end(&pair, &pair.sender, &exchange, &body).await;
    assert_eq!(
        (ended["ended_by"].clone(), ended["message"]["body"].clone()),
        (json!("sender"), json!("Fan replaced"))
    );
}

#[tokio::test]
async fn end_true_on_a_patch_ends_it() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let path = format!("/exchanges/{}/message", exchange["id"].as_str().unwrap());
    let (_, ended) = call(&pair, "PATCH", &path, &pair.sender, &json!({ "end": true })).await;
    assert_eq!(ended["state"], "ended");
}

#[tokio::test]
async fn only_an_ongoing_exchange_ends() {
    let pair = pair().await;
    let (_, notification) = post(&pair, &json!({ "summary": "Backup finished" })).await;
    let (status, _) = end(&pair, &pair.sender, &notification, &Value::Null).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_send_after_the_end_starts_another_episode() {
    let pair = pair().await;
    let first = start(&pair, &alert()).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    let second = start(&pair, &alert()).await;
    assert_ne!(first["id"], second["id"]);
}

#[tokio::test]
async fn a_late_start_of_an_episode_that_ended_is_ignored() {
    let pair = pair().await;
    let firing = with(alert(), &json!({ "started": from_now(-600) }));
    start(&pair, &firing).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    assert_eq!(
        post(&pair, &firing).await,
        (StatusCode::OK, json!({ "applied": false }))
    );
}

#[tokio::test]
async fn an_end_older_than_the_episode_is_ignored() {
    let pair = pair().await;
    start(&pair, &with(alert(), &json!({ "started": from_now(-60) }))).await;
    let ending = json!({ "key": "disk", "end": true, "started": from_now(-3600) });
    assert_eq!(
        post(&pair, &ending).await,
        (StatusCode::OK, json!({ "applied": false }))
    );
}

#[tokio::test]
async fn a_lease_that_runs_out_ends_it_with_no_end_reported() {
    let pair = pair().await;
    let exchange = start(&pair, &with(alert(), &json!({ "ttl": 60 }))).await;
    let expired = expiry::expire_due(&pair.app.app, now() + 61_000)
        .await
        .unwrap();
    let seen = now_as(&pair, &pair.recipient, &exchange).await;
    assert_eq!(
        (
            expired,
            seen["state"].clone(),
            seen["ended_by"].clone(),
            seen["message"]["disposition"].clone()
        ),
        (1, json!("ended"), json!("deadline"), json!("problem"))
    );
}

#[tokio::test]
async fn an_update_renews_the_lease() {
    let pair = pair().await;
    let exchange = start(&pair, &with(alert(), &json!({ "ttl": 60 }))).await;
    post(&pair, &with(alert(), &json!({ "ttl": 3600 }))).await;
    expiry::expire_due(&pair.app.app, now() + 61_000)
        .await
        .unwrap();
    assert_eq!(
        now_as(&pair, &pair.recipient, &exchange).await["state"],
        "open"
    );
}

#[tokio::test]
async fn a_lease_another_send_moved_is_not_ended() {
    let pair = pair().await;
    let exchange = start(&pair, &with(alert(), &json!({ "ttl": 60 }))).await;
    let id = exchange["id"].as_str().unwrap();
    let lapsed = crate::exchanges::ongoing::ending::lapse_lease(&pair.app.app, id, now()).await;
    assert_eq!(lapsed.unwrap(), Some(false));
}

#[tokio::test]
async fn its_senders_end_again_ends_nothing() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    end(&pair, &pair.sender, &exchange, &Value::Null).await;
    let again = end(&pair, &pair.sender, &exchange, &Value::Null).await;
    assert_eq!(again, (StatusCode::OK, json!({ "ended": false })));
}

#[tokio::test]
async fn a_lapse_of_an_exchange_that_already_ended_is_forgotten() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    let app = &pair.app.app;
    let id = exchange["id"].as_str().unwrap();
    let mut connection = app.store.connection().await.unwrap();
    let () = redis::AsyncCommands::zadd(&mut connection, app.store.key("expiries"), id, 0)
        .await
        .unwrap();
    let expired = expiry::expire_due(app, now()).await.unwrap();
    let due = expiry::expire_due(app, now()).await.unwrap();
    assert_eq!((expired, due), (0, 0));
}

/// Writes a revision into `exchange` that no reader can parse, as only a
/// hand edit of Redis would, so every end finds the exchange at another
/// revision than the one it read.
async fn garble(pair: &Pair, exchange: &Value) {
    let store = &pair.app.app.store;
    let mut connection = store.connection().await.unwrap();
    let key = store.key(&format!("exchange:{}", exchange["id"].as_str().unwrap()));
    let () = redis::AsyncCommands::hset(&mut connection, key, "revision", "garbled")
        .await
        .unwrap();
}

#[tokio::test]
async fn a_change_that_keeps_losing_its_race_gives_up() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    garble(&pair, &exchange).await;
    let path = format!("/exchanges/{}/message", exchange["id"].as_str().unwrap());
    let statuses = [
        call(&pair, "PATCH", &path, &pair.sender, &json!({ "end": true }))
            .await
            .0,
        end(&pair, &pair.recipient, &exchange, &Value::Null).await.0,
        call(&pair, "PATCH", &path, &pair.sender, &alert()).await.0,
    ];
    assert_eq!(statuses, [StatusCode::CONFLICT; 3]);
}
