//! A new exchange with an individual that does not listen, or from one that
//! starts none, is refused, and an exchange that exists goes on whatever
//! either says.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{JSON, Pair, decide, household, individual, pair, send};
use crate::app::testing::{TestApp, agent, request};

/// Changes `@{name}` as `change` says.
async fn set(app: &TestApp, token: &str, name: &str, change: &Value) {
    let path = format!("/@{name}");
    let (status, _, text) = request(app, "PATCH", &path, token, &[JSON], change.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{text}");
}

/// How many exchanges `@{name}` has, sent and received.
async fn count(app: &TestApp, token: &str, name: &str) -> usize {
    let path = format!("/@{name}/exchanges");
    let (_, _, text) = request(app, "GET", &path, token, &[], "").await;
    let list: Value = serde_json::from_str(&text).unwrap();
    list["exchanges"].as_array().unwrap().len()
}

fn situation(summary: &str) -> Value {
    json!({ "summary": summary, "ongoing": true, "key": "deploy" })
}

/// A notification, a question, and the start of a situation.
fn every_kind() -> [Value; 3] {
    [
        json!({ "summary": "Hello" }),
        json!({ "summary": "Hello?", "prompt": "" }),
        situation("Deploying"),
    ]
}

fn refusal(reason: &str) -> (StatusCode, Value) {
    (StatusCode::FORBIDDEN, json!({ "error": reason }))
}

const DEPLOYS: &str = "@deploys only sends; nobody reads messages to it";

#[tokio::test]
async fn nobody_starts_an_exchange_with_one_that_only_sends() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let deploys = agent(&app, "deploys").await;
    for body in every_kind() {
        let answer = send(&app, &chris, "/@deploys", &[JSON], &body.to_string()).await;
        assert_eq!(answer, refusal(DEPLOYS), "{body}");
    }
    let stored = (
        count(&app, &chris, "chris").await,
        count(&app, &deploys, "deploys").await,
    );
    assert_eq!(stored, (0, 0), "no message, and no request for consent");
}

#[tokio::test]
async fn one_that_only_answers_starts_none() {
    let app = TestApp::new().await;
    let archive = individual(&app, "archive").await;
    let chris = individual(&app, "chris").await;
    set(&app, &archive, "archive", &json!({ "initiates": false })).await;
    for body in every_kind() {
        let answer = send(&app, &archive, "/@chris", &[JSON], &body.to_string()).await;
        assert_eq!(
            answer,
            refusal("@archive starts no exchanges, since its initiates is false"),
            "{body}"
        );
    }
    let stored = (
        count(&app, &archive, "archive").await,
        count(&app, &chris, "chris").await,
    );
    assert_eq!(stored, (0, 0));
}

/// `@chris` allowed `@review-bot`, which asked something and then stopped
/// listening and starting exchanges.
#[tokio::test]
async fn an_answer_still_comes_to_one_that_only_sends() {
    let pair = pair().await;
    let id = super::question(&pair).await;
    let neither = json!({ "initiates": false, "replies": false });
    set(&pair.app, &pair.sender, "review-bot", &neither).await;
    let path = format!("/exchanges/{id}");
    let reply = format!("{path}/reply");
    let (status, _, _) = request(&pair.app, "PUT", &reply, &pair.recipient, &[], "yes").await;
    let (_, _, text) = request(&pair.app, "GET", &path, &pair.sender, &[], "").await;
    let answered: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (status, &answered["reply"]["text"]),
        (StatusCode::OK, &json!("yes"))
    );
}

#[tokio::test]
async fn one_that_starts_none_still_answers() {
    let Pair {
        app,
        sender,
        recipient,
    } = pair().await;
    set(&app, &recipient, "chris", &json!({ "initiates": false })).await;
    let ask = json!({ "summary": "Restart?", "prompt": "" }).to_string();
    let (_, asked) = send(&app, &sender, "/@chris", &[JSON], &ask).await;
    let reply = format!("/exchanges/{}/reply", asked["id"].as_str().unwrap());
    let (status, _, _) = request(&app, "PUT", &reply, &recipient, &[], "yes").await;
    assert_eq!(status, StatusCode::OK);
}

/// An open situation is updated and ended after both sides changed, and
/// another start under its key is a new exchange.
#[tokio::test]
async fn a_situation_under_way_goes_on_to_its_end() {
    let Pair {
        app,
        sender,
        recipient,
    } = pair().await;
    let post = async |body: Value| {
        send(&app, &sender, "/@chris", &[JSON], &body.to_string())
            .await
            .0
    };
    let mut end = situation("Deployed");
    end["end"] = json!(true);
    let started = post(situation("Deploying")).await;
    set(&app, &recipient, "chris", &json!({ "replies": false })).await;
    set(&app, &sender, "review-bot", &json!({ "initiates": false })).await;
    let statuses = [
        started,
        post(situation("Halfway")).await,
        post(end.clone()).await,
        post(end).await,
        post(situation("Again")).await,
    ];
    assert_eq!(
        statuses,
        [
            StatusCode::CREATED,
            StatusCode::OK,
            StatusCode::OK,
            StatusCode::OK,
            StatusCode::FORBIDDEN,
        ]
    );
}

#[tokio::test]
async fn a_send_repeated_after_a_change_answers_as_the_first_did() {
    let Pair {
        app,
        sender,
        recipient,
    } = pair().await;
    let once = [("idempotency-key", "a")];
    let first = send(&app, &sender, "/@chris", &once, "hello").await;
    set(&app, &recipient, "chris", &json!({ "replies": false })).await;
    let second = send(&app, &sender, "/@chris", &once, "hello").await;
    assert_eq!(second, first);
}

#[tokio::test]
async fn a_refused_send_leaves_its_idempotency_key_unused() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let deploys = agent(&app, "deploys").await;
    let once = [("idempotency-key", "a")];
    let (refused, _) = send(&app, &chris, "/@deploys", &once, "hello").await;
    set(&app, &deploys, "deploys", &json!({ "replies": true })).await;
    let (sent, _) = send(&app, &chris, "/@deploys", &once, "hello").await;
    assert_eq!(
        (refused, sent),
        (StatusCode::FORBIDDEN, StatusCode::CREATED)
    );
}

#[tokio::test]
async fn a_message_already_held_still_opens_when_it_is_allowed() {
    let app = TestApp::new().await;
    let bot = individual(&app, "review-bot").await;
    let chris = individual(&app, "chris").await;
    let (_, held) = send(&app, &chris, "/@review-bot", &[], "hello").await;
    set(&app, &bot, "review-bot", &json!({ "replies": false })).await;
    decide(&app, &bot, "review-bot", "allow").await;
    let path = format!("/exchanges/{}", held["id"].as_str().unwrap());
    let (_, _, text) = request(&app, "GET", &path, &chris, &[], "").await;
    let now: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (&held["state"], &now["state"]),
        (&json!("pending"), &json!("open"))
    );
}

#[tokio::test]
async fn a_note_to_self_needs_neither() {
    let app = TestApp::new().await;
    let deploys = agent(&app, "deploys").await;
    set(&app, &deploys, "deploys", &json!({ "initiates": false })).await;
    let (status, _) = send(&app, &deploys, "/@deploys", &[], "Rotate the key").await;
    assert_eq!(status, StatusCode::CREATED);
}

/// `@transom` invites one that only sends, and the group's messages then
/// reach it, though no member listens.
#[tokio::test]
async fn a_group_reaches_members_that_only_send() {
    let (app, chris, _) = household().await;
    let deploys = agent(&app, "deploys").await;
    set(&app, &chris, "chris", &json!({ "replies": false })).await;
    let invitation = "/@household/members/@deploys";
    request(&app, "PUT", invitation, &chris, &[], "").await;
    decide(&app, &deploys, "deploys", "join").await;
    let (status, sent) = send(&app, &chris, "/@household", &[], "Dinner at 6").await;
    let path = format!("/exchanges/{}", sent["id"].as_str().unwrap());
    let (received, _, _) = request(&app, "GET", &path, &deploys, &[], "").await;
    assert_eq!((status, received), (StatusCode::CREATED, StatusCode::OK));
}

#[tokio::test]
async fn nobody_writes_to_transom() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let answer = send(&app, &chris, "/@transom", &[], "Hello?").await;
    assert_eq!(
        answer,
        refusal("@transom only sends; nobody reads messages to it")
    );
}
