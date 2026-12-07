//! The words of a situation that goes on and of one that ended, and how
//! many times its key's situation started today.

use serde_json::{Value, json};

use super::{ME, ago_minutes, ended, going, now, sorted, with};
use crate::web::ongoing::{ago, clock, duration, ending, ordinal, situation};
use crate::web::pages::Badge;

/// What a row of the open `exchange` says of it, in the inbox of
/// `listed` and it.
fn said(exchange: &Value) -> (Option<String>, Option<String>) {
    let situation = situation(exchange, None, now()).unwrap();
    (
        situation
            .span
            .map(|span| format!("{} {}", span.class, span.text)),
        situation.rose.map(|rose| rose.relative),
    )
}

#[test]
fn an_open_situation_says_how_long_it_has_gone_on_or_when_it_ends() {
    let cases = [
        (json!({}), "for for 40m"),
        (
            json!({"until": "2026-11-05T15:00:00Z"}),
            "until until 15:00",
        ),
        (
            json!({"until": "2026-11-06T09:30:00Z"}),
            "until until Fri 09:30",
        ),
        (
            json!({"until": "2026-11-11T09:30:00Z"}),
            "until until Wed 09:30",
        ),
        (
            json!({"until": "2026-11-12T09:30:00Z"}),
            "until until Nov 12 09:30",
        ),
        (json!({"started": "soon"}), ""),
    ];
    for (changes, words) in cases {
        let (span, _) = said(&going("disk", 40, &changes));
        assert_eq!(span.unwrap_or_default(), words, "{changes}");
    }
}

#[test]
fn an_update_that_raised_it_to_urgent_says_when() {
    let urgent = json!({"urgency": "urgent"});
    let cases = [
        (
            json!({"message": urgent, "alerted": 3, "alerted_at": ago_minutes(2)}),
            Some("2m ago"),
        ),
        (json!({"message": urgent}), None),
        (json!({"alerted": 2, "alerted_at": ago_minutes(2)}), None),
        (
            json!({"message": urgent, "alerted": 2, "alerted_at": null}),
            None,
        ),
    ];
    for (changes, words) in cases {
        let (_, rose) = said(&going("disk", 40, &changes));
        assert_eq!(rose.as_deref(), words, "{changes}");
    }
}

#[test]
fn an_urgent_row_carries_its_tag_and_its_words() {
    let changes =
        json!({"message": {"urgency": "urgent"}, "alerted": 2, "alerted_at": ago_minutes(2)});
    let rose = &sorted(&[going("disk", 40, &changes)]).ongoing[0];
    let rose = rose.situation.as_ref().unwrap().rose.as_ref().unwrap();
    assert_eq!(rose.iso, "2026-11-05T11:58:00Z");
}

#[test]
fn an_ended_situation_says_how_it_ended() {
    let problem = json!({"message": {"disposition": "problem"}});
    let resolved = json!({"message": {"disposition": "resolved"}});
    let planned = json!({"until": ago_minutes(-18)});
    let cases = [
        (
            ended(going("a", 22, &resolved), 0, "sender"),
            "Resolved after 22m",
            false,
            "resolved",
        ),
        // The server marks an end resolved; a client does not guess it.
        (
            ended(going("a", 22, &problem), 0, "sender"),
            "Ended after 22m",
            false,
            "problem",
        ),
        (
            ended(going("a", 22, &resolved), 0, "@chris"),
            "Resolved after 22m",
            false,
            "resolved",
        ),
        (
            ended(going("a", 7 * 24 * 60, &problem), 0, "deadline"),
            "No end reported in 7d",
            true,
            "problem",
        ),
        (
            ended(going("a", 47, &json!({})), 0, "sender"),
            "Ended after 47m",
            false,
            "",
        ),
        (
            ended(going("a", 47, &planned), 0, "sender"),
            "Ended 18m early",
            false,
            "",
        ),
        (
            ended(
                going("a", 47, &json!({"until": ago_minutes(0)})),
                0,
                "deadline",
            ),
            "Ended after 47m",
            false,
            "",
        ),
        (
            with(
                ended(going("a", 150, &problem), 0, "deadline"),
                "until",
                &json!(ago_minutes(0)),
            ),
            "Ended after 2h",
            false,
            "problem",
        ),
    ];
    for (exchange, words, fire, badge) in cases {
        let ending = ending(&exchange).unwrap();
        let class = Badge::of(&exchange["message"]).map_or("", |badge| badge.class);
        assert_eq!(
            (ending.text.as_str(), ending.fire, class),
            (words, fire, badge),
            "{exchange}"
        );
    }
}

#[test]
fn an_exchange_that_did_not_end_says_no_end() {
    for exchange in [
        going("open", 1, &json!({})),
        with(
            ended(going("x", 1, &json!({})), 0, "sender"),
            "ended",
            &Value::Null,
        ),
    ] {
        assert!(ending(&exchange).is_none(), "{exchange}");
    }
}

/// The words a row of `listed`'s first exchange says of its key's
/// episodes, in whichever section it is in, and how many starts the
/// page's script counts again, when the row draws them at all.
fn episodes(listed: &[Value]) -> Option<(String, usize)> {
    let inbox = sorted(listed);
    let row = inbox.ongoing.first().or(inbox.earlier.first()).unwrap();
    row.situation
        .as_ref()?
        .episodes
        .as_ref()
        .map(|episodes| (episodes.text.clone(), episodes.starts.split(' ').count()))
}

#[test]
fn a_row_counts_the_episodes_of_its_key() {
    let keyed = json!({"read": true, "message": {"key": "disk"}});
    let yesterday = 24 * 60;
    let open = going("third", 5, &keyed);
    let earlier = |id, minutes| ended(going(id, minutes, &keyed), minutes - 1, "sender");
    let cases = [
        (
            vec![open.clone(), earlier("second", 60), earlier("first", 120)],
            Some(("3rd time today", 3)),
        ),
        // The browser's day may hold both, so the row draws the starts
        // for the script to count again, with no words of its own.
        (
            vec![open.clone(), earlier("before", yesterday)],
            Some(("", 2)),
        ),
        (
            vec![earlier("second", 60), earlier("first", 120)],
            Some(("2 times today", 2)),
        ),
        (
            vec![
                earlier("second", yesterday),
                earlier("first", yesterday + 60),
            ],
            Some(("", 2)),
        ),
        (vec![earlier("only", 60)], None),
        (vec![going("alone", 5, &json!({"read": true}))], None),
    ];
    for (listed, words) in cases {
        let said = episodes(&listed);
        let said = said.as_ref().map(|(text, starts)| (text.as_str(), *starts));
        assert_eq!(said, words, "{listed:?}");
    }
}

#[test]
fn an_ended_row_says_how_it_ended_in_place_of_its_state() {
    let listed = [ended(
        going("over", 22, &json!({"read": true})),
        0,
        "sender",
    )];
    assert_eq!(sorted(&listed).earlier[0].meta, "Alertmanager");
}

#[test]
fn an_answered_ongoing_question_says_who_answered() {
    let choices = json!([{"label": "Silence 1h", "id": "silence"}]);
    let changes = json!({"question": true, "read": true, "message": {"choices": choices}, "reply": {"by": ME, "choice": "silence"}});
    let row = &sorted(&[going("disk", 5, &changes)]).ongoing[0];
    assert_eq!(row.meta, "Alertmanager · You answered: Silence 1h");
}

#[test]
fn an_ongoing_rows_choices_answer_its_revision() {
    let choices = json!([{"label": "Silence 1h", "id": "silence"}]);
    let changes = json!({"question": true, "replyable": true, "read": true, "revision": 4, "message": {"choices": choices}});
    let row = &sorted(&[going("disk", 5, &changes)]).ongoing[0];
    assert_eq!(
        (row.revision, row.choices.clone()),
        (
            Some(4),
            vec![("silence".to_owned(), "Silence 1h".to_owned())]
        )
    );
}

#[test]
fn a_row_from_a_server_that_does_not_say_when_it_changed_uses_when_it_was_sent() {
    let mut exchange = going("old", 4, &json!({"ongoing": false}));
    exchange.as_object_mut().unwrap().remove("updated");
    assert_eq!(sorted(&[exchange]).unread[0].when.relative, "4m");
}

#[test]
fn words_for_how_long_and_when() {
    let durations: Vec<String> = [0, 59, 61, 3599, 3600, 86399, 86400 * 7]
        .into_iter()
        .map(duration)
        .collect();
    assert_eq!(durations, ["1m", "1m", "1m", "59m", "1h", "23h", "7d"]);
    let ordinals: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 101, 111]
        .into_iter()
        .map(ordinal)
        .collect();
    assert_eq!(
        ordinals,
        [
            "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "101st",
            "111th"
        ]
    );
    let agos: Vec<String> = ["now", "2m", "3h", "Yesterday", "Tue", "Oct 2"]
        .into_iter()
        .map(ago)
        .collect();
    assert_eq!(
        agos,
        ["just now", "2m ago", "3h ago", "yesterday", "Tue", "Oct 2"]
    );
    assert_eq!(
        clock("2026-11-05T15:00:00Z".parse().unwrap(), now()),
        "15:00"
    );
}
