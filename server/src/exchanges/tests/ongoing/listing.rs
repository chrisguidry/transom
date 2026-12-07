//! Listing what is going on: `ongoing=true` for the situations, and
//! `ended_after` for those that ended since a time.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::super::{Pair, pair};
use super::{alert, call, from_now, post, start};

/// The ids `@chris` lists at `query`.
async fn listed(pair: &Pair, query: &str) -> Vec<Value> {
    let path = format!("/@chris/exchanges?{query}");
    let (status, list) = call(pair, "GET", &path, &pair.recipient, &Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["exchanges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|exchange| exchange["id"].clone())
        .collect()
}

#[tokio::test]
async fn ongoing_lists_only_the_situations() {
    let pair = pair().await;
    let situation = start(&pair, &alert()).await;
    post(&pair, &json!({ "summary": "Backup finished" })).await;
    let (_, question) = post(&pair, &json!({ "summary": "Deploy?", "choices": ["Yes"] })).await;
    assert_eq!(
        (
            listed(&pair, "state=open&ongoing=true").await,
            listed(&pair, "state=open&question=true&ongoing=false").await,
        ),
        (vec![situation["id"].clone()], vec![question["id"].clone()])
    );
}

#[tokio::test]
async fn ended_after_lists_what_is_open_or_ended_since() {
    let pair = pair().await;
    let before = from_now(-60);
    let ended = start(&pair, &alert()).await;
    post(&pair, &json!({ "key": "disk", "end": true })).await;
    let open = start(&pair, &json!({ "summary": "Maintenance", "ongoing": true })).await;
    let after = from_now(60);
    assert_eq!(
        (
            listed(&pair, &format!("ongoing=true&ended_after={before}")).await,
            listed(&pair, &format!("ongoing=true&ended_after={after}")).await,
        ),
        (
            vec![open["id"].clone(), ended["id"].clone()],
            vec![open["id"].clone()]
        )
    );
}

#[tokio::test]
async fn ended_after_counts_a_reply_and_an_expiry_as_an_end() {
    let pair = pair().await;
    let (_, question) = post(&pair, &json!({ "summary": "Deploy?", "choices": ["Yes"] })).await;
    let path = format!("/exchanges/{}/reply", question["id"].as_str().unwrap());
    call(
        &pair,
        "PUT",
        &path,
        &pair.recipient,
        &json!({ "choice": "Yes" }),
    )
    .await;
    let (_, expiring) = post(&pair, &json!({ "summary": "Now?", "prompt": "", "ttl": 1 })).await;
    assert_eq!(expiring["state"], "open");
    crate::exchanges::expiry::expire_due(&pair.app.app, crate::exchanges::records::now() + 2000)
        .await
        .unwrap();
    let (_, withdrawn) = post(&pair, &json!({ "summary": "Later?", "prompt": "" })).await;
    let path = format!("/exchanges/{}/message", withdrawn["id"].as_str().unwrap());
    call(&pair, "DELETE", &path, &pair.sender, &Value::Null).await;
    let later = from_now(60);
    assert_eq!(
        listed(&pair, &format!("question=true&ended_after={later}")).await,
        Vec::<Value>::new()
    );
}

#[tokio::test]
async fn ended_after_must_be_a_time() {
    let pair = pair().await;
    let (status, _) = call(
        &pair,
        "GET",
        "/@chris/exchanges?ended_after=yesterday",
        &pair.recipient,
        &Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
