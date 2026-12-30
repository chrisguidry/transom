//! Asking, telling, checking, replying, withdrawing, and listing.

use std::time::Duration;

use serde_json::{Value, json};

use super::{Session, mcp, pair};
use crate::app::testing::{agent, request};

#[tokio::test]
async fn a_client_carries_on_at_another_server() {
    let (app, session, _) = pair().await;
    let other = app.replica();
    let elsewhere = Session {
        router: mcp(&other.app),
        ..session
    };
    let (exchange, error) = elsewhere
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "Still there?", "choices": ["Yes"] }),
        )
        .await;
    assert!(!error, "{exchange}");
}

#[tokio::test]
async fn a_wait_ends_when_the_server_stops() {
    let (app, session, _) = pair().await;
    app.app.stopping.cancel();
    let (exchange, _) = session
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "Anyone?", "choices": ["Yes"], "wait": 600 }),
        )
        .await;
    assert_eq!(exchange["state"], "open");
}

#[tokio::test]
async fn asks_and_returns_at_once() {
    let (_, session, _) = pair().await;
    let (exchange, error) = session
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "Merge PR #12?", "choices": ["Merge", "Hold"] }),
        )
        .await;
    assert!(!error);
    assert_eq!(
        (exchange["state"].as_str(), exchange["question"].as_bool()),
        (Some("open"), Some(true))
    );
}

#[tokio::test]
async fn asking_or_telling_one_that_only_sends_says_why_not() {
    let (app, session, _) = pair().await;
    agent(&app, "deploys").await;
    let message = json!({ "to": "@deploys", "summary": "Deploy?", "choices": ["Yes"] });
    for tool in ["ask", "notify"] {
        let refused = session.call(tool, message.clone()).await;
        let reason = json!("@deploys only sends; nobody reads messages to it");
        assert_eq!(refused, (reason, true), "{tool}");
    }
}

#[tokio::test]
async fn asks_and_waits_for_the_reply_reporting_progress() {
    let (app, session, chris) = pair().await;
    let asking = session.call_all(
        "ask",
        json!({ "to": "@chris", "summary": "Merge PR #12?", "choices": ["Merge", "Hold"], "wait": 10 }),
        true,
    );
    let replying = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (_, _, list) = request(
            &app,
            "GET",
            "/@chris/exchanges?question=true&state=open",
            &chris,
            &[],
            "",
        )
        .await;
        let list: Value = serde_json::from_str(&list).unwrap();
        let id = list["exchanges"][0]["id"].as_str().unwrap();
        request(
            &app,
            "PUT",
            &format!("/exchanges/{id}/reply"),
            &chris,
            &[],
            "Merge it",
        )
        .await;
    };
    let (messages, ()) = tokio::join!(asking, replying);
    assert!(
        messages
            .iter()
            .any(|message| message["method"] == "notifications/progress")
    );
    let text = messages.last().unwrap()["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let exchange: Value = serde_json::from_str(text).unwrap();
    assert_eq!(exchange["reply"]["text"], "Merge it");
}

#[tokio::test]
async fn asks_with_an_image() {
    let (_, session, _) = pair().await;
    let image = json!({ "name": "graph.gif", "data": "R0lGODdhIGEgZ2lm" });
    let (exchange, _) = session
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "See?", "body": "![the graph](graph.gif)", "choices": ["Yes"], "attachments": [image] }),
        )
        .await;
    assert_eq!(exchange["message"]["attachments"][0]["type"], "image/gif");
}

#[tokio::test]
async fn a_wait_that_runs_out_returns_the_open_exchange() {
    let (_, session, _) = pair().await;
    let (exchange, _) = session
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "Anyone?", "prompt": "", "wait": 1 }),
        )
        .await;
    assert_eq!(exchange["state"], "open");
}

#[tokio::test]
async fn checks_replies_withdraws_and_lists() {
    let (_, session, chris) = pair().await;
    let (asked, _) = session
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "Deploy?", "choices": ["Yes"] }),
        )
        .await;
    let id = asked["id"].as_str().unwrap();
    let (checked, _) = session.call("check", json!({ "exchange": id })).await;
    let (waited, _) = session
        .call("check", json!({ "exchange": id, "wait": 1 }))
        .await;
    assert_eq!(
        (checked["state"].as_str(), waited["state"].as_str()),
        (Some("open"), Some("open"))
    );
    let (withdrawn, _) = session.call("withdraw", json!({ "exchange": id })).await;
    let (ended, _) = session
        .call("check", json!({ "exchange": id, "wait": 10 }))
        .await;
    assert_eq!(
        (withdrawn["state"].as_str(), ended["state"].as_str()),
        (Some("withdrawn"), Some("withdrawn"))
    );
    let chris_session = Session::open(&session.app, &chris).await;
    session
        .call("notify", json!({ "to": "@chris", "summary": "FYI" }))
        .await;
    let (inbox, _) = chris_session
        .call(
            "inbox",
            json!({ "question": false, "state": "open", "limit": 1 }),
        )
        .await;
    let notification = inbox["exchanges"][0]["id"].as_str().unwrap();
    let (refused, failed) = chris_session
        .call(
            "reply",
            json!({ "exchange": notification, "text": "thanks" }),
        )
        .await;
    let (question, _) = session
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "Ship?", "choices": ["Yes"] }),
        )
        .await;
    let (replied, _) = chris_session
        .call(
            "reply",
            json!({ "exchange": question["id"], "choice": "Yes" }),
        )
        .await;
    assert_eq!(
        (
            failed,
            refused.to_string().contains("asks no question"),
            replied["state"].as_str()
        ),
        (true, true, Some("replied"))
    );
}

#[tokio::test]
async fn marks_what_arrived_read() {
    let (app, session, chris) = pair().await;
    let (sent, _) = session
        .call("notify", json!({ "to": "@chris", "summary": "FYI" }))
        .await;
    let chris_session = Session::open(&app.app, &chris).await;
    let (marked, _) = chris_session
        .call("mark_read", json!({ "exchanges": [sent["id"]] }))
        .await;
    let (unread, _) = chris_session
        .call("inbox", json!({ "read": false, "question": false }))
        .await;
    assert_eq!(marked, json!({ "read": [sent["id"]] }));
    assert!(
        !unread["exchanges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|exchange| exchange["id"] == sent["id"]),
        "{unread}"
    );
}

#[tokio::test]
async fn reports_what_went_wrong_as_an_error_result() {
    let (_, session, _) = pair().await;
    let calls = [
        ("ask", json!({ "to": "@nobody", "summary": "Hello?" })),
        ("ask", json!({ "to": "@chris" })),
        ("check", json!({ "exchange": "01NOPE" })),
        ("reply", json!({ "exchange": "01NOPE", "text": "hi" })),
        ("withdraw", json!({ "exchange": "01NOPE" })),
        ("inbox", json!({ "state": "lost" })),
        ("mark_read", json!({})),
    ];
    for (tool, arguments) in calls {
        let (_, error) = session.call(tool, arguments.clone()).await;
        assert!(error, "{tool} {arguments}");
    }
}

#[tokio::test]
async fn refuses_a_name_that_has_moved() {
    let (app, session, chris) = pair().await;
    let rename = json!({ "name": "guid.foo" }).to_string();
    request(
        &app,
        "PATCH",
        "/@chris",
        &chris,
        &[("content-type", "application/json")],
        rename,
    )
    .await;
    let (moved, error) = session
        .call("notify", json!({ "to": "@chris", "summary": "Hello?" }))
        .await;
    assert_eq!((moved, error), (json!("@chris is now @guid.foo"), true));
}

#[tokio::test]
async fn counts_what_it_sends_as_sent_over_mcp() {
    let (app, _, _) = pair().await;
    let text = crate::metrics::testing::scrape(&app).await;
    let series =
        "transom_exchanges_created_total{kind=\"notification\",issuer=\"test\",via=\"mcp\"}";
    assert_eq!(crate::metrics::testing::sample(&text, series), Some("1"));
}

#[tokio::test]
async fn names_an_exchange_by_its_url() {
    let (_, session, _) = pair().await;
    let (asked, _) = session
        .call(
            "ask",
            json!({ "to": "@chris", "summary": "Deploy?", "choices": ["Yes"] }),
        )
        .await;
    let url = format!("{}/", asked["url"].as_str().unwrap());
    let (checked, _) = session.call("check", json!({ "exchange": url })).await;
    assert_eq!(checked["id"], asked["id"]);
}

#[tokio::test]
async fn notify_takes_wait_and_returns_at_once() {
    let (_, session, _) = pair().await;
    let (sent, error) = session
        .call(
            "notify",
            json!({ "to": "@chris", "summary": "Done", "wait": 600 }),
        )
        .await;
    assert_eq!((sent["state"].as_str(), error), (Some("open"), false));
}

#[tokio::test]
async fn finds_and_answers_a_message_a_person_started() {
    let (app, session, chris) = pair().await;
    let body = json!({ "body": "What changed overnight?", "prompt": "" }).to_string();
    let json = ("content-type", "application/json");
    request(&app, "POST", "/@review-bot", &chris, &[json], body).await;
    session
        .call("notify", json!({ "to": "@chris", "summary": "Unrelated" }))
        .await;
    let (listed, _) = session
        .call("inbox", json!({ "state": "open", "question": true }))
        .await;
    let found = &listed["exchanges"][0];
    let answer = json!({ "exchange": found["id"], "text": "Two **releases**." });
    let (answered, error) = session.call("reply", answer).await;
    assert!(!error, "{answered}");
    assert_eq!(
        json!([
            listed["exchanges"].as_array().unwrap().len(),
            found["from"],
            found["message"]["body"],
            found["message"]["prompt"],
            found["waiting"],
            answered["state"],
            answered["reply"]["text"],
        ]),
        json!([
            1,
            "@chris",
            "What changed overnight?",
            "",
            true,
            "replied",
            "Two **releases**."
        ])
    );
}

#[tokio::test]
async fn marks_the_answer_to_what_it_asked_read() {
    let (app, session, chris) = pair().await;
    let ask = json!({ "to": "@chris", "summary": "Merge?", "choices": ["Merge"] });
    let (asked, _) = session.call("ask", ask).await;
    let path = format!("/exchanges/{}/reply", asked["id"].as_str().unwrap());
    request(&app, "PUT", &path, &chris, &[], "Merge").await;
    let (marked, _) = session
        .call("mark_read", json!({ "exchanges": [asked["id"]] }))
        .await;
    assert_eq!(marked["read"], json!([asked["id"]]));
}
