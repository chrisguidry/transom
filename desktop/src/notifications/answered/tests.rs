use super::*;
use crate::exchange::testing::{question, reply};
use crate::notifications::Posted;

/// A question of `@bob`'s to `@alice`, which she answered with `text`
/// and he has not read.
fn answered(text: &str) -> Entry {
    let mut exchange = question("a", &[]);
    exchange.from = "@bob".to_owned();
    exchange.to = "@alice".to_owned();
    exchange.reply = Some(Reply {
        by_name: Some("Alice".to_owned()),
        by_picture: Some("/@alice/picture".to_owned()),
        ..reply("@alice", None, Some(text))
    });
    Entry::of(exchange)
}

fn plan(posted: &mut Posted, entries: &[Entry], since: &str, first: bool) -> Vec<Step> {
    let now = "2026-11-19T12:10:00Z".parse().unwrap();
    posted.plan(entries, "@bob", now, since.parse().unwrap(), first)
}

const BEFORE: &str = "2026-11-19T12:00:00Z";

fn shown(steps: &[Step]) -> &Notification {
    let [Step::Show(shown)] = steps else {
        panic!("expected one notification, got {steps:?}");
    };
    shown
}

#[test]
fn an_answer_is_posted_once_with_who_answered_and_what() {
    let mut posted = Posted::default();
    let entries = [answered("**Two** releases\n\n- 2.4")];
    let steps = plan(&mut posted, &entries, BEFORE, false);
    let expected = Notification {
        tag: "a".to_owned(),
        title: "Alice replied".to_owned(),
        summary: "Two releases".to_owned(),
        body: "Summary of a".to_owned(),
        urgency: Urgency::Normal,
        alert: true,
        redraw: false,
        buttons: Vec::new(),
        picture: Some("/@alice/picture".to_owned()),
        icon: None,
        replaces: None,
    };
    assert_eq!(shown(&steps), &expected);
    assert_eq!(plan(&mut posted, &entries, BEFORE, false), []);
}

#[test]
fn a_read_answer_is_withdrawn_unless_it_was_handled_here() {
    let mut read = answered("Two");
    read.read = Some(true);
    let mut posted = Posted::default();
    plan(&mut posted, &[answered("Two")], BEFORE, false);
    let withdrawn = [Step::Withdraw("a".to_owned())];
    assert_eq!(plan(&mut posted, &[read.clone()], BEFORE, false), withdrawn);
    plan(&mut posted, &[answered("Two")], BEFORE, false);
    posted.handled("a");
    assert_eq!(plan(&mut posted, &[answered("Two")], BEFORE, false), []);
    assert_eq!(plan(&mut posted, &[read], BEFORE, false), []);
}

#[test]
fn the_next_answer_to_a_situation_takes_the_place_of_the_last() {
    let mut posted = Posted::default();
    plan(&mut posted, &[answered("Two")], BEFORE, false);
    let mut next = answered("Three");
    next.exchange.reply.as_mut().unwrap().at = "2026-11-19T12:08:00Z".parse().unwrap();
    let steps = plan(&mut posted, &[next], BEFORE, false);
    assert_eq!(shown(&steps).summary, "Three");
}

#[test]
fn the_first_list_posts_an_answer_without_a_sound() {
    let steps = plan(&mut Posted::default(), &[answered("Two")], BEFORE, true);
    assert!(!shown(&steps).alert);
}

#[test]
fn an_answer_from_before_notifying_began_or_to_a_silent_message_is_not_posted() {
    let after = "2026-11-19T12:06:00Z";
    let mut posted = Posted::default();
    assert_eq!(plan(&mut posted, &[answered("Two")], after, false), []);
    assert_eq!(posted.clear(), Vec::<String>::new());
    let mut silent = answered("Two");
    silent.exchange.message.urgency = Urgency::VeryLow;
    assert_eq!(plan(&mut posted, &[silent], BEFORE, false), []);
}

#[test]
fn clearing_names_each_answer_still_showing() {
    let mut posted = Posted::default();
    plan(&mut posted, &[answered("Two")], BEFORE, false);
    assert_eq!(posted.clear(), ["a"]);
}
