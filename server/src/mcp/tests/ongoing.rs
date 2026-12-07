//! Situations that last: started and updated with notify, listed with
//! `going_on`, waited on with check, and ended with end.

use std::time::Duration;

use serde_json::{Value, json};

use super::{Session, pair};
use crate::app::testing::request;

/// The names of a row's fields, sorted.
fn names(row: &Value) -> Vec<String> {
    let mut names: Vec<_> = row.as_object().unwrap().keys().cloned().collect();
    names.sort();
    names
}

const ROW: [&str; 12] = [
    "disposition",
    "expires",
    "from",
    "key",
    "started",
    "state",
    "summary",
    "to",
    "until",
    "updated",
    "urgency",
    "url",
];

/// A situation about a hot disk, from `@review-bot` to `@chris`.
fn disk(summary: &str) -> Value {
    json!({
        "to": "@chris", "summary": summary, "body": "Namespaces: storage",
        "disposition": "problem", "key": "disk", "ongoing": true, "ttl": "1h",
    })
}

#[tokio::test]
async fn starts_updates_and_ends_a_situation_by_its_key() {
    let (app, session, chris) = pair().await;
    let before = jiff::Timestamp::now().to_string();
    let (started, _) = session.call("notify", disk("Disk hot")).await;
    let (updated, _) = session.call("notify", disk("Disk hotter")).await;
    let chris_session = Session::open(&app.app, &chris).await;
    let (going, _) = chris_session.call("going_on", json!({})).await;
    let row = &going["going_on"][0];
    assert_eq!(
        (
            updated["id"] == started["id"],
            updated["revision"].as_u64(),
            going["going_on"].as_array().unwrap().len(),
            names(row),
            row["summary"].as_str(),
        ),
        (
            true,
            Some(2),
            1,
            ROW.map(str::to_owned).to_vec(),
            Some("Disk hotter")
        )
    );
    let (ended, _) = session
        .call(
            "end",
            json!({ "to": "@chris", "key": "disk", "summary": "Cooled" }),
        )
        .await;
    let (now, _) = chris_session.call("going_on", json!({})).await;
    let (then, _) = chris_session
        .call("going_on", json!({ "since": before }))
        .await;
    assert_eq!(
        (
            ended["state"].as_str(),
            ended["ended_by"].as_str(),
            ended["message"]["summary"].as_str(),
            ended["message"]["body"].as_str(),
            ended["message"]["disposition"].as_str(),
        ),
        (
            Some("ended"),
            Some("sender"),
            Some("Cooled"),
            Some("Namespaces: storage"),
            Some("resolved")
        )
    );
    assert_eq!(
        (
            now["going_on"].as_array().unwrap().len(),
            then["going_on"][0]["ended_by"].as_str(),
        ),
        (0, Some("sender"))
    );
}

#[tokio::test]
async fn a_recipient_ends_a_situation_by_its_url() {
    let (app, session, chris) = pair().await;
    let (started, _) = session.call("notify", disk("Disk hot")).await;
    let chris_session = Session::open(&app.app, &chris).await;
    let (ended, _) = chris_session
        .call("end", json!({ "exchange": started["url"] }))
        .await;
    let (again, _) = session
        .call("end", json!({ "exchange": started["id"] }))
        .await;
    assert_eq!(
        (ended["ended_by"].as_str(), again),
        (Some("@chris"), json!({ "ended": false }))
    );
}

#[tokio::test]
async fn an_end_that_finds_nothing_open_says_so() {
    let (_, session, _) = pair().await;
    let (ended, error) = session
        .call("end", json!({ "to": "@chris", "key": "never-started" }))
        .await;
    assert_eq!((ended, error), (json!({ "ended": false }), false));
}

#[tokio::test]
async fn a_late_retry_of_an_older_episode_is_ignored() {
    let (_, session, _) = pair().await;
    let mut first = disk("Disk hot");
    first["started"] = json!("2026-12-04T14:02:00Z");
    session.call("notify", first).await;
    let mut late = disk("Disk hot");
    late["started"] = json!("2026-12-04T13:00:00Z");
    let (ignored, _) = session.call("notify", late).await;
    assert_eq!(ignored, json!({ "applied": false }));
}

#[tokio::test]
async fn check_waits_until_a_situation_ends() {
    let (app, session, chris) = pair().await;
    let (started, _) = session.call("notify", disk("Disk hot")).await;
    let id = started["id"].as_str().unwrap().to_owned();
    let waiting = session.call("check", json!({ "exchange": id, "wait": 10 }));
    let ending = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        request(
            &app,
            "POST",
            &format!("/exchanges/{id}/end"),
            &chris,
            &[],
            "",
        )
        .await;
    };
    let ((checked, _), ()) = tokio::join!(waiting, ending);
    assert_eq!(checked["state"], "ended");
}

#[tokio::test]
async fn reports_a_situation_it_cannot_list_or_end() {
    let (_, session, _) = pair().await;
    let (notification, _) = session
        .call("notify", json!({ "to": "@chris", "summary": "FYI" }))
        .await;
    let calls = [
        json!({}),
        json!({ "to": "@chris" }),
        json!({ "exchange": notification["id"] }),
        json!({ "exchange": "01NOPE" }),
        json!({ "to": "@nobody", "key": "disk" }),
    ];
    let mut failed: Vec<_> = Vec::new();
    for arguments in calls {
        failed.push(session.call("end", arguments).await.1);
    }
    failed.push(
        session
            .call("going_on", json!({ "since": "yesterday" }))
            .await
            .1,
    );
    assert_eq!(failed, [true; 6]);
}

#[tokio::test]
async fn going_on_since_a_time_leaves_out_a_withdrawn_situation() {
    let (app, session, chris) = pair().await;
    let before = jiff::Timestamp::now().to_string();
    let (withdrawn, _) = session.call("notify", disk("Disk hot")).await;
    session
        .call("withdraw", json!({ "exchange": withdrawn["id"] }))
        .await;
    let mut ended = disk("Fan failed");
    ended["key"] = json!("fan");
    session.call("notify", ended).await;
    session
        .call("end", json!({ "to": "@chris", "key": "fan" }))
        .await;
    let chris_session = Session::open(&app.app, &chris).await;
    let (then, _) = chris_session
        .call("going_on", json!({ "since": before }))
        .await;
    let states: Vec<_> = then["going_on"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["summary"].clone(), row["state"].clone()))
        .collect();
    assert_eq!(states, [(json!("Fan failed"), json!("ended"))]);
}
