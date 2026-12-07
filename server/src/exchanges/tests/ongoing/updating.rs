//! Updating an ongoing exchange, by its key or its URL, and the sound each
//! revision makes.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::super::pair;
use super::{alert, call, from_now, millis, now_as, post, start, with};
use crate::app::testing::request;
use crate::exchanges::records::now;
use crate::exchanges::repeat_due;

const MINUTE: i64 = 60 * 1000;

#[tokio::test]
async fn a_send_with_the_key_updates_the_open_exchange() {
    let pair = pair().await;
    let started = from_now(-600);
    let exchange = start(&pair, &with(alert(), &json!({ "started": started }))).await;
    let update = json!({ "summary": "Disk hotter on node-3", "key": "disk" });
    let (status, headers, text) = request(
        &pair.app,
        "POST",
        "/@chris",
        &pair.sender,
        &[super::super::JSON],
        update.to_string(),
    )
    .await;
    let updated: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (
            status,
            headers["location"].to_str().unwrap().to_owned(),
            updated["id"].clone(),
            updated["revision"].clone(),
            updated["started"].clone(),
            updated["message"]["summary"].clone(),
            updated["message"]["body"].clone(),
        ),
        (
            StatusCode::OK,
            format!("/exchanges/{}", exchange["id"].as_str().unwrap()),
            exchange["id"].clone(),
            json!(2),
            exchange["started"].clone(),
            json!("Disk hotter on node-3"),
            Value::Null,
        )
    );
}

#[tokio::test]
async fn every_send_is_a_revision_even_the_same_one_again() {
    let pair = pair().await;
    start(&pair, &alert()).await;
    start_again(&pair).await;
    let updated = start_again(&pair).await;
    assert_eq!(updated["revision"], 3);
}

/// Sends the alert again, as Alertmanager's daily resend does.
async fn start_again(pair: &super::super::Pair) -> Value {
    let (status, updated) = post(pair, &alert()).await;
    assert_eq!(status, StatusCode::OK);
    updated
}

#[tokio::test]
async fn patch_updates_an_exchange_by_its_url() {
    let pair = pair().await;
    let exchange = start(&pair, &json!({ "summary": "Upgrading", "ongoing": true })).await;
    let path = format!("/exchanges/{}/message", exchange["id"].as_str().unwrap());
    let (status, updated) = call(
        &pair,
        "PATCH",
        &path,
        &pair.sender,
        &json!({ "summary": "Upgrading: 2 of 3 nodes" }),
    )
    .await;
    assert_eq!(
        (
            status,
            updated["revision"].clone(),
            updated["ongoing"].clone()
        ),
        (StatusCode::OK, json!(2), json!(true))
    );
}

#[tokio::test]
async fn only_an_ongoing_exchange_takes_a_patch_and_only_from_its_sender() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let (_, notification) = post(&pair, &json!({ "summary": "Backup finished" })).await;
    let path =
        |exchange: &Value| format!("/exchanges/{}/message", exchange["id"].as_str().unwrap());
    let body = json!({ "summary": "Changed" });
    let statuses = [
        call(&pair, "PATCH", &path(&exchange), &pair.recipient, &body)
            .await
            .0,
        call(&pair, "PATCH", &path(&notification), &pair.sender, &body)
            .await
            .0,
    ];
    assert_eq!(statuses, [StatusCode::FORBIDDEN, StatusCode::CONFLICT]);
}

#[tokio::test]
async fn a_patch_of_an_ended_exchange_is_a_conflict() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    let path = format!("/exchanges/{}/message", exchange["id"].as_str().unwrap());
    let (status, _) = call(
        &pair,
        "PATCH",
        &path,
        &pair.sender,
        &json!({ "summary": "x" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

/// Starts the alert at `from`, has `@chris` read it, updates it to `to`,
/// and returns what `@chris` sees then: the revision that sounded last,
/// and whether he has read it.
async fn sounded(from: &str, to: &str) -> (Value, Value) {
    let pair = pair().await;
    let exchange = start(&pair, &with(alert(), &json!({ "urgency": from }))).await;
    let read = format!("/exchanges/{}/@chris", exchange["id"].as_str().unwrap());
    request(&pair.app, "PUT", &read, &pair.recipient, &[], "").await;
    post(&pair, &with(alert(), &json!({ "urgency": to }))).await;
    let list = call(
        &pair,
        "GET",
        "/@chris/exchanges?ongoing=true",
        &pair.recipient,
        &Value::Null,
    )
    .await
    .1;
    let seen = &list["exchanges"][0];
    (seen["alerted"].clone(), seen["read"].clone())
}

#[tokio::test]
async fn only_an_urgency_higher_than_any_that_sounded_sounds_again() {
    let cases = [
        ("high", "high", (json!(1), json!(true))),
        ("high", "low", (json!(1), json!(true))),
        ("high", "urgent", (json!(2), json!(false))),
    ];
    for (from, to, expected) in cases {
        assert_eq!(sounded(from, to).await, expected, "{from} to {to}");
    }
}

#[tokio::test]
async fn a_known_end_holds_through_an_update_that_names_no_lease() {
    let pair = pair().await;
    let until = from_now(3600);
    start(&pair, &with(alert(), &json!({ "until": until }))).await;
    let (_, updated) = post(&pair, &json!({ "summary": "Still hot", "key": "disk" })).await;
    assert_eq!(
        (millis(&updated["until"]), millis(&updated["expires"])),
        (millis(&json!(until)), millis(&json!(until)))
    );
}

#[tokio::test]
async fn an_update_that_names_no_lease_renews_by_the_ttl_it_started_with() {
    let pair = pair().await;
    start(&pair, &with(alert(), &json!({ "ttl": 600 }))).await;
    let (_, updated) = post(&pair, &json!({ "summary": "Still hot", "key": "disk" })).await;
    let renewed = millis(&updated["expires"]) - now();
    assert_eq!(
        (
            updated["message"]["ttl"].clone(),
            (590_000..=600_000).contains(&renewed)
        ),
        (json!(600), true)
    );
}

#[tokio::test]
async fn an_update_older_than_the_episode_is_ignored() {
    let pair = pair().await;
    start(&pair, &with(alert(), &json!({ "started": from_now(-60) }))).await;
    let late = with(alert(), &json!({ "started": from_now(-3600) }));
    assert_eq!(
        post(&pair, &late).await,
        (StatusCode::OK, json!({ "applied": false }))
    );
}

#[tokio::test]
async fn an_update_below_urgent_cancels_the_repeats_and_a_rise_schedules_them() {
    let pair = pair().await;
    start(&pair, &with(alert(), &json!({ "urgency": "urgent" }))).await;
    post(&pair, &alert()).await;
    let app = &pair.app.app;
    let after_calming = repeat_due(app, now() + 31 * MINUTE).await.unwrap();
    let pair = super::super::pair().await;
    start(&pair, &alert()).await;
    post(&pair, &with(alert(), &json!({ "urgency": "urgent" }))).await;
    let after_rising = repeat_due(&pair.app.app, now() + 6 * MINUTE).await.unwrap();
    assert_eq!((after_calming, after_rising), (0, 1));
}

#[tokio::test]
async fn the_key_stays_the_one_it_started_with() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let path = format!("/exchanges/{}/message", exchange["id"].as_str().unwrap());
    let body = json!({ "summary": "Disk hot", "key": "memory" });
    call(&pair, "PATCH", &path, &pair.sender, &body).await;
    let seen = now_as(&pair, &pair.sender, &exchange).await;
    assert_eq!(seen["message"]["key"], "disk");
}
