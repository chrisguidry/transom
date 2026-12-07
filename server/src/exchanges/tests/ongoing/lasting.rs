//! What an ongoing exchange keeps while it lasts: retention never deletes
//! it while it is open, and each revision has its own attachments.

use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use redis::AsyncCommands;
use serde_json::{Value, json};

use super::super::pair;
use super::{alert, call, now_as, post, start, with};
use crate::app::testing::request;
use crate::exchanges::records::now;
use crate::exchanges::retention;

/// An image whose bytes are text, as the tests' requests read every body.
const GIF: &[u8] = b"GIF87a the rest of a gif";
const DAY: i64 = 24 * 60 * 60 * 1000;

#[tokio::test]
async fn an_open_ongoing_notification_is_never_deleted_for_its_age() {
    let pair = pair().await;
    let body = json!({ "summary": "Indexer down", "ongoing": true, "key": "indexer" });
    let exchange = start(&pair, &body).await;
    let app = &pair.app.app;
    retention::backfill(app, now()).await.unwrap();
    retention::delete_due(app, now() + 6 * DAY).await.unwrap();
    assert_eq!(
        now_as(&pair, &pair.recipient, &exchange).await["state"],
        "open"
    );
}

#[tokio::test]
async fn a_deletion_an_older_server_scheduled_for_an_open_one_is_dropped() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let app = &pair.app.app;
    let id = exchange["id"].as_str().unwrap();
    let mut connection = app.store.connection().await.unwrap();
    let deletions = app.store.key("deletions");
    let () = connection.zadd(&deletions, id, now()).await.unwrap();
    retention::delete_due(app, now()).await.unwrap();
    let scheduled: Option<i64> = connection.zscore(&deletions, id).await.unwrap();
    assert_eq!(
        (
            now_as(&pair, &pair.recipient, &exchange).await["state"].clone(),
            scheduled
        ),
        (json!("open"), None)
    );
}

#[tokio::test]
async fn retention_counts_from_the_end() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    let app = &pair.app.app;
    let kept = app.retention.milliseconds();
    let path = format!("/exchanges/{}", exchange["id"].as_str().unwrap());
    let mut statuses = Vec::new();
    for at in [now() + kept - 60_000, now() + kept + 1000] {
        retention::delete_due(app, at).await.unwrap();
        statuses.push(
            call(&pair, "GET", &path, &pair.recipient, &Value::Null)
                .await
                .0,
        );
    }
    assert_eq!(statuses, [StatusCode::OK, StatusCode::NOT_FOUND]);
}

#[tokio::test]
async fn the_backfill_schedules_an_ended_exchange_from_its_end() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    let app = &pair.app.app;
    let mut connection = app.store.connection().await.unwrap();
    let () = connection.del(app.store.key("deletions")).await.unwrap();
    retention::backfill(app, now() + DAY).await.unwrap();
    let kept = app.retention.milliseconds();
    retention::delete_due(app, now() + kept + 1000)
        .await
        .unwrap();
    let path = format!("/exchanges/{}", exchange["id"].as_str().unwrap());
    let (status, _) = call(&pair, "GET", &path, &pair.recipient, &Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deleting_the_last_episode_forgets_its_key() {
    let pair = pair().await;
    start(&pair, &alert()).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    let app = &pair.app.app;
    retention::delete_due(app, now() + app.retention.milliseconds() + 1000)
        .await
        .unwrap();
    let mut connection = app.store.connection().await.unwrap();
    let indexes: Vec<String> = connection.keys(app.store.key("ongoing:*")).await.unwrap();
    assert_eq!(indexes, Vec::<String>::new());
}

#[tokio::test]
async fn a_withdrawn_situation_frees_its_key() {
    let pair = pair().await;
    let first = start(&pair, &alert()).await;
    let path = format!("/exchanges/{}/message", first["id"].as_str().unwrap());
    call(&pair, "DELETE", &path, &pair.sender, &Value::Null).await;
    let (status, second) = post(&pair, &alert()).await;
    let app = &pair.app.app;
    let deleted = retention::delete_due(app, now() + app.retention.milliseconds() + 1000)
        .await
        .unwrap();
    let (_, updated) = post(&pair, &alert()).await;
    assert_eq!(
        (status, deleted > 0, updated["id"] == second["id"]),
        (StatusCode::CREATED, true, true)
    );
}

/// The image at `url` as `@chris` fetches it: its status and caching.
async fn fetched(pair: &super::super::Pair, url: &Value) -> (StatusCode, String) {
    let (status, headers, _) = request(
        &pair.app,
        "GET",
        url.as_str().unwrap(),
        &pair.recipient,
        &[],
        "",
    )
    .await;
    let caching = headers
        .get("cache-control")
        .map(|value| value.to_str().unwrap().to_owned())
        .unwrap_or_default();
    (status, caching)
}

#[tokio::test]
async fn an_attachment_is_served_at_its_revision_only() {
    let pair = pair().await;
    let image = json!([{ "name": "graph.gif", "data": STANDARD.encode(GIF) }]);
    let exchange = start(&pair, &with(alert(), &json!({ "attachments": image }))).await;
    let first = exchange["message"]["attachments"][0]["url"].clone();
    let (_, updated) = post(&pair, &with(alert(), &json!({ "attachments": image }))).await;
    let second = updated["message"]["attachments"][0]["url"].clone();
    let unversioned = json!(first.as_str().unwrap().split('?').next().unwrap());
    assert_eq!(
        (
            first.as_str().unwrap().ends_with("graph.gif?revision=1"),
            fetched(&pair, &first).await.0,
            fetched(&pair, &second).await,
            fetched(&pair, &unversioned).await,
        ),
        (
            true,
            StatusCode::NOT_FOUND,
            (
                StatusCode::OK,
                "private, max-age=31536000, immutable".to_owned()
            ),
            (StatusCode::OK, "private, no-cache".to_owned()),
        )
    );
}

#[tokio::test]
async fn an_update_without_attachments_has_none() {
    let pair = pair().await;
    let image = json!([{ "name": "graph.gif", "data": STANDARD.encode(GIF) }]);
    let exchange = start(&pair, &with(alert(), &json!({ "attachments": image }))).await;
    let (_, updated) = post(&pair, &alert()).await;
    let gone = json!(format!(
        "/exchanges/{}/attachments/graph.gif",
        exchange["id"].as_str().unwrap()
    ));
    assert_eq!(
        (
            updated["message"]["attachments"].clone(),
            fetched(&pair, &gone).await.0
        ),
        (json!([]), StatusCode::NOT_FOUND)
    );
}

#[tokio::test]
async fn an_end_keeps_the_attachments_it_does_not_replace() {
    let pair = pair().await;
    let image = json!([{ "name": "graph.gif", "data": STANDARD.encode(GIF) }]);
    start(&pair, &with(alert(), &json!({ "attachments": image }))).await;
    let (_, ended) = post(&pair, &json!({ "key": "disk", "end": true })).await;
    let url = ended["message"]["attachments"][0]["url"].clone();
    assert_eq!(fetched(&pair, &url).await.0, StatusCode::OK);
}

#[tokio::test]
async fn an_end_with_attachments_replaces_them() {
    let pair = pair().await;
    let image = json!([{ "name": "graph.gif", "data": STANDARD.encode(GIF) }]);
    start(&pair, &with(alert(), &json!({ "attachments": image }))).await;
    let other = json!([{ "name": "after.gif", "data": STANDARD.encode(GIF) }]);
    let ending = json!({ "key": "disk", "end": true, "attachments": other });
    let (_, ended) = post(&pair, &ending).await;
    let url = ended["message"]["attachments"][0]["url"].clone();
    assert_eq!(
        (
            url.as_str().unwrap().ends_with("after.gif?revision=2"),
            fetched(&pair, &url).await.0
        ),
        (true, StatusCode::OK)
    );
}
