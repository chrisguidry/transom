//! Exchanges for tests to change.
use super::*;

/// An open notification from `@alice` to `@bob`, for tests to change.
pub(crate) fn exchange(id: &str) -> Exchange {
    Exchange {
        id: id.to_owned(),
        url: format!("/exchanges/{id}"),
        state: State::Open,
        question: false,
        from: "@alice".to_owned(),
        to: "@bob".to_owned(),
        created: "2026-11-19T12:00:00Z".parse().unwrap(),
        message: Message {
            summary: Some(format!("Summary of {id}")),
            ..Message::default()
        },
        reply: None,
        expires: None,
        read: Some(false),
        from_name: None,
        from_picture: None,
        to_name: None,
        to_picture: None,
        to_group: false,
        replaces: None,
        repeats: 0,
        waiting: None,
        replyable: None,
        ongoing: false,
        started: None,
        updated: None,
        revision: 1,
        until: None,
        ended: None,
        ended_by: None,
        alerted: 1,
        alerted_at: None,
    }
}

/// `exchange` as an open ongoing situation that started at `started`
/// and was last updated at `updated`.
pub(crate) fn ongoing(id: &str, started: &str, updated: &str) -> Exchange {
    let mut exchange = exchange(id);
    exchange.ongoing = true;
    exchange.created = started.parse().unwrap();
    exchange.started = Some(exchange.created);
    exchange.updated = Some(updated.parse().unwrap());
    exchange
}

/// `exchange`, ended at `at` by `by`.
pub(crate) fn end(mut exchange: Exchange, at: &str, by: &str) -> Exchange {
    exchange.state = State::Ended;
    exchange.ended = Some(at.parse().unwrap());
    exchange.updated = exchange.ended;
    exchange.ended_by = Some(by.to_owned());
    exchange.revision += 1;
    exchange
}

/// `exchange` as a question with `labels` as its choices.
pub(crate) fn question(id: &str, labels: &[&str]) -> Exchange {
    let mut exchange = exchange(id);
    exchange.question = true;
    exchange.message.choices = labels
        .iter()
        .map(|label| Choice {
            label: (*label).to_owned(),
            description: None,
            id: None,
        })
        .collect();
    exchange
}

pub(crate) fn reply(by: &str, choice: Option<&str>, text: Option<&str>) -> Reply {
    Reply {
        choice: choice.map(str::to_owned),
        text: text.map(str::to_owned),
        by: by.to_owned(),
        at: "2026-11-19T12:05:00Z".parse().unwrap(),
        by_name: None,
        by_picture: None,
    }
}
