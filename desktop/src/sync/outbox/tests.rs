//! The outbox's queue, kept in its file, and its delivery to a real
//! server.

use url::Url;

use super::*;
use crate::exchange::State;
use crate::testserver::{NOWHERE, Pair};

fn reply(exchange: &str, choice: &str) -> Queued {
    answer(exchange, choice, None)
}

/// A reply to `exchange` with `choice` that names `revision`.
fn answer(exchange: &str, choice: &str, revision: Option<u64>) -> Queued {
    Queued::Reply {
        exchange: exchange.to_owned(),
        sending: Sending {
            choice: Some(choice.to_owned()),
            text: None,
        },
        origin: Origin::Notification,
        revision,
    }
}

fn read(exchange: &str, read: bool) -> Queued {
    Queued::Read {
        exchange: exchange.to_owned(),
        read,
    }
}

fn path(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("transom-outbox-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    directory.join("outbox.json")
}

#[test]
fn what_is_queued_is_still_queued_after_a_restart() {
    let path = path("restart");
    let mut outbox = Outbox::open(&path);
    outbox.put(reply("a", "Yes"));
    outbox.put(read("b", true));
    let reopened = Outbox::open(&path);
    assert_eq!(reopened.queued(), [reply("a", "Yes"), read("b", true)]);
    assert_eq!(
        reopened.reply_to("a").unwrap().choice.as_deref(),
        Some("Yes")
    );
    assert_eq!(reopened.marked("b"), Some(true));
}

#[test]
fn the_first_reply_stays_and_the_last_read_mark_wins() {
    let mut outbox = Outbox::open(&path("wins"));
    outbox.put(reply("a", "Yes"));
    outbox.put(reply("a", "No"));
    outbox.put(read("a", true));
    outbox.put(read("a", false));
    assert_eq!(outbox.queued(), [reply("a", "Yes"), read("a", false)]);
}

#[test]
fn a_sent_item_leaves_the_queue_and_clear_empties_it() {
    let path = path("sent");
    let mut outbox = Outbox::open(&path);
    outbox.put(reply("a", "Yes"));
    outbox.put(read("b", true));
    outbox.sent(&reply("a", "Yes"));
    assert_eq!(Outbox::open(&path).queued(), [read("b", true)]);
    outbox.clear();
    assert_eq!(Outbox::open(&path).queued(), []);
}

/// What a run of the outbox settled, and how the run ended.
type Run = (Vec<(Queued, Settled)>, Result<(), Stopped>);

/// Sends `items` with `client` as `me`.
async fn delivered(client: &Client, me: &str, items: &[Queued]) -> Run {
    let mut settled = Vec::new();
    let report = |item, outcome| settled.push((item, outcome));
    let ended = deliver(client, me, items.to_vec(), report).await;
    (settled, ended)
}

/// Whether the server has `id` as read by `@bob`.
async fn read_on_server(pair: &Pair, id: &str) -> bool {
    let listed = pair.server.exchanges(&pair.bob).await;
    let exchange = listed.iter().find(|exchange| exchange["id"] == id);
    exchange.unwrap()["read"].as_bool().unwrap()
}

#[tokio::test]
async fn a_reply_the_server_takes_is_accepted() {
    let pair = Pair::start().await;
    let id = pair.ask("Restart?", &["Yes", "No"]).await;
    let items = [reply(&id, "Yes")];
    let (settled, ended) = delivered(&pair.client(), "@bob", &items).await;
    assert!(ended.is_ok());
    assert!(matches!(
        &settled[..],
        [(item, Settled::Accepted(exchange))] if *item == items[0] && exchange.state == State::Replied
    ));
}

#[tokio::test]
async fn a_reply_after_another_is_lost_to_it() {
    let pair = Pair::start().await;
    let id = pair.ask("Restart?", &["Yes", "No"]).await;
    pair.server.reply(&pair.bob, &id, "Yes").await;
    let (settled, ended) = delivered(&pair.client(), "@bob", &[reply(&id, "No")]).await;
    assert!(ended.is_ok());
    assert!(matches!(
        &settled[..],
        [(_, Settled::Lost { winner, .. })] if winner.choice.as_deref() == Some("Yes")
    ));
}

#[tokio::test]
async fn a_reply_the_server_would_refuse_again_is_refused_and_the_rest_is_sent() {
    let pair = Pair::start().await;
    let withdrawn = pair.ask("Restart?", &["Yes", "No"]).await;
    let client = pair.server.client(&pair.alice);
    client.withdraw(&withdrawn).await.unwrap();
    let open = pair.ask("Rotate?", &["Yes", "No"]).await;
    let items = [reply(&withdrawn, "Yes"), reply(&open, "Yes")];
    let (settled, ended) = delivered(&pair.client(), "@bob", &items).await;
    assert!(ended.is_ok());
    assert!(matches!(
        &settled[..],
        [(_, Settled::Refused(reason)), (_, Settled::Accepted(_))]
            if reason == "transom answered 409: the exchange is withdrawn"
    ));
}

#[tokio::test]
async fn an_answer_to_a_revision_that_changed_says_to_answer_again() {
    let pair = Pair::start().await;
    let situation = serde_json::json!({ "summary": "Disk hot", "ongoing": true, "key": "disk",
                            "choices": [{ "label": "Silence", "id": "silence" }] });
    let id = pair
        .server
        .send(&pair.alice, "@bob", situation.clone())
        .await;
    pair.server.send(&pair.alice, "@bob", situation).await;
    let items = [answer(&id, "silence", Some(1))];
    let (settled, ended) = delivered(&pair.client(), "@bob", &items).await;
    assert!(ended.is_ok());
    assert!(matches!(
        &settled[..],
        [(_, Settled::Refused(reason))] if reason == "The message changed first; answer again"
    ));
}

#[tokio::test]
async fn an_exchange_is_marked_unread() {
    let pair = Pair::start().await;
    let id = pair.tell("Backup finished").await;
    pair.client().mark(&id, "@bob", true).await.unwrap();
    let (settled, ended) = delivered(&pair.client(), "@bob", &[read(&id, false)]).await;
    assert!(ended.is_ok());
    assert!(matches!(&settled[..], [(_, Settled::Marked { .. })]));
    assert!(!read_on_server(&pair, &id).await);
}

#[tokio::test]
async fn every_exchange_marked_read_is_marked_after_the_replies() {
    let pair = Pair::start().await;
    let (first, second) = (pair.tell("First").await, pair.tell("Second").await);
    let asked = pair.ask("Restart?", &["Yes", "No"]).await;
    let items = [
        read(&first, true),
        reply(&asked, "Yes"),
        read(&second, true),
    ];
    let (settled, ended) = delivered(&pair.client(), "@bob", &items).await;
    assert!(ended.is_ok());
    assert!(matches!(
        &settled[..],
        [(_, Settled::Accepted(_)), (one, Settled::Marked { .. }), (other, Settled::Marked { .. })]
            if *one == items[0] && *other == items[2]
    ));
    assert!(read_on_server(&pair, &first).await);
    assert!(read_on_server(&pair, &second).await);
}

#[tokio::test]
async fn read_marks_the_server_would_refuse_again_are_each_refused() {
    let pair = Pair::start().await;
    let (first, second) = (pair.tell("First").await, pair.tell("Second").await);
    let items = [read(&first, true), read(&second, true)];
    // The server marks an exchange read only for the person who asks.
    let (settled, ended) = delivered(&pair.client(), "@alice", &items).await;
    assert!(ended.is_ok());
    assert!(matches!(
        &settled[..],
        [(_, Settled::Refused(_)), (_, Settled::Refused(_))]
    ));
    assert!(!read_on_server(&pair, &first).await);
}

/// A client of a server that cannot be reached.
fn nowhere() -> Client {
    Client::new(&Url::parse(NOWHERE).unwrap(), "token")
}

#[tokio::test]
async fn a_run_stops_at_a_reply_that_has_to_be_sent_again_later() {
    let items = [reply("a", "Yes"), reply("b", "Yes")];
    let (settled, ended) = delivered(&nowhere(), "@bob", &items).await;
    assert!(settled.is_empty());
    assert!(ended.is_err_and(|stopped| stopped.failure.transient()));
}

#[tokio::test]
async fn a_run_stops_at_read_marks_that_have_to_be_sent_again_later() {
    let (settled, ended) = delivered(&nowhere(), "@bob", &[read("a", true)]).await;
    assert!(settled.is_empty());
    assert!(ended.is_err_and(|stopped| stopped.failure.transient()));
}

/// A client whose session transom no longer takes.
fn signed_out(pair: &Pair) -> Client {
    Client::new(&pair.server.url, "not-a-token")
}

#[tokio::test]
async fn a_run_stops_settling_nothing_once_the_session_ended() {
    let pair = Pair::start().await;
    let cases = [
        vec![reply("a", "Yes"), read("b", true)],
        vec![read("b", true)],
    ];
    for items in cases {
        let (settled, ended) = delivered(&signed_out(&pair), "@bob", &items).await;
        assert!(settled.is_empty());
        let failure = ended.unwrap_err().failure;
        assert!(matches!(failure, Failure::SignedOut { .. }));
    }
}

#[test]
fn an_outbox_that_cannot_be_written_still_queues() {
    let file = path("unwritable");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "not a directory").unwrap();
    let mut outbox = Outbox::open(&file.join("outbox.json"));
    outbox.put(reply("a", "Yes"));
    assert_eq!(outbox.queued(), [reply("a", "Yes")]);
}

#[test]
fn an_end_is_queued_once() {
    let mut outbox = Outbox::open(&path("end"));
    let end = || Queued::End {
        exchange: "a".to_owned(),
    };
    outbox.put(end());
    outbox.put(end());
    assert_eq!(outbox.queued(), [end()]);
    assert!(outbox.ending("a") && !outbox.ending("b"));
}

#[tokio::test]
async fn an_end_is_settled_with_the_exchange_or_with_nothing_once_it_ended() {
    let pair = Pair::start().await;
    let started = serde_json::json!({ "summary": "Disk hot", "ongoing": true });
    let id = pair.server.send(&pair.alice, "@bob", started).await;
    let end = Queued::End {
        exchange: id.clone(),
    };
    let (settled, ended) = delivered(&pair.client(), "@bob", &[end.clone(), end]).await;
    assert!(ended.is_ok());
    assert!(
        matches!(&settled[0].1, Settled::Ended(Some(exchange)) if exchange.state == State::Ended)
    );
    assert!(matches!(&settled[1].1, Settled::Ended(None)));
}

fn message(to: &str) -> Message {
    Message::new(to, "What changed?", true).unwrap()
}

#[test]
fn a_message_keeps_its_key_over_a_restart() {
    let path = path("message");
    let written = message("alice");
    Outbox::open(&path).put(Queued::Message(written.clone()));
    let reopened = Outbox::open(&path);
    assert_eq!(reopened.messages().collect::<Vec<_>>(), [&written]);
    assert_eq!(reopened.due(), [Queued::Message(written)]);
}

#[test]
fn a_refused_message_stays_and_is_not_due_until_it_is_dropped() {
    let path = path("refused");
    let mut outbox = Outbox::open(&path);
    let (refused, waiting) = (message("carol"), message("alice"));
    outbox.put(Queued::Message(refused.clone()));
    outbox.put(Queued::Message(waiting.clone()));
    outbox.refuse(&refused.key, "no one is named carol".to_owned());
    outbox.refuse("another", "no one is named dan".to_owned());
    let mut reopened = Outbox::open(&path);
    let reasons = |outbox: &Outbox| -> Vec<Option<String>> {
        outbox.messages().map(|kept| kept.refused.clone()).collect()
    };
    let reason = Some("no one is named carol".to_owned());
    assert_eq!(reasons(&reopened), [reason, None]);
    assert_eq!(reopened.due(), [Queued::Message(waiting)]);
    reopened.drop_message(&refused.key);
    assert_eq!(reasons(&Outbox::open(&path)), [None]);
}

#[tokio::test]
async fn a_message_is_settled_as_the_exchange_it_made() {
    let pair = Pair::start().await;
    let written = message("alice");
    let (settled, _) = delivered(&pair.client(), "@bob", &[Queued::Message(written.clone())]).await;
    let [(_, Settled::Sent { key, exchange })] = settled.as_slice() else {
        panic!("{settled:?}");
    };
    assert_eq!((key, exchange.to.as_str()), (&written.key, "@alice"));
}

#[test]
fn something_of_a_kind_this_version_lacks_costs_only_itself() {
    let path = path("kinds");
    let kept = serde_json::json!([reply("a", "Yes"), { "kind": "later", "x": 1 }, read("b", true)]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, kept.to_string()).unwrap();
    let outbox = Outbox::open(&path);
    assert_eq!(outbox.queued(), [reply("a", "Yes"), read("b", true)]);
}
