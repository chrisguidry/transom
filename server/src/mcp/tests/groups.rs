//! Joining a group with the join tool.

use serde_json::{Value, json};

use super::{Session, individual};
use crate::app::testing::{TestApp, request};

/// `@homelab`, which `@chris` made and invited `@review-bot` to, and a
/// session as `@review-bot`.
async fn invited() -> (TestApp, String, Session) {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let agent = individual(&app, "review-bot").await;
    request(&app, "PUT", "/@homelab", &chris, &[], "").await;
    request(
        &app,
        "PUT",
        "/@homelab/members/@review-bot",
        &chris,
        &[],
        "",
    )
    .await;
    let session = Session::open(&app.app, &agent).await;
    (app, chris, session)
}

async fn members(app: &TestApp, token: &str) -> Value {
    let (_, _, text) = request(app, "GET", "/@homelab/members", token, &[], "").await;
    serde_json::from_str(&text).unwrap()
}

#[tokio::test]
async fn join_accepts_an_invitation() {
    let (app, chris, session) = invited().await;
    let joined = session.call("join", json!({ "group": "@homelab" })).await;
    assert_eq!(
        (joined, members(&app, &chris).await),
        (
            (json!({ "member": "@review-bot" }), false),
            json!({ "members": ["@chris", "@review-bot"] })
        )
    );
}

#[tokio::test]
async fn joining_again_answers_the_same() {
    let (_, _, session) = invited().await;
    session.call("join", json!({ "group": "@homelab" })).await;
    let again = session.call("join", json!({ "group": "@homelab" })).await;
    assert_eq!(again, (json!({ "member": "@review-bot" }), false));
}

#[tokio::test]
async fn join_takes_a_group_without_its_at() {
    let (app, chris, session) = invited().await;
    session.call("join", json!({ "group": "homelab" })).await;
    assert_eq!(
        members(&app, &chris).await,
        json!({ "members": ["@chris", "@review-bot"] })
    );
}

#[tokio::test]
async fn join_without_an_invitation_says_to_ask_for_one() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let agent = individual(&app, "review-bot").await;
    request(&app, "PUT", "/@homelab", &chris, &[], "").await;
    let session = Session::open(&app.app, &agent).await;
    let refused = session.call("join", json!({ "group": "@homelab" })).await;
    assert_eq!(
        refused,
        (
            json!("@homelab has not invited you: ask one of its members to invite you"),
            true
        )
    );
}

#[tokio::test]
async fn join_refuses_an_individual() {
    let (_, _, session) = invited().await;
    let (_, error) = session.call("join", json!({ "group": "@chris" })).await;
    assert!(error);
}

#[tokio::test]
async fn join_refuses_a_groups_former_name() {
    let (app, chris, session) = invited().await;
    request(
        &app,
        "PATCH",
        "/@homelab",
        &chris,
        &[("content-type", "application/json")],
        r#"{"name": "lab"}"#,
    )
    .await;
    let refused = session.call("join", json!({ "group": "@homelab" })).await;
    assert_eq!(refused, (json!("@homelab is now @lab"), true));
}
