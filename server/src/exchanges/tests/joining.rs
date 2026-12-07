//! An invitee joining a group by putting itself in the group's members,
//! which accepts its invitation as a `join` reply does.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::household;
use crate::app::testing::{TestApp, request};

async fn put(app: &TestApp, token: &str, path: &str) -> (StatusCode, Value) {
    let (status, _, text) = request(app, "PUT", path, token, &[], "").await;
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn get(app: &TestApp, token: &str, path: &str) -> Value {
    let (_, _, text) = request(app, "GET", path, token, &[], "").await;
    serde_json::from_str(&text).unwrap()
}

/// `@household`, which `@chris` has invited `@spouse` to, and the path of
/// the invitation's exchange.
async fn invited() -> (TestApp, String, String, String) {
    let (app, chris, spouse) = household().await;
    let (_, invitation) = put(&app, &chris, "/@household/members/@spouse").await;
    let exchange = invitation["exchange"].as_str().unwrap().to_owned();
    (app, chris, spouse, exchange)
}

#[tokio::test]
async fn an_invitee_joins_by_putting_itself_in_the_members() {
    let (app, chris, spouse, _) = invited().await;
    let (status, joined) = put(&app, &spouse, "/@household/members/@spouse").await;
    let members = get(&app, &chris, "/@household/members").await;
    assert_eq!(
        (status, joined, members),
        (
            StatusCode::OK,
            json!({ "member": "@spouse" }),
            json!({ "members": ["@chris", "@spouse"] })
        )
    );
}

#[tokio::test]
async fn joining_replies_join_to_the_invitation() {
    let (app, _, spouse, exchange) = invited().await;
    put(&app, &spouse, "/@household/members/@spouse").await;
    let invitation = get(&app, &spouse, &exchange).await;
    assert_eq!(
        (&invitation["state"], &invitation["reply"]["choice"]),
        (&json!("replied"), &json!("join"))
    );
}

#[tokio::test]
async fn joining_again_answers_the_same() {
    let (app, _, spouse, _) = invited().await;
    put(&app, &spouse, "/@household/members/@spouse").await;
    let again = put(&app, &spouse, "/@household/members/@spouse").await;
    assert_eq!(again, (StatusCode::OK, json!({ "member": "@spouse" })));
}

#[tokio::test]
async fn joining_without_an_invitation_says_to_ask_for_one() {
    let (app, _, spouse) = household().await;
    let (status, refused) = put(&app, &spouse, "/@household/members/@spouse").await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (
            StatusCode::NOT_FOUND,
            Some("@household has not invited you: ask one of its members to invite you")
        )
    );
}

#[tokio::test]
async fn an_invitee_still_cannot_invite_others() {
    let (app, _, spouse, _) = invited().await;
    let (status, _) = put(&app, &spouse, "/@household/members/@chris").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
