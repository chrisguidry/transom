//! Starting an ongoing exchange, and the sends that cannot start one.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::super::pair;
use super::{alert, from_now, millis, now_as, post, start, with};

#[tokio::test]
async fn a_start_is_an_open_ongoing_exchange_at_its_first_revision() {
    let pair = pair().await;
    let started = from_now(-600);
    let exchange = start(&pair, &with(alert(), &json!({ "started": started }))).await;
    let seen = now_as(&pair, &pair.recipient, &exchange).await;
    assert_eq!(
        [
            "state",
            "ongoing",
            "revision",
            "until",
            "ended",
            "ended_by",
            "alerted",
            "waiting",
            "replyable",
        ]
        .map(|field| seen[field].clone()),
        [
            json!("open"),
            json!(true),
            json!(1),
            Value::Null,
            Value::Null,
            Value::Null,
            json!(1),
            json!(false),
            json!(true),
        ]
    );
    assert_eq!(
        (
            millis(&seen["started"]),
            seen["updated"] == seen["alerted_at"]
        ),
        (millis(&json!(started)), true)
    );
}

#[tokio::test]
async fn a_start_without_started_started_when_it_was_sent() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    assert_eq!(exchange["started"], exchange["created"]);
}

#[tokio::test]
async fn a_known_end_is_the_deadline() {
    let pair = pair().await;
    let until = from_now(3600);
    let exchange = start(&pair, &with(alert(), &json!({ "until": until }))).await;
    assert_eq!(
        (millis(&exchange["until"]), millis(&exchange["expires"])),
        (millis(&json!(until)), millis(&json!(until)))
    );
}

#[tokio::test]
async fn a_lease_counts_from_the_send() {
    let pair = pair().await;
    let exchange = start(&pair, &with(alert(), &json!({ "ttl": "25h" }))).await;
    let lease = millis(&exchange["expires"]) - millis(&exchange["created"]);
    assert_eq!(lease, 25 * 60 * 60 * 1000);
}

#[tokio::test]
async fn a_start_that_names_no_lease_lasts_the_ongoing_ttl() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    let lease = millis(&exchange["expires"]) - millis(&exchange["created"]);
    assert_eq!(lease, 7 * 24 * 60 * 60 * 1000);
}

#[tokio::test]
async fn a_choice_that_lasts_says_for_how_long() {
    let pair = pair().await;
    let exchange = start(&pair, &alert()).await;
    assert_eq!(exchange["message"]["choices"][0]["for"], 3600);
}

#[tokio::test]
async fn sends_that_cannot_start_or_change_a_situation_are_refused() {
    let pair = pair().await;
    let notification = json!({ "summary": "Disk hot", "key": "disk" });
    let refused = [
        with(alert(), &json!({ "until": from_now(-60) })),
        with(alert(), &json!({ "until": from_now(3600), "ttl": 60 })),
        with(alert(), &json!({ "started": from_now(600) })),
        with(notification.clone(), &json!({ "until": from_now(3600) })),
        with(notification.clone(), &json!({ "started": from_now(-60) })),
        json!({ "summary": "Disk cool", "end": true }),
        with(
            notification,
            &json!({ "choices": [{ "label": "Silence", "for": "1h" }] }),
        ),
        with(
            alert(),
            &json!({ "choices": [{ "label": "Silence", "for": 0 }] }),
        ),
        with(alert(), &json!({ "until": "tomorrow" })),
    ];
    for body in refused {
        let (status, answer) = post(&pair, &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body} answered {answer}");
    }
}

#[tokio::test]
async fn an_ongoing_start_replaces_the_open_message_with_its_key() {
    let pair = pair().await;
    let (_, earlier) = post(&pair, &json!({ "summary": "Disk hot", "key": "disk" })).await;
    let exchange = start(&pair, &alert()).await;
    assert_eq!(
        (
            exchange["replaces"].clone(),
            now_as(&pair, &pair.recipient, &earlier).await["state"].clone()
        ),
        (earlier["id"].clone(), json!("replaced"))
    );
}

#[tokio::test]
async fn an_ongoing_start_without_a_key_is_its_own_exchange() {
    let pair = pair().await;
    let body = json!({ "summary": "Maintenance", "ongoing": true });
    let first = start(&pair, &body).await;
    let second = start(&pair, &body).await;
    assert_ne!(first["id"], second["id"]);
}

#[tokio::test]
async fn a_form_and_headers_carry_the_fields_of_a_situation() {
    let pair = pair().await;
    let until = from_now(3600);
    let (status, _, text) = crate::app::testing::request(
        &pair.app,
        "POST",
        "/@chris?ongoing=true&key=maintenance",
        &pair.sender,
        &[("until", until.as_str())],
        "The cluster is in maintenance",
    )
    .await;
    let exchange: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (
            status,
            exchange["ongoing"].clone(),
            millis(&exchange["until"])
        ),
        (StatusCode::CREATED, json!(true), millis(&json!(until)))
    );
}
