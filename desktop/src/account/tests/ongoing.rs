//! An ongoing situation through the account: its notification as its
//! revisions arrive and when it ends, its place in the tray, a reply to
//! its current revision, and an end made here.

use serde_json::{Value, json};

use super::*;
use crate::exchange::State;

/// A situation `@alice` reports to `@bob` under the key `disk`, with
/// `summary`, at `urgency`, offering Silence.
fn disk(summary: &str, urgency: &str) -> Value {
    json!({ "summary": summary, "ongoing": true, "key": "disk", "urgency": urgency,
            "disposition": "problem",
            "choices": [{ "label": "Silence", "id": "silence" }] })
}

impl App {
    /// Has `@alice` send `message` to `@bob`, and returns the id of the
    /// exchange it started or updated once the account has `revision`.
    async fn reported(&mut self, message: Value, revision: u64) -> String {
        let (server, alice) = (&self.pair.server, &self.pair.alice);
        let id = server.send(alice, "@bob", message).await;
        self.entry(&id, |entry| entry.exchange.revision == revision)
            .await;
        id
    }
}

#[tokio::test]
async fn a_quiet_revision_redraws_the_notification_and_a_rise_to_urgent_sounds() {
    let mut app = App::signed_in().await;
    let id = app.reported(disk("Disk hot", "high"), 1).await;
    let started = app.posted("Disk hot").unwrap();
    assert!(started.sound.is_some());
    app.reported(disk("Disk hotter", "high"), 2).await;
    let quiet = app.posted("Disk hotter").unwrap();
    assert_eq!((quiet.id, quiet.posts, quiet.sound), (started.id, 2, None));
    app.reported(disk("Disk on fire", "urgent"), 3).await;
    let rose = app.posted("Disk on fire").unwrap();
    assert_eq!(rose.posts, 3);
    assert!(rose.sound.is_some());
    assert_eq!(app.entry(&id, |_| true).await.exchange.alerted, 3);
}

#[tokio::test]
async fn a_dismissed_notification_stays_dismissed_through_a_quiet_revision() {
    let mut app = App::signed_in().await;
    app.reported(disk("Disk hot", "high"), 1).await;
    let started = app.posted("Disk hot").unwrap();
    app.desktop.dismiss(started.id).await.unwrap();
    let id = app.reported(disk("Disk hotter", "high"), 2).await;
    app.entry(&id, |entry| entry.read == Some(true)).await;
    assert_eq!(app.desktop.notifications.showing(), []);
}

#[tokio::test]
async fn an_end_redraws_the_notification_with_how_it_ended_and_no_buttons() {
    let mut app = App::signed_in().await;
    let id = app.reported(disk("Disk hot", "high"), 1).await;
    let started = app.posted("Disk hot").unwrap();
    let path = format!("/exchanges/{id}/end");
    let (server, alice) = (&app.pair.server, &app.pair.alice);
    server
        .call(reqwest::Method::POST, &path, alice, Value::Null)
        .await;
    app.entry(&id, |entry| entry.exchange.state == State::Ended)
        .await;
    let ended = app.posted("Resolved after").unwrap();
    assert_eq!((ended.id, ended.sound), (started.id, None));
    assert_eq!(ended.actions, [("default".to_owned(), "Open".to_owned())]);
}

#[tokio::test]
async fn a_choice_answers_the_revision_the_account_holds_and_the_situation_goes_on() {
    let mut app = App::signed_in().await;
    app.reported(disk("Disk hot", "high"), 1).await;
    let id = app.reported(disk("Disk hotter", "high"), 2).await;
    let posted = app.posted("Disk hotter").unwrap();
    app.desktop
        .invoke(posted.id, "choice:silence")
        .await
        .unwrap();
    let answered = app.entry(&id, |entry| entry.exchange.reply.is_some()).await;
    assert_eq!(answered.exchange.state, State::Open);
    assert_eq!(app.on_server(&id).await["reply"]["choice"], "silence");
}

#[tokio::test]
async fn a_situation_is_listed_under_ongoing_and_an_urgent_one_reddens_the_icon() {
    let mut app = App::signed_in().await;
    let id = app.reported(disk("Disk hot", "urgent"), 1).await;
    app.entry(&id, |_| true).await;
    let lines = app.menu().await.lines();
    let ongoing = lines.iter().position(|line| line == "(Ongoing)").unwrap();
    assert_eq!(lines[ongoing + 1], "@alice: Disk hot >");
    assert_eq!(lines[ongoing + 2], "  Silence");
    let tray = app.tray().await;
    let icon: String = tray.property("IconName").await.unwrap();
    let count: String = tray.property("XAyatanaLabel").await.unwrap();
    assert_eq!((icon.as_str(), count.as_str()), ("sh.transom-urgent", ""));
}

#[tokio::test]
async fn an_end_made_here_ends_the_situation_for_everyone() {
    let mut app = App::signed_in().await;
    let id = app.reported(disk("Disk hot", "high"), 1).await;
    app.send(Command::End(id.clone()));
    let settled = |entry: &Entry| entry.exchange.state == State::Ended && !entry.ending;
    let ended = app.entry(&id, settled).await;
    assert_eq!(ended.exchange.ended_by.as_deref(), Some("@bob"));
    assert_eq!(app.on_server(&id).await["ended_by"], "@bob");
}
