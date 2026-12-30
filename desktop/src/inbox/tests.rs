use super::*;
use crate::exchange::testing::{end, exchange, ongoing, question, reply};

fn entry(exchange: Exchange) -> Entry {
    Entry {
        read: exchange.read,
        exchange,
        sending: None,
        lost: None,
        ending: false,
    }
}

fn now() -> Timestamp {
    "2026-11-19T13:00:00Z".parse().unwrap()
}

#[test]
fn an_open_question_waits_and_an_unread_notification_is_unread() {
    let mut read = exchange("c");
    read.read = Some(true);
    let entries = [
        entry(question("a", &["Yes", "No"])),
        entry(exchange("b")),
        entry(read),
    ];
    let inbox = Inbox::of("@bob", &entries, now());
    assert_eq!(inbox.waiting[0].exchange.id, "a");
    assert_eq!(inbox.unread[0].entry().exchange.id, "b");
    assert_eq!(inbox.earlier[0].entry().exchange.id, "c");
    assert_eq!(inbox.markable, ["b"]);
    assert!(!inbox.is_empty());
}

#[test]
fn a_queued_answer_stops_a_question_waiting() {
    let mut answered = entry(question("a", &["Yes", "No"]));
    answered.sending = Some(Sending {
        choice: Some("Yes".to_owned()),
        text: None,
    });
    let inbox = Inbox::of("@bob", &[answered], now());
    assert_eq!(inbox.waiting, Vec::<Entry>::new());
    assert_eq!(inbox.unread.len(), 1);
}

#[test]
fn exchanges_with_one_key_are_one_row_and_a_replaced_one_is_left_out() {
    let mut first = exchange("a");
    first.message.key = Some("disk".to_owned());
    first.state = State::Replaced;
    let mut second = exchange("b");
    second.message.key = Some("disk".to_owned());
    second.replaces = Some("a".to_owned());
    second.created = "2026-11-19T12:30:00Z".parse().unwrap();
    let mut third = exchange("c");
    third.message.key = Some("disk".to_owned());
    third.created = "2026-11-19T12:45:00Z".parse().unwrap();
    let inbox = Inbox::of("@bob", &[entry(first), entry(second), entry(third)], now());
    assert_eq!(inbox.unread.len(), 1);
    assert_eq!(inbox.unread[0].ids(), ["c", "b"]);
    assert_eq!(inbox.markable, ["c", "b", "a"]);
}

#[test]
fn a_settled_request_from_transom_is_left_out() {
    let mut request = question("a", &["Allow", "Decline"]);
    request.from = TRANSOM.to_owned();
    request.state = State::Replied;
    assert!(Inbox::of("@bob", &[entry(request)], now()).is_empty());
}

#[test]
fn what_is_older_than_a_week_is_older() {
    let mut old = exchange("a");
    old.read = Some(true);
    old.created = "2026-11-01T12:00:00Z".parse().unwrap();
    let inbox = Inbox::of("@bob", &[entry(old)], now());
    assert_eq!(inbox.earlier, Vec::<Listing>::new());
    assert_eq!(inbox.older.len(), 1);
}

#[test]
fn a_recipient_may_reply_to_an_open_exchange_once() {
    let mut asked = entry(question("a", &["Yes", "No"]));
    assert!(asked.can_reply("@bob"));
    assert!(!asked.can_reply("@alice"));
    asked.sending = Some(Sending {
        choice: Some("Yes".to_owned()),
        text: None,
    });
    assert!(!asked.can_reply("@bob"));
}

#[test]
fn someone_who_is_no_recipient_or_too_late_may_not_reply() {
    let mut watched = entry(question("a", &["Yes", "No"]));
    watched.read = None;
    assert!(!watched.can_reply("@carol"));
    let mut ended = question("b", &["Yes", "No"]);
    ended.state = State::Expired;
    assert!(!entry(ended).can_reply("@bob"));
}

#[test]
fn the_servers_word_on_waiting_and_replying_comes_before_the_apps_rule() {
    let mut alert = question("a", &["Silence"]);
    alert.waiting = Some(false);
    alert.replyable = Some(false);
    let alert = entry(alert);
    assert_eq!(
        (
            alert.waits_on("@bob"),
            alert.can_reply("@bob"),
            alert.row_choices("@bob").len()
        ),
        (false, false, 0)
    );
    let mut asked = exchange("b");
    asked.waiting = Some(true);
    asked.replyable = Some(true);
    let asked = entry(asked);
    assert_eq!(
        (asked.waits_on("@bob"), asked.can_reply("@bob")),
        (true, true)
    );
}

#[test]
fn only_the_sender_may_withdraw_and_only_while_it_is_open_or_held() {
    let mut sent = question("a", &["Yes", "No"]);
    assert!(entry(sent.clone()).can_withdraw("@alice"));
    assert!(!entry(sent.clone()).can_withdraw("@bob"));
    sent.state = State::Pending;
    assert!(entry(sent.clone()).can_withdraw("@alice"));
    sent.state = State::Replied;
    assert!(!entry(sent).can_withdraw("@alice"));
}

/// A snapshot of `@bob`'s inbox with `entries`, loaded and connected.
fn snapshot(entries: Vec<Entry>) -> Snapshot {
    Snapshot {
        entries,
        loaded: true,
        connected: true,
        ..Snapshot::default()
    }
}

#[test]
fn the_page_draws_the_inbox_and_the_connection() {
    let drawn = Drawn::of("@bob", &snapshot(vec![entry(exchange("a"))]), now());
    assert_eq!(drawn.me, "@bob");
    assert_eq!(drawn.inbox.unread.len(), 1);
    assert!(drawn.loaded && drawn.connected);
}

#[test]
fn the_page_draws_again_when_the_inbox_or_the_minute_changes() {
    let first = snapshot(vec![entry(exchange("a"))]);
    let later = now() + SignedDuration::from_secs(60);
    assert_eq!(
        Drawn::of("@bob", &first, now()),
        Drawn::of("@bob", &first, now())
    );
    assert_ne!(
        Drawn::of("@bob", &first, now()),
        Drawn::of("@bob", &first, later)
    );
    let second = snapshot(vec![entry(exchange("a")), entry(exchange("b"))]);
    assert_ne!(
        Drawn::of("@bob", &first, now()),
        Drawn::of("@bob", &second, now())
    );
}

#[test]
fn a_row_offers_up_to_three_choices_without_a_prompt() {
    let few = entry(question("a", &["Yes", "No"]));
    assert_eq!(few.row_choices("@bob").len(), 2);
    let many = entry(question("b", &["1", "2", "3", "4"]));
    assert_eq!(many.row_choices("@bob"), []);
    let mut prompted = question("c", &["Yes"]);
    prompted.message.prompt = Some("Why?".to_owned());
    assert_eq!(entry(prompted).row_choices("@bob"), []);
    assert_eq!(few.row_choices("@alice"), []);
}

/// A situation from `@alice` under `key` that started at `started`.
fn situation(id: &str, key: &str, started: &str) -> Exchange {
    let mut exchange = ongoing(id, started, started);
    exchange.message.key = Some(key.to_owned());
    exchange
}

#[test]
fn a_situation_goes_on_until_it_ends_and_then_is_earlier_read_or_not() {
    let hot = situation("a", "disk", "2026-11-19T12:00:00Z");
    let mut prompted = question("b", &["Restart"]);
    prompted.ongoing = true;
    prompted.message.prompt = Some("Why?".to_owned());
    let ended = end(
        situation("c", "fan", "2026-11-19T11:00:00Z"),
        "2026-11-19T11:30:00Z",
        "sender",
    );
    let inbox = Inbox::of("@bob", &[entry(hot), entry(prompted), entry(ended)], now());
    assert_eq!(inbox.waiting[0].exchange.id, "b");
    assert_eq!(inbox.ongoing.listings[0].entry().exchange.id, "a");
    assert_eq!(inbox.unread, Vec::<Listing>::new());
    assert_eq!(inbox.earlier[0].entry().exchange.id, "c");
    assert_eq!(inbox.markable, ["c"]);
    assert_eq!(inbox.ongoing.markable, ["a"]);
}

#[test]
fn rows_sort_and_age_by_their_latest_update() {
    let mut old = exchange("a");
    old.read = Some(true);
    old.created = "2026-11-01T12:00:00Z".parse().unwrap();
    old.updated = Some("2026-11-19T12:00:00Z".parse().unwrap());
    let mut newer = exchange("b");
    newer.read = Some(true);
    newer.created = "2026-11-18T12:00:00Z".parse().unwrap();
    let inbox = Inbox::of("@bob", &[entry(newer), entry(old)], now());
    let ids: Vec<String> = inbox.earlier.iter().flat_map(Listing::ids).collect();
    assert_eq!(ids, ["a", "b"]);
}

#[test]
fn a_key_counts_the_situations_it_started_today() {
    let zone = jiff::tz::TimeZone::UTC;
    let first = end(
        situation("a", "disk", "2026-11-19T09:00:00Z"),
        "2026-11-19T09:20:00Z",
        "sender",
    );
    let second = end(
        situation("b", "disk", "2026-11-19T10:00:00Z"),
        "2026-11-19T10:20:00Z",
        "sender",
    );
    let yesterday = end(
        situation("c", "disk", "2026-11-18T10:00:00Z"),
        "2026-11-18T10:20:00Z",
        "sender",
    );
    let open = situation("d", "disk", "2026-11-19T12:00:00Z");
    let alone = situation("e", "fan", "2026-11-19T12:00:00Z");
    let entries = [first, second, yesterday, open, alone].map(entry);
    let inbox = Inbox::at("@bob", &entries, now(), &zone);
    let episodes: Vec<(String, usize)> = inbox
        .ongoing
        .listings
        .iter()
        .map(|listing| (listing.entry().exchange.id.clone(), listing.episodes))
        .collect();
    assert_eq!(episodes, [("d".to_owned(), 3), ("e".to_owned(), 1)]);
    assert_eq!(inbox.earlier[0].ids(), ["b", "a", "c"]);
    assert_eq!(inbox.earlier[0].episodes, 2);
}

#[test]
fn caught_up_says_how_many_things_still_go_on() {
    let read = |mut exchange: Exchange| {
        exchange.read = Some(true);
        entry(exchange)
    };
    let one = [read(situation("a", "disk", "2026-11-19T12:00:00Z"))];
    let two = [
        read(situation("a", "disk", "2026-11-19T12:00:00Z")),
        read(situation("b", "fan", "2026-11-19T12:00:00Z")),
    ];
    let said = |entries: &[Entry]| Inbox::of("@bob", entries, now()).caught_up();
    assert_eq!(
        said(&one).unwrap(),
        "You're all caught up. 1 thing is still going on."
    );
    assert_eq!(
        said(&two).unwrap(),
        "You're all caught up. 2 things are still going on."
    );
    assert_eq!(
        said(&[read(exchange("c"))]).unwrap(),
        "You're all caught up."
    );
    assert_eq!(said(&[entry(exchange("c"))]), None);
    let unread = [entry(situation("a", "disk", "2026-11-19T12:00:00Z"))];
    assert_eq!(said(&unread), None);
    assert_eq!(said(&[]), None);
    assert!(!Inbox::of("@bob", &one, now()).is_empty());
}

#[test]
fn its_sender_and_its_recipients_may_end_a_situation_while_it_goes_on_once() {
    let hot = entry(situation("a", "disk", "2026-11-19T12:00:00Z"));
    assert!(hot.can_end("@bob") && hot.can_end("@alice"));
    let mut watched = hot.clone();
    watched.read = None;
    assert!(!watched.can_end("@carol"));
    let mut ending = hot.clone();
    ending.ending = true;
    assert!(!ending.can_end("@bob"));
    let ended = end(hot.exchange, "2026-11-19T12:30:00Z", "sender");
    assert!(!entry(ended).can_end("@bob"));
    assert!(!entry(exchange("b")).can_end("@bob"));
}

/// What `@alice` asked `@bob`, answered by him at 12:05 and not read by
/// her.
fn answered(id: &str) -> Entry {
    let mut exchange = question(id, &[]);
    exchange.reply = Some(reply("@bob", None, Some("Two releases")));
    exchange.state = State::Replied;
    entry(exchange)
}

#[test]
fn an_answer_is_unread_for_whoever_asked_and_no_one_else() {
    let news = answered("a");
    assert_eq!(news.unread_answer("@alice"), news.exchange.reply.as_ref());
    assert_eq!(news.unread_answer("@bob"), None);
    let mut read = answered("a");
    read.read = Some(true);
    let mut own = answered("a");
    own.exchange.reply = Some(reply("@alice", None, Some("Never mind")));
    let waiting = entry(question("a", &[]));
    for entry in [read, own, waiting] {
        assert_eq!(entry.unread_answer("@alice"), None);
    }
}

#[test]
fn an_unread_answer_moves_its_row_up_and_keeps_a_row_of_its_own() {
    let keyed = |mut entry: Entry| {
        entry.exchange.message.key = Some("disk".to_owned());
        entry
    };
    let mut later = exchange("c");
    later.from = "@carol".to_owned();
    later.created = "2026-11-19T12:03:00Z".parse().unwrap();
    let entries = [entry(later), keyed(answered("a")), keyed(answered("b"))];
    let inbox = Inbox::of("@alice", &entries, now());
    let rows: Vec<Vec<String>> = inbox.unread.iter().map(Listing::ids).collect();
    assert_eq!(rows, [["a"], ["b"], ["c"]]);
}

#[test]
fn an_answered_situation_keeps_its_own_row() {
    let mut hot = answered("a");
    hot.exchange.ongoing = true;
    hot.exchange.state = State::Open;
    assert!(hot.unread_answer("@alice").is_some());
    assert_eq!(hot.news("@alice"), None);
    assert_eq!(hot.changed("@alice"), hot.exchange.updated());
}
