use super::*;

#[test]
fn an_exchange_reads_what_the_server_writes() {
    let exchange: Exchange = serde_json::from_str(
        r#"{"id": "01JB", "url": "/exchanges/01JB", "state": "open", "question": true,
            "from": "@alice", "to": "@bob", "created": "2026-11-04T09:30:00.123Z",
            "message": {"summary": "Restart?", "body": null, "attachments": null,
                        "choices": [{"label": "Restart", "id": "restart"}, {"label": "Leave it"}],
                        "urgency": "louder-than-anything", "link": null, "new_field": 1},
            "reply": null, "read": false}"#,
    )
    .unwrap();
    assert_eq!(exchange.state, State::Open);
    assert_eq!(exchange.message.urgency, Urgency::Normal);
    assert_eq!(exchange.message.choices[0].key(), "restart");
    assert_eq!(exchange.message.choices[1].key(), "Leave it");
    assert_eq!(exchange.disposition(), Disposition::Question);
    assert_eq!(exchange.message.attachments, Vec::<Attachment>::new());
}

#[test]
fn an_exchange_reads_the_states_of_a_later_server() {
    let read = |state: &str| {
        let json = format!(
            r#"{{"id": "01JB", "url": "/exchanges/01JB", "state": "{state}", "question": false,
                "from": "@alice", "to": "@bob", "created": "2026-11-04T09:30:00Z",
                "message": {{"summary": "Disk hot"}}, "waiting": false, "replyable": false}}"#
        );
        let exchange: Exchange = serde_json::from_str(&json).unwrap();
        (exchange.state, exchange.waiting, exchange.replyable)
    };
    assert_eq!(read("ended"), (State::Ended, Some(false), Some(false)));
    assert_eq!(read("snoozed"), (State::Unknown, Some(false), Some(false)));
}

#[test]
fn an_ongoing_exchange_reads_what_the_server_writes() {
    let exchange: Exchange = serde_json::from_str(
        r#"{"alerted": 2, "alerted_at": "2026-12-07T19:43:21.06Z", "created": "2026-12-07T19:43:21.053Z",
            "ended": null, "ended_by": null, "expires": "2026-12-08T20:43:21.06Z",
            "from": "@review-bot", "id": "01M990", "message": {"attachments": [], "body": "Namespaces: storage",
            "choices": [{"for": 3600, "id": "silence", "label": "Silence 1h"}], "disposition": "problem",
            "key": "disk", "summary": "Disk hot on node-3", "ttl": 90000, "urgency": "urgent"},
            "ongoing": true, "question": true, "reply": null, "replyable": true, "revision": 2,
            "started": "2026-12-07T19:33:21.052Z", "state": "open", "to": "@chris", "until": null,
            "updated": "2026-12-07T19:43:21.06Z", "url": "/exchanges/01M990", "waiting": false}"#,
    )
    .unwrap();
    assert!(exchange.going_on());
    assert_eq!((exchange.revision, exchange.alerted), (2, 2));
    assert_eq!(exchange.started().to_string(), "2026-12-07T19:33:21.052Z");
    assert_eq!(exchange.updated().to_string(), "2026-12-07T19:43:21.06Z");
    assert_eq!(
        exchange.rose_to_urgent(),
        Some("2026-12-07T19:43:21.06Z".parse().unwrap())
    );
}

#[test]
fn an_exchange_from_an_earlier_server_has_one_revision() {
    let told = testing::exchange("a");
    let read: Exchange = serde_json::from_str(&serde_json::to_string(&told).unwrap()).unwrap();
    assert_eq!((read.revision, read.alerted, read.ongoing), (1, 1, false));
    assert_eq!(
        (told.started(), told.updated()),
        (told.created, told.created)
    );
    assert_eq!(told.rose_to_urgent(), None);
}

#[test]
fn the_badge_follows_the_disposition_the_server_gives() {
    let mut hot = testing::ongoing("a", "2026-11-19T12:00:00Z", "2026-11-19T12:00:00Z");
    hot.message.disposition = Some(Disposition::Problem);
    let mut ended = testing::end(hot, "2026-11-19T12:30:00Z", "sender");
    assert_eq!(ended.disposition(), Disposition::Problem);
    ended.message.disposition = Some(Disposition::Resolved);
    assert_eq!(ended.disposition(), Disposition::Resolved);
}

#[test]
fn an_earlier_revision_never_replaces_a_later_one() {
    let hot = testing::ongoing("a", "2026-11-19T12:00:00Z", "2026-11-19T12:00:00Z");
    let ended = testing::end(hot.clone(), "2026-11-19T12:30:00Z", "sender");
    assert!(!hot.supersedes(&ended));
    assert!(ended.supersedes(&hot));
    assert!(hot.supersedes(&hot));
}

#[test]
fn a_message_that_names_no_disposition_is_a_question_or_informational() {
    let mut told = testing::exchange("a");
    assert_eq!(told.disposition(), Disposition::Informational);
    assert_eq!(
        testing::question("b", &["Yes"]).disposition(),
        Disposition::Question
    );
    told.message.disposition = Some(Disposition::Problem);
    assert_eq!(told.disposition(), Disposition::Problem);
}

#[test]
fn a_title_falls_back_to_the_body() {
    let mut exchange = testing::exchange("a");
    exchange.message.summary = None;
    exchange.message.body = Some("# Backup finished\n\nIn 4 minutes.".to_owned());
    assert_eq!(describe::title(&exchange), "Backup finished");
}

#[test]
fn the_other_party_is_whoever_i_am_not() {
    let sent = testing::exchange("a");
    assert_eq!(sent.other("@alice"), "@bob");
    assert_eq!(sent.other("@bob"), "@alice");
}
