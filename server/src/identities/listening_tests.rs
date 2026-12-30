//! `initiates` and `replies`: what each kind of identity starts with, who
//! sets them, and who sees them.

use axum::http::StatusCode;
use redis::AsyncCommands;
use serde_json::{Value, json};

use crate::app::testing::{TestApp, agent, decide, individual, send};
use crate::signin::SESSION_PREFIX;
use crate::signin::sessions::{self, Kind, SignedIn};

async fn call(
    app: &TestApp,
    method: &str,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (status, _, text) = send(app, method, path, Some(token), body).await;
    (status, serde_json::from_str(&text).unwrap())
}

/// The `initiates` and `replies` of an identity as it was described.
fn settings(described: &Value) -> [Value; 2] {
    [described["initiates"].clone(), described["replies"].clone()]
}

/// The settings of `path` as `token` sees them.
async fn seen(app: &TestApp, token: &str, path: &str) -> [Value; 2] {
    settings(&call(app, "GET", path, token, None).await.1)
}

const BOTH: [Value; 2] = [Value::Bool(true), Value::Bool(true)];
const ONLY_SENDS: [Value; 2] = [Value::Bool(true), Value::Bool(false)];

#[tokio::test]
async fn whoever_claims_a_name_with_an_issuers_token_only_sends() {
    let app = TestApp::new().await;
    let token = app.issuer.token("deploys-subject");
    let (_, claimed) = call(&app, "PUT", "/@deploys", &token, None).await;
    let shown = seen(&app, &token, "/@deploys").await;
    assert_eq!((settings(&claimed), shown), (ONLY_SENDS, ONLY_SENDS));
}

#[tokio::test]
async fn whoever_the_issuer_names_does_both() {
    let app = TestApp::new().await;
    let token = app.issuer.token_named("chris-subject", "chris");
    assert_eq!(seen(&app, &token, "/@chris").await, BOTH);
}

/// A first request that is a `PUT` of the issuer's name makes the same
/// individual as any other first request.
#[tokio::test]
async fn whoever_claims_the_name_their_issuer_gives_them_does_both() {
    let app = TestApp::new().await;
    let token = app.issuer.token_named("alice-subject", "Alice");
    let (status, claimed) = call(&app, "PUT", "/@alice", &token, None).await;
    assert_eq!((status, settings(&claimed)), (StatusCode::CREATED, BOTH));
}

#[tokio::test]
async fn whoever_claims_another_name_than_their_issuers_only_sends() {
    let app = TestApp::new().await;
    let token = app.issuer.token_named("deploys-subject", "ci-runner");
    let (status, claimed) = call(&app, "PUT", "/@deploys", &token, None).await;
    assert_eq!(
        (status, settings(&claimed)),
        (StatusCode::CREATED, ONLY_SENDS)
    );
}

/// A person whose name was taken chooses one from the session they
/// signed in to.
#[tokio::test]
async fn whoever_claims_a_name_from_a_session_does_both() {
    let app = TestApp::new().await;
    let person = SignedIn {
        issuer: app.issuer.url.clone(),
        subject: "sam-subject".to_owned(),
        name: String::new(),
        refresh: String::new(),
    };
    let session = sessions::start(&app.app, &person, Kind::App).await.unwrap();
    let token = format!("{SESSION_PREFIX}{session}");
    let (status, claimed) = call(&app, "PUT", "/@sam", &token, None).await;
    assert_eq!((status, settings(&claimed)), (StatusCode::CREATED, BOTH));
}

#[tokio::test]
async fn each_is_set_without_the_other() {
    let app = TestApp::new().await;
    let token = agent(&app, "review-bot").await;
    let changes = [
        (json!({ "replies": true }), [true, true]),
        (json!({ "initiates": false }), [false, true]),
        (json!({ "display_name": "Review bot" }), [false, true]),
        (
            json!({ "initiates": true, "replies": false }),
            [true, false],
        ),
    ];
    for (change, expected) in changes {
        let (status, answer) =
            call(&app, "PATCH", "/@review-bot", &token, Some(change.clone())).await;
        assert_eq!(
            (status, settings(&answer)),
            (StatusCode::OK, expected.map(Value::Bool)),
            "{change}"
        );
    }
}

#[tokio::test]
async fn claiming_a_name_again_leaves_them_alone() {
    let app = TestApp::new().await;
    let bot = agent(&app, "review-bot").await;
    let listens = json!({ "replies": true });
    call(&app, "PATCH", "/@review-bot", &bot, Some(listens)).await;
    let chris = individual(&app, "chris").await;
    let (_, bots) = call(&app, "PUT", "/@review-bot", &bot, None).await;
    let (_, persons) = call(&app, "PUT", "/@chris", &chris, None).await;
    assert_eq!((settings(&bots), settings(&persons)), (BOTH, BOTH));
}

#[tokio::test]
async fn an_identity_stored_without_them_does_both() {
    let app = TestApp::new().await;
    let token = agent(&app, "review-bot").await;
    let store = &app.app.store;
    let mut connection = store.connection().await.unwrap();
    let id: String = connection
        .hget(store.key("names"), "review-bot")
        .await
        .unwrap();
    let removed: i64 = connection
        .hdel(
            store.key(&format!("identity:{id}")),
            &["initiates", "replies"],
        )
        .await
        .unwrap();
    assert_eq!(
        (removed, seen(&app, &token, "/@review-bot").await),
        (2, BOTH)
    );
}

#[tokio::test]
async fn only_the_individual_sets_its_own() {
    let app = TestApp::new().await;
    agent(&app, "deploys").await;
    let chris = individual(&app, "chris").await;
    let listens = json!({ "replies": true });
    let (status, _) = call(&app, "PATCH", "/@deploys", &chris, Some(listens)).await;
    assert_eq!(
        (status, seen(&app, &chris, "/@deploys").await),
        (StatusCode::FORBIDDEN, ONLY_SENDS)
    );
}

#[tokio::test]
async fn a_group_has_none_to_set() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    call(&app, "PUT", "/@household", &chris, None).await;
    for setting in ["initiates", "replies"] {
        let change = json!({ "name": "family", setting: true });
        let answer = call(&app, "PATCH", "/@household", &chris, Some(change)).await;
        let refusal = "@household is a group, and only its members have initiates and replies";
        assert_eq!(
            answer,
            (StatusCode::BAD_REQUEST, json!({ "error": refusal }))
        );
    }
    let (status, _) = call(&app, "GET", "/@household", &chris, None).await;
    assert_eq!(status, StatusCode::OK, "the name in the change is not set");
}

/// `@household`, of `@chris`, who listens, and `@deploys`, which does not.
#[tokio::test]
async fn a_group_listens_when_a_member_besides_the_caller_does() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let deploys = agent(&app, "deploys").await;
    let outsider = agent(&app, "review-bot").await;
    let (_, made) = call(&app, "PUT", "/@household", &chris, None).await;
    call(&app, "PUT", "/@household/members/@deploys", &chris, None).await;
    decide(&app, &deploys, "deploys", "join").await;
    let replies = [
        settings(&made)[1].clone(),
        seen(&app, &chris, "/@household").await[1].clone(),
        seen(&app, &deploys, "/@household").await[1].clone(),
        seen(&app, &outsider, "/@household").await[1].clone(),
    ];
    assert_eq!(replies, [false, false, true, true].map(Value::Bool));
}

#[tokio::test]
async fn a_group_starts_nothing() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    call(&app, "PUT", "/@household", &chris, None).await;
    assert_eq!(seen(&app, &chris, "/@household").await[0], false);
}

#[tokio::test]
async fn transom_only_sends() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    assert_eq!(seen(&app, &chris, "/@transom").await, ONLY_SENDS);
}
