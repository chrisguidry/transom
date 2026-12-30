//! Whoever you allowed, you can answer: a grant from one individual to
//! another lets the one who gave it write to the one who has it, unless
//! that one declined them.

use serde_json::{Value, json};

use super::{JSON, Pair, decide, household, individual, pair, send};
use crate::app::testing::{TestApp, request};

/// The state of a message `body` that `token` sends to `to`.
async fn sent(app: &TestApp, token: &str, to: &str, body: &Value) -> Value {
    send(app, token, to, &[JSON], &body.to_string()).await.1["state"].clone()
}

fn note() -> Value {
    json!({ "body": "What changed overnight?", "prompt": "" })
}

/// Takes back the grant that lets `sender` send to `recipient`, by their
/// names.
async fn revoke(app: &TestApp, recipient: &str, sender: &str) {
    let store = &app.app.store;
    let mut connection = store.connection().await.unwrap();
    let ids: Vec<String> = redis::cmd("HMGET")
        .arg(store.key("names"))
        .arg(&[recipient, sender])
        .query_async(&mut connection)
        .await
        .unwrap();
    let removed: i64 = redis::cmd("SREM")
        .arg(store.key(&format!("accepts:{}", ids[0])))
        .arg(&ids[1])
        .query_async(&mut connection)
        .await
        .unwrap();
    assert_eq!(removed, 1);
}

#[tokio::test]
async fn a_grant_covers_both_directions_until_it_is_taken_back() {
    let Pair { app, recipient, .. } = pair().await;
    let granted = sent(&app, &recipient, "/@review-bot", &note()).await;
    revoke(&app, "chris", "review-bot").await;
    let revoked = sent(&app, &recipient, "/@review-bot", &note()).await;
    assert_eq!((granted, revoked), (json!("open"), json!("pending")));
}

#[tokio::test]
async fn a_situation_reaches_whoever_the_sender_allowed() {
    let Pair { app, recipient, .. } = pair().await;
    let situation = json!({ "summary": "Away", "ongoing": true, "key": "away" });
    let state = sent(&app, &recipient, "/@review-bot", &situation).await;
    assert_eq!(state, "open");
}

#[tokio::test]
async fn a_groups_grant_lets_no_member_write_to_the_sender() {
    let (app, chris, _) = household().await;
    let bot = individual(&app, "review-bot").await;
    send(&app, &bot, "/@household", &[], "hello").await;
    decide(&app, &chris, "household", "allow").await;
    let state = sent(&app, &chris, "/@review-bot", &note()).await;
    assert_eq!(state, "pending");
}

#[tokio::test]
async fn a_grant_to_a_member_does_not_reach_its_group() {
    let (app, chris, spouse) = household().await;
    send(&app, &chris, "/@spouse", &[], "hello").await;
    decide(&app, &spouse, "spouse", "allow").await;
    let state = sent(&app, &spouse, "/@household", &note()).await;
    assert_eq!(state, "pending");
}

/// `@review-bot` and `@chris`, where `@chris` wrote first and `@review-bot`
/// declined, and then `@chris` allowed `@review-bot`.
async fn declined_first() -> Pair {
    let app = TestApp::new().await;
    let sender = individual(&app, "review-bot").await;
    let recipient = individual(&app, "chris").await;
    send(&app, &recipient, "/@review-bot", &[], "hello").await;
    decide(&app, &sender, "review-bot", "decline").await;
    send(&app, &sender, "/@chris", &[], "hello yourself").await;
    decide(&app, &recipient, "chris", "allow").await;
    Pair {
        app,
        sender,
        recipient,
    }
}

#[tokio::test]
async fn whoever_declined_a_sender_is_still_asked() {
    let pair = declined_first().await;
    let declined = sent(&pair.app, &pair.recipient, "/@review-bot", &note()).await;
    decide(&pair.app, &pair.sender, "review-bot", "allow").await;
    let allowed = sent(&pair.app, &pair.recipient, "/@review-bot", &note()).await;
    assert_eq!((declined, allowed), (json!("pending"), json!("open")));
}

#[tokio::test]
async fn a_message_already_held_stays_held_until_it_is_answered() {
    let app = TestApp::new().await;
    let bot = individual(&app, "review-bot").await;
    let chris = individual(&app, "chris").await;
    let (_, held) = send(&app, &chris, "/@review-bot", &[], "hello").await;
    send(&app, &bot, "/@chris", &[], "hello yourself").await;
    decide(&app, &chris, "chris", "allow").await;
    let state = async || {
        let path = format!("/exchanges/{}", held["id"].as_str().unwrap());
        let (_, _, text) = request(&app, "GET", &path, &chris, &[], "").await;
        serde_json::from_str::<Value>(&text).unwrap()["state"].clone()
    };
    let before = state().await;
    decide(&app, &bot, "review-bot", "allow").await;
    assert_eq!((before, state().await), (json!("pending"), json!("open")));
}
