//! A message this person writes, from the outbox to the exchange it
//! makes, and the answer that comes to it.

use reqwest::Method;
use serde_json::{Value, json};

use super::*;
use crate::exchange::State;
use crate::sync::outbox::{Outbox, Queued};
use crate::testserver::failing::Failing;
use crate::writing::Message;

/// A question from `@bob` to `to`.
fn question(to: &str) -> Message {
    Message::new(to, "What changed?\n\nIn the last two releases.", true).unwrap()
}

impl App {
    /// The account signed in through a proxy that fails its POSTs.
    async fn signed_in_through_a_failing_proxy() -> (Self, Failing) {
        let mut proxy = None;
        let mut app = Self::start_after(async |pair, desktop| {
            let failing = Failing::before(&pair.server.url).await;
            keep(desktop, &failing.url, &pair.bob.token).await;
            proxy = Some(failing);
        })
        .await;
        app.snapshot(|snapshot| snapshot.loaded).await;
        (app, proxy.unwrap())
    }

    fn write(&self, message: &Message) {
        self.send(Command::Write {
            message: message.clone(),
            instead_of: None,
        });
    }

    /// Has `@bob` ask `@alice` a question, and returns its exchange's id
    /// once the account has sent it.
    async fn asks(&mut self) -> String {
        let message = question("alice");
        self.write(&message);
        self.sent_as(&message.key).await
    }

    /// The id of the exchange that the message with `key` made.
    async fn sent_as(&mut self, key: &str) -> String {
        let made = |snapshot: &Arc<Snapshot>| snapshot.sent.contains_key(key);
        self.snapshot(made).await.sent[key].clone()
    }

    /// The first message not sent, once a try to send it failed.
    async fn tried(&mut self) -> Message {
        let tried = |snapshot: &Arc<Snapshot>| {
            let mut unsent = snapshot.unsent.iter();
            unsent.any(|message| message.tried)
        };
        self.snapshot(tried).await.unsent[0].clone()
    }

    /// The one message not sent, once the server refused it.
    async fn refused(&mut self) -> Message {
        let refused = |snapshot: &Arc<Snapshot>| {
            let mut unsent = snapshot.unsent.iter();
            unsent.any(|message| message.refused.is_some())
        };
        self.snapshot(refused).await.unsent[0].clone()
    }

    /// Has `@alice` answer exchange `id` with `text`, and returns its
    /// entry once the answer is unread here.
    async fn answered(&mut self, id: &str, text: &str) -> Entry {
        let (server, alice) = (&self.pair.server, &self.pair.alice);
        let path = format!("/exchanges/{id}/reply");
        let reply = json!({ "text": text });
        server.call(Method::PUT, &path, alice, reply).await;
        self.entry(id, |entry| entry.unread_answer("@bob").is_some())
            .await
    }
}

#[tokio::test]
async fn a_message_becomes_the_exchange_it_makes() {
    let mut app = App::signed_in().await;
    let id = app.asks().await;
    let snapshot = app.snapshot(|snapshot| snapshot.unsent.is_empty()).await;
    let entry = snapshot.entry(&id).unwrap();
    assert_eq!(
        (entry.exchange.to.as_str(), entry.exchange.question),
        ("@alice", true)
    );
    assert_eq!(app.on_server(&id).await["message"]["prompt"], "");
}

#[tokio::test]
async fn a_message_written_with_the_server_away_is_sent_when_it_is_back() {
    let mut app = App::signed_in().await;
    app.pair.server.stop();
    let message = question("alice");
    app.write(&message);
    let kept = app.tried().await;
    let outbox = Outbox::open(&app.places.state.join("outbox.json"));
    assert_eq!(outbox.queued(), [Queued::Message(kept)]);
    app.pair.server.restart().await;
    app.send(Command::Woke);
    let id = app.sent_as(&message.key).await;
    assert_eq!(app.on_server(&id).await["from"], "@bob");
}

#[tokio::test]
async fn each_of_two_messages_sent_together_tells_its_page() {
    let mut app = App::signed_in().await;
    app.pair.server.stop();
    let (first, second) = (question("alice"), question("alice"));
    app.write(&first);
    app.write(&second);
    app.snapshot(|snapshot| snapshot.unsent.len() == 2).await;
    app.pair.server.restart().await;
    app.send(Command::Woke);
    let last = app.sent_as(&second.key).await;
    assert_ne!(app.sent_as(&first.key).await, last);
}

/// The server fails for now without the feed closing, as when a proxy in
/// front of it is overwhelmed, so nothing else has the outbox try again.
#[tokio::test]
async fn a_message_that_failed_while_the_feed_is_open_is_tried_again() {
    let (mut app, proxy) = App::signed_in_through_a_failing_proxy().await;
    let message = question("alice");
    app.write(&message);
    let kept = app.tried().await;
    assert_eq!((kept.key, kept.refused), (message.key.clone(), None));
    let snapshot = app.snapshot(|_| true).await;
    assert!(snapshot.connected && snapshot.stalled);
    proxy.mend();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    let id = app.sent_as(&message.key).await;
    assert_eq!(app.on_server(&id).await["from"], "@bob");
    assert!(!app.snapshot(|snapshot| !snapshot.stalled).await.stalled);
}

#[tokio::test]
async fn a_message_that_failed_once_can_be_dropped() {
    let (mut app, _proxy) = App::signed_in_through_a_failing_proxy().await;
    app.write(&question("alice"));
    let kept = app.tried().await;
    app.send(Command::Drop(kept.key));
    app.snapshot(|snapshot| snapshot.unsent.is_empty()).await;
}

#[tokio::test]
async fn a_refused_message_changed_and_not_sent_keeps_the_change() {
    let mut app = App::signed_in().await;
    app.write(&question("carol"));
    let refused = app.refused().await;
    let changed = refused
        .changed("carol", "What changed today?", true)
        .unwrap();
    app.send(Command::Rewrite(changed.clone()));
    let kept = |snapshot: &Arc<Snapshot>| snapshot.unsent == [changed.clone()];
    app.snapshot(kept).await;
    assert_eq!(app.refused().await.refused, refused.refused);
    let outbox = Outbox::open(&app.places.state.join("outbox.json"));
    assert_eq!(outbox.queued(), [Queued::Message(changed)]);
}

#[tokio::test]
async fn a_refused_message_stands_until_it_is_changed() {
    let mut app = App::signed_in().await;
    app.write(&question("carol"));
    let refused = app.refused().await;
    assert_eq!(refused.refused.as_deref(), Some("no one is named carol"));
    let changed = question("alice");
    app.send(Command::Write {
        message: changed.clone(),
        instead_of: Some(refused.key),
    });
    app.sent_as(&changed.key).await;
    app.snapshot(|snapshot| snapshot.unsent.is_empty()).await;
}

#[tokio::test]
async fn a_message_to_one_that_only_sends_is_kept_with_the_servers_reason() {
    let mut app = App::signed_in().await;
    let (server, alice) = (&app.pair.server, &app.pair.alice);
    let only_sends = json!({ "replies": false });
    server
        .call(Method::PATCH, "/@alice", alice, only_sends)
        .await;
    let message = question("alice");
    app.write(&message);
    let refused = app.refused().await;
    assert_eq!(
        (refused.body, refused.refused.as_deref()),
        (
            message.body,
            Some("@alice only sends; nobody reads messages to it")
        )
    );
}

#[tokio::test]
async fn a_refused_message_can_be_dropped() {
    let mut app = App::signed_in().await;
    app.write(&question("carol"));
    let refused = app.refused().await;
    app.send(Command::Drop(refused.key));
    app.snapshot(|snapshot| snapshot.unsent.is_empty()).await;
}

#[tokio::test]
async fn an_answer_is_posted_and_a_click_on_it_opens_the_exchange() {
    let mut app = App::signed_in().await;
    let id = app.asks().await;
    app.answered(&id, "**Two** releases\n\n- 2.4").await;
    let posted = app.posted("Two releases").unwrap();
    assert_eq!(posted.summary, "@alice replied");
    assert!(posted.body.contains("What changed?"), "{}", posted.body);
    app.desktop.invoke(posted.id, "default").await.unwrap();
    let shown = Show::Exchange {
        id,
        token: Some("test-activation-token".to_owned()),
        reply: false,
    };
    assert_eq!(app.show().await, shown);
}

#[tokio::test]
async fn an_answer_read_here_or_elsewhere_takes_its_notification_down() {
    let mut app = App::signed_in().await;
    let id = app.asks().await;
    app.answered(&id, "Two").await;
    let path = format!("/exchanges/{id}/@bob");
    let (server, bob) = (&app.pair.server, &app.pair.bob);
    server.call(Method::PUT, &path, bob, Value::Null).await;
    app.entry(&id, |entry| entry.read == Some(true)).await;
    assert_eq!(app.desktop.notifications.showing(), []);
}

#[tokio::test]
async fn dismissing_an_answer_reads_it() {
    let mut app = App::signed_in().await;
    let id = app.asks().await;
    app.answered(&id, "Two").await;
    let mut elsewhere = app.pair.elsewhere().await;
    let posted = app.posted("Two").unwrap();
    app.desktop.dismiss(posted.id).await.unwrap();
    let read = elsewhere.hears(|exchange| exchange.read == Some(true));
    assert_eq!(read.await.id, id);
}

/// A situation `@bob` asks `@alice` about, whose next revision asks
/// again. The server then has no answer for him to read.
#[tokio::test]
async fn an_answer_is_no_longer_news_once_its_situation_asks_again() {
    let mut app = App::signed_in().await;
    let asks = json!({ "summary": "Disk", "ongoing": true, "key": "disk", "prompt": "" });
    let (server, bob) = (&app.pair.server, &app.pair.bob);
    let id = server.send(bob, "@alice", asks.clone()).await;
    app.answered(&id, "Clean it").await;
    let (server, bob) = (&app.pair.server, &app.pair.bob);
    server.send(bob, "@alice", asks).await;
    let again = app.entry(&id, |entry| entry.exchange.revision == 2).await;
    assert_eq!((again.read, again.exchange.reply), (None, None));
    assert_eq!(again.exchange.state, State::Open);
    assert_eq!(app.desktop.notifications.showing(), []);
}
