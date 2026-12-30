//! Whom an individual can write to without being held, at
//! `/@{name}/contacts`.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{JSON, decide, household, individual, pair, send};
use crate::app::testing::{TestApp, agent, request};

async fn contacts(app: &TestApp, token: &str, name: &str) -> (StatusCode, Value) {
    let path = format!("/@{name}/contacts");
    let (status, _, text) = request(app, "GET", &path, token, &[], "").await;
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// The names in `token`'s contacts, in order.
async fn names(app: &TestApp, token: &str, name: &str) -> Vec<String> {
    let (status, answer) = contacts(app, token, name).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer["contacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|contact| contact["name"].as_str().unwrap().to_owned())
        .collect()
}

/// `@household` with both `@chris` and `@spouse` in it.
async fn both_at_home() -> (TestApp, String, String) {
    let (app, chris, spouse) = household().await;
    let invitation = "/@household/members/@spouse";
    request(&app, "PUT", invitation, &chris, &[], "").await;
    decide(&app, &spouse, "spouse", "join").await;
    (app, chris, spouse)
}

/// Changes `@{name}` as `change` says.
async fn set(app: &TestApp, token: &str, name: &str, change: &str) {
    let path = format!("/@{name}");
    let (status, _, text) = request(app, "PATCH", &path, token, &[JSON], change.to_owned()).await;
    assert_eq!(status, StatusCode::OK, "{text}");
}

const LISTENS: &str = r#"{"replies": true}"#;
const ONLY_SENDS: &str = r#"{"replies": false}"#;

/// Signs in an individual named `name` that `@{to}`, as `token`, allows.
async fn allowed(app: &TestApp, name: &str, token: &str, to: &str) -> String {
    let sender = individual(app, name).await;
    send(app, &sender, &format!("/@{to}"), &[], "hello").await;
    decide(app, token, to, "allow").await;
    sender
}

#[tokio::test]
async fn describes_each_as_its_identity_does() {
    let (app, chris, _) = both_at_home().await;
    let bot = allowed(&app, "review-bot", &chris, "chris").await;
    let named = r#"{"display_name": "Review bot"}"#;
    request(&app, "PATCH", "/@review-bot", &bot, &[JSON], named).await;
    let (_, answer) = contacts(&app, &chris, "chris").await;
    assert_eq!(
        answer,
        json!({ "contacts": [
            {
                "name": "household",
                "kind": "group",
                "display_name": null,
                "picture": null,
                "initiates": false,
                "replies": true,
            },
            {
                "name": "review-bot",
                "kind": "individual",
                "display_name": "Review bot",
                "picture": null,
                "initiates": true,
                "replies": true,
            },
        ] })
    );
}

#[tokio::test]
async fn those_written_to_last_come_first_and_the_rest_by_name() {
    let (app, chris, _) = both_at_home().await;
    for name in ["zebra", "deploy-bot", "alerts"] {
        allowed(&app, name, &chris, "chris").await;
    }
    for to in ["/@zebra", "/@household", "/@zebra", "/@chris"] {
        send(&app, &chris, to, &[], "hello").await;
    }
    assert_eq!(
        names(&app, &chris, "chris").await,
        ["zebra", "household", "alerts", "deploy-bot"]
    );
}

#[tokio::test]
async fn lists_those_written_to_only_while_they_admit_the_sender() {
    let pair = pair().await;
    individual(&pair.app, "stranger").await;
    send(&pair.app, &pair.sender, "/@stranger", &[], "hello").await;
    // `@chris` allowed `@review-bot`, which has allowed no one.
    assert_eq!(
        names(&pair.app, &pair.sender, "review-bot").await,
        ["chris"]
    );
}

#[tokio::test]
async fn leaves_out_someone_allowed_who_declined_the_caller() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let bot = individual(&app, "review-bot").await;
    send(&app, &chris, "/@review-bot", &[], "hello").await;
    decide(&app, &bot, "review-bot", "decline").await;
    send(&app, &bot, "/@chris", &[], "hello").await;
    decide(&app, &chris, "chris", "allow").await;
    assert_eq!(names(&app, &chris, "chris").await, Vec::<String>::new());
}

#[tokio::test]
async fn one_that_only_sends_is_listed_once_it_listens() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let deploys = agent(&app, "deploys").await;
    send(&app, &deploys, "/@chris", &[], "Deployed").await;
    decide(&app, &chris, "chris", "allow").await;
    let before = names(&app, &chris, "chris").await;
    set(&app, &deploys, "deploys", LISTENS).await;
    let listening = names(&app, &chris, "chris").await;
    send(&app, &chris, "/@deploys", &[], "Again, please").await;
    set(&app, &deploys, "deploys", ONLY_SENDS).await;
    let after = names(&app, &chris, "chris").await;
    assert_eq!(
        [before, listening, after],
        [vec![], vec!["deploys".to_owned()], vec![]]
    );
}

#[tokio::test]
async fn a_group_is_listed_while_another_member_listens() {
    let (app, chris, spouse) = both_at_home().await;
    set(&app, &spouse, "spouse", ONLY_SENDS).await;
    assert_eq!(names(&app, &chris, "chris").await, Vec::<String>::new());
    assert_eq!(names(&app, &spouse, "spouse").await, ["household"]);
}

#[tokio::test]
async fn a_deleted_group_is_no_contact() {
    let (app, chris, _) = household().await;
    send(&app, &chris, "/@household", &[], "hello").await;
    let leaving = "/@household/members/@chris";
    request(&app, "DELETE", leaving, &chris, &[], "").await;
    assert_eq!(names(&app, &chris, "chris").await, Vec::<String>::new());
}

#[tokio::test]
async fn they_are_the_callers_alone() {
    let (app, chris, spouse) = household().await;
    let former = r#"{"name": "partner"}"#;
    request(&app, "PATCH", "/@spouse", &spouse, &[JSON], former).await;
    let statuses = [
        contacts(&app, &chris, "partner").await.0,
        contacts(&app, &chris, "household").await.0,
        contacts(&app, &spouse, "spouse").await.0,
        contacts(&app, &spouse, "nobody").await.0,
    ];
    assert_eq!(
        statuses,
        [
            StatusCode::FORBIDDEN,
            StatusCode::FORBIDDEN,
            StatusCode::PERMANENT_REDIRECT,
            StatusCode::NOT_FOUND,
        ]
    );
}
