//! A POST sent again with the same `Idempotency-Key`: it creates nothing,
//! and answers with what the first one did.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{JSON, Pair, individual, pair, send};
use crate::app::testing::{TestApp, request};
use crate::exchanges::idempotency::{Claim, KEPT, Key};
use crate::exchanges::{records, retention};

/// Sends `body` from the pair's sender to `@chris` through `app`, with the
/// idempotency key `key`.
async fn once(app: &TestApp, pair: &Pair, key: &str, body: &Value) -> (StatusCode, Value) {
    let headers = [JSON, ("idempotency-key", key)];
    send(app, &pair.sender, "/@chris", &headers, &body.to_string()).await
}

fn note() -> Value {
    json!({ "summary": "Deployed", "prompt": "" })
}

fn situation() -> Value {
    json!({ "summary": "Disk hot", "ongoing": true, "key": "disk" })
}

/// How many exchanges `@chris` has received from the pair's sender.
async fn received(pair: &Pair) -> usize {
    let path = "/@chris/exchanges";
    let (_, _, text) = request(&pair.app, "GET", path, &pair.recipient, &[], "").await;
    let list: Value = serde_json::from_str(&text).unwrap();
    let from = |exchange: &&Value| exchange["from"] == "@review-bot";
    list["exchanges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(from)
        .count()
}

#[tokio::test]
async fn every_kind_of_send_is_done_once() {
    let mut end = situation();
    end["end"] = json!(true);
    let mut older = situation();
    older["started"] = json!("2020-01-01T00:00:00Z");
    let sends = [
        (vec![], note(), StatusCode::CREATED),
        (vec![], situation(), StatusCode::CREATED),
        (vec![situation()], situation(), StatusCode::OK),
        (vec![situation()], end.clone(), StatusCode::OK),
        (vec![situation()], older, StatusCode::OK),
        (vec![], end, StatusCode::OK),
    ];
    for (before, body, status) in sends {
        let pair = pair().await;
        for body in before {
            send(
                &pair.app,
                &pair.sender,
                "/@chris",
                &[JSON],
                &body.to_string(),
            )
            .await;
        }
        let first = once(&pair.app, &pair, "a", &body).await;
        let count = received(&pair).await;
        let second = once(&pair.app, &pair, "a", &body).await;
        assert_eq!(first.0, status, "{body}: {}", first.1);
        assert_eq!((&second, received(&pair).await), (&first, count), "{body}");
    }
}

#[tokio::test]
async fn an_end_that_found_nothing_ends_nothing_later() {
    let pair = pair().await;
    let mut end = situation();
    end["end"] = json!(true);
    once(&pair.app, &pair, "a", &end).await;
    let (_, started) = once(&pair.app, &pair, "b", &situation()).await;
    once(&pair.app, &pair, "a", &end).await;
    let path = format!("/exchanges/{}", started["id"].as_str().unwrap());
    let (_, _, text) = request(&pair.app, "GET", &path, &pair.sender, &[], "").await;
    let state = serde_json::from_str::<Value>(&text).unwrap()["state"].clone();
    assert_eq!(state, "open");
}

#[tokio::test]
async fn the_second_answers_with_the_exchange_as_it_is_now() {
    let pair = pair().await;
    let (_, first) = once(&pair.app, &pair, "a", &note()).await;
    let path = format!("/exchanges/{}/reply", first["id"].as_str().unwrap());
    let reply = json!({ "text": "Thanks" }).to_string();
    request(&pair.app, "PUT", &path, &pair.recipient, &[JSON], reply).await;
    let headers = [JSON, ("idempotency-key", "a"), ("prefer", "wait=30")];
    let body = note().to_string();
    let (_, second) = send(&pair.app, &pair.sender, "/@chris", &headers, &body).await;
    assert_eq!(
        (&second["id"], &second["reply"]["text"]),
        (&first["id"], &json!("Thanks"))
    );
}

#[tokio::test]
async fn a_key_is_its_senders_own_and_names_one_send_whatever_it_says() {
    let pair = pair().await;
    let other = individual(&pair.app, "deploy-bot").await;
    let headers = [("idempotency-key", "a")];
    let ids = [
        send(&pair.app, &pair.sender, "/@chris", &headers, "one").await,
        send(&pair.app, &pair.sender, "/@deploy-bot", &headers, "two").await,
        send(&pair.app, &other, "/@chris", &headers, "one").await,
    ]
    .map(|(_, exchange)| exchange["id"].clone());
    assert_eq!((ids[0] == ids[1], ids[0] == ids[2]), (true, false));
}

#[tokio::test]
async fn sends_that_race_with_one_key_create_one_exchange() {
    for body in [note(), situation()] {
        let pair = pair().await;
        let replica = pair.app.replica();
        let before = received(&pair).await;
        let sends = (0..8).map(|n| {
            let app = if n % 2 == 0 { &pair.app } else { &replica };
            once(app, &pair, "a", &body)
        });
        let answers = futures_util::future::join_all(sends).await;
        let first = &answers[0].1["id"];
        assert!(first.is_string(), "{answers:?}");
        for (status, exchange) in &answers {
            assert_eq!((*status, &exchange["id"]), (StatusCode::CREATED, first));
        }
        assert_eq!(received(&pair).await, before + 1);
    }
}

/// The record's key of a POST by the pair's sender with the key `a`.
async fn record(pair: &Pair) -> Key {
    let (_, exchange) = send(&pair.app, &pair.sender, "/@chris", &[], "hi").await;
    let id = exchange["id"].as_str().unwrap();
    let found = records::load(&pair.app.app.store, id).await.unwrap();
    let records::Found::Exchange(exchange) = found else {
        panic!("{id} is stored");
    };
    let headers = [("idempotency-key", "a")].map(|(name, value)| {
        (
            axum::http::HeaderName::from_static(name),
            axum::http::HeaderValue::from_static(value),
        )
    });
    Key::of(&headers.into_iter().collect(), &exchange.sender)
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn a_claim_writes_nothing_when_another_send_used_its_key() {
    let pair = pair().await;
    let key = record(&pair).await;
    let app = &pair.app.app;
    let before = Claim::on(app, &key).await.unwrap();
    once(&pair.app, &pair, "a", &note()).await;
    let after = Claim::on(app, &key).await.unwrap();
    for claim in [before, after] {
        let mut pipe = redis::pipe();
        pipe.atomic();
        assert!(claim.write(&mut pipe, "late").await.unwrap().is_none());
    }
}

#[tokio::test]
async fn a_key_is_kept_for_a_week() {
    let pair = pair().await;
    let key = record(&pair).await;
    let store = &pair.app.app.store;
    let mut left = Vec::new();
    let mut end = situation();
    end["end"] = json!(true);
    for body in [note(), situation(), end] {
        let mut connection = store.connection().await.unwrap();
        let () = redis::cmd("DEL")
            .arg(store.key(key.name()))
            .query_async(&mut connection)
            .await
            .unwrap();
        once(&pair.app, &pair, "a", &body).await;
        let ttl: i64 = redis::cmd("PTTL")
            .arg(store.key(key.name()))
            .query_async(&mut connection)
            .await
            .unwrap();
        left.push(KEPT - ttl < 60_000 && ttl <= KEPT);
    }
    assert_eq!(left, [true, true, true]);
}

#[tokio::test]
async fn a_refused_send_leaves_its_key_unused() {
    let pair = pair().await;
    let (refused, _) = once(&pair.app, &pair, "a", &json!({ "body": "" })).await;
    let (sent, _) = once(&pair.app, &pair, "a", &note()).await;
    assert_eq!(
        (refused, sent),
        (StatusCode::BAD_REQUEST, StatusCode::CREATED)
    );
}

#[tokio::test]
async fn a_send_whose_exchange_was_deleted_is_not_sent_again() {
    let pair = pair().await;
    let mut end = situation();
    end["end"] = json!(true);
    once(&pair.app, &pair, "a", &situation()).await;
    once(&pair.app, &pair, "b", &end).await;
    let later = records::now() + pair.app.app.retention.milliseconds() + 60_000;
    retention::delete_due(&pair.app.app, later).await.unwrap();
    let (status, _) = once(&pair.app, &pair, "a", &situation()).await;
    assert_eq!(status, StatusCode::GONE);
}

#[tokio::test]
async fn a_key_is_up_to_64_printable_characters() {
    let pair = pair().await;
    let longest = "k".repeat(64);
    let mut statuses = Vec::new();
    for key in [
        "",
        "caf\u{e9}",
        "a\tb",
        &format!("{longest}k"),
        &longest,
        "a b~",
    ] {
        statuses.push(once(&pair.app, &pair, key, &note()).await.0);
    }
    let (refused, sent) = (StatusCode::BAD_REQUEST, StatusCode::CREATED);
    assert_eq!(statuses, [refused, refused, refused, refused, sent, sent]);
}
