//! The Ongoing section: what it holds, its order, its cap, and its merged
//! rows.

use serde_json::{Value, json};

use super::{ago_minutes, ended, going, ids, sorted};
use crate::web::inbox::Inbox;

#[test]
fn ongoing_is_its_own_section_between_waiting_and_unread() {
    let listed = [
        going("asks", 1, &json!({"waiting": true, "question": true})),
        going("fires", 2, &json!({"read": true})),
        ended(going("over", 3, &json!({})), 1, "sender"),
        going("held", 4, &json!({"state": "pending", "read": null})),
    ];
    let inbox = sorted(&listed);
    assert_eq!(
        (
            ids(&inbox.waiting),
            ids(&inbox.ongoing),
            ids(&inbox.unread),
            ids(&inbox.earlier),
            inbox.going_on,
        ),
        (vec!["asks"], vec!["fires"], vec![], vec!["over", "held"], 1)
    );
}

#[test]
fn ongoing_puts_what_is_urgent_first_then_what_is_unread() {
    let urgent = json!({"read": true, "message": {"urgency": "urgent"}});
    let listed = [
        going("read", 1, &json!({"read": true})),
        going("unread", 2, &json!({})),
        going("urgent", 3, &urgent),
    ];
    assert_eq!(ids(&sorted(&listed).ongoing), ["urgent", "unread", "read"]);
}

#[test]
fn every_section_sorts_by_the_latest_revision() {
    let listed = [
        going(
            "new",
            1,
            &json!({"read": true, "ongoing": false, "state": "replied"}),
        ),
        ended(going("long", 600, &json!({"read": true})), 0, "sender"),
    ];
    assert_eq!(ids(&sorted(&listed).earlier), ["long", "new"]);
}

#[test]
fn the_latest_revision_is_compared_as_a_time_not_as_text() {
    // As text, ".5Z" sorts before "Z", though it is half a second later.
    let listed = [
        going(
            "whole",
            0,
            &json!({"read": true, "updated": "2026-11-05T11:00:00Z"}),
        ),
        going(
            "later",
            0,
            &json!({"read": true, "updated": "2026-11-05T11:00:00.5Z"}),
        ),
    ];
    assert_eq!(ids(&sorted(&listed).ongoing), ["later", "whole"]);
}

#[test]
fn a_row_says_when_it_last_changed() {
    let listed = [going("disk", 600, &json!({"updated": ago_minutes(4)}))];
    let row = &sorted(&listed).ongoing[0];
    assert_eq!(
        (row.when.iso.as_str(), row.when.relative.as_str()),
        ("2026-11-05T11:56:00Z", "4m")
    );
}

#[test]
fn past_three_rows_a_read_row_is_one_line() {
    let read =
        json!({"read": true, "message": {"choices": [{"label": "Silence 1h"}]}, "replyable": true});
    let three = [
        going("a", 1, &read),
        going("b", 2, &json!({})),
        going("c", 3, &read),
    ];
    let four = [three.clone().to_vec(), vec![going("d", 4, &read)]].concat();
    let compact = |listed: &[Value]| -> Vec<(bool, usize)> {
        sorted(listed)
            .ongoing
            .iter()
            .map(|row| (row.compact, row.choices.len()))
            .collect()
    };
    assert_eq!(compact(&three), [(false, 0), (false, 1), (false, 1)]);
    assert_eq!(
        compact(&four),
        [(false, 0), (true, 0), (true, 0), (true, 0)]
    );
}

/// An inbox of the ongoing exchanges with `titles`, one minute apart.
fn titled(titles: &[&str]) -> Inbox {
    let listed: Vec<Value> = titles
        .iter()
        .enumerate()
        .map(|(n, title)| {
            let id = format!("{title}-{n}");
            going(
                &id,
                i64::try_from(n).unwrap(),
                &json!({"message": {"summary": title}}),
            )
        })
        .collect();
    sorted(&listed)
}

#[test]
fn past_five_rows_rows_that_share_a_title_merge_where_the_first_sorts() {
    let inbox = titled(&["Disk", "Crash", "Fan", "Crash", "Crash", "Power"]);
    let titles: Vec<&str> = inbox.ongoing.iter().map(|row| row.title.as_str()).collect();
    let merged = &inbox.ongoing[1];
    assert_eq!(
        (
            titles,
            ids(&merged.members),
            merged.ids.len(),
            merged.choices.len()
        ),
        (
            vec!["Disk", "Crash × 3", "Fan", "Power"],
            vec!["Crash-1", "Crash-3", "Crash-4"],
            3,
            0
        )
    );
}

#[test]
fn five_rows_or_fewer_never_merge() {
    let inbox = titled(&["Crash", "Crash", "Fan"]);
    assert_eq!(ids(&inbox.ongoing), ["Crash-0", "Crash-1", "Fan-2"]);
}

#[test]
fn past_five_rows_the_rest_wait_behind_show_more() {
    let inbox = titled(&["A", "B", "C", "D", "E", "F", "G", "A"]);
    assert_eq!(
        (
            ids(&inbox.ongoing).len(),
            ids(&inbox.more_ongoing),
            inbox.going_on
        ),
        (5, vec!["F-5", "G-6"], 8)
    );
}

#[test]
fn ongoings_mark_all_read_marks_every_unread_exchange_in_it() {
    let mut listed: Vec<Value> = ["A", "B", "C", "D", "E", "F", "A"]
        .iter()
        .enumerate()
        .map(|(n, title)| {
            let read = n == 2;
            going(
                &format!("{title}-{n}"),
                i64::try_from(n).unwrap(),
                &json!({"read": read, "message": {"summary": title}}),
            )
        })
        .collect();
    listed.push(going("waits", 9, &json!({"waiting": true})));
    let inbox = sorted(&listed);
    assert_eq!(
        inbox.unread_ongoing_ids(),
        ["A-0", "A-6", "B-1", "D-3", "E-4", "F-5"]
    );
}

#[test]
fn the_inbox_is_caught_up_once_nothing_waits_and_nothing_is_unread() {
    let cases = [
        (vec![going("fires", 1, &json!({"read": true}))], true),
        (vec![going("fires", 1, &json!({}))], false),
        (vec![going("asks", 1, &json!({"waiting": true}))], false),
    ];
    for (listed, caught_up) in cases {
        let inbox = sorted(&listed);
        assert_eq!((inbox.caught_up(), inbox.is_empty()), (caught_up, false));
    }
}
