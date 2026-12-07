//! What a row and a page say of an ongoing exchange: how long it has gone
//! on or when it ends, whether it rose to urgent, how it ended, and how
//! many times its key has started today. Plan 29's "The clients" records
//! the words, and the Android and desktop apps say the same. The page's
//! script says each time again in the browser's own time zone and clock,
//! by the same rules.

use std::collections::HashMap;

use jiff::{Timestamp, tz::TimeZone};
use serde_json::Value;

use super::inbox::When;
use super::pages::text;

/// How long an open situation has gone on, or when it ends: the class
/// the page's script knows it by, the time it counts from, and its words.
pub(crate) struct Span {
    pub(crate) class: &'static str,
    pub(crate) iso: String,
    pub(crate) text: String,
}

/// How an ended situation ended, in words, and whether the words are in
/// the fire color, as "No end reported" is.
pub(crate) struct Ending {
    pub(crate) text: String,
    pub(crate) fire: bool,
}

/// How many times a key's situation started today: each episode's start,
/// which the page's script counts again in the browser's own day, whether
/// the count is said as the open episode's place ("3rd time today") or as
/// a total ("2 times today"), and the words, if any.
pub(crate) struct Episodes {
    pub(crate) starts: String,
    pub(crate) open: bool,
    pub(crate) text: String,
}

/// What a row or a page says of an ongoing exchange.
pub(crate) struct Situation {
    /// While it is open: `for 40m` or `until 15:00`.
    pub(crate) span: Option<Span>,
    /// Once it has ended: `Resolved after 22m`, and the like.
    pub(crate) ending: Option<Ending>,
    /// When it rose to urgent, if an update raised it there.
    pub(crate) rose: Option<When>,
    pub(crate) episodes: Option<Episodes>,
}

fn time(value: &Value) -> Option<Timestamp> {
    value.as_str()?.parse().ok()
}

/// The time an exchange's row says, and the inbox sorts by: its latest
/// revision, which its end sets to when it ended. An exchange from a
/// server that does not say has only when it was sent.
pub(crate) fn updated(exchange: &Value) -> String {
    exchange["updated"]
        .as_str()
        .map_or_else(|| text(&exchange["created"]), str::to_owned)
}

/// Whether `exchange` is an ongoing exchange that has not ended.
pub(crate) fn going_on(exchange: &Value) -> bool {
    exchange["ongoing"] == true && exchange["state"] == "open"
}

/// Whether `exchange` is an ongoing exchange that has ended.
pub(crate) fn ended(exchange: &Value) -> bool {
    exchange["ongoing"] == true && exchange["state"] == "ended"
}

/// How long `seconds` is, in the one unit that says it best: `40m`,
/// `3h`, or `7d`, and never less than a minute.
pub(crate) fn duration(seconds: i64) -> String {
    if seconds < 60 * 60 {
        format!("{}m", (seconds / 60).max(1))
    } else if seconds < 24 * 60 * 60 {
        format!("{}h", seconds / 3600)
    } else {
        format!("{}d", seconds / 86400)
    }
}

/// A time on the clock, with as much of its day as it needs: `15:00`
/// today, `Fri 15:00` within the next 6 days, and `Dec 19 15:00` after
/// that. In UTC here; the page's script says it again in the browser's
/// own time zone and clock.
pub(crate) fn clock(at: Timestamp, now: Timestamp) -> String {
    let then = at.to_zoned_datetime(TimeZone::UTC);
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    let days = today.until(then.date()).map_or(0, |span| span.get_days());
    let format = match days {
        0 => "%H:%M",
        1..=6 => "%a %H:%M",
        _ => "%b %-d %H:%M",
    };
    then.strftime(format).to_string()
}

/// The words for an `n`th time: `1st`, `2nd`, `3rd`, `11th`, `22nd`.
pub(crate) fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// The sender, the recipient, and the key that the episodes of one
/// situation share.
type Key = (String, String, String);

pub(crate) fn key_of(exchange: &Value) -> Option<Key> {
    let key = exchange["message"]["key"].as_str()?;
    Some((
        text(&exchange["from"]),
        text(&exchange["to"]),
        key.to_owned(),
    ))
}

/// When each ongoing exchange in `listed` with a key started, by its key.
pub(crate) fn starts(listed: &[&Value]) -> HashMap<Key, Vec<String>> {
    let mut starts: HashMap<Key, Vec<String>> = HashMap::new();
    for exchange in listed.iter().filter(|exchange| exchange["ongoing"] == true) {
        if let Some(key) = key_of(exchange) {
            starts
                .entry(key)
                .or_default()
                .push(text(&exchange["started"]));
        }
    }
    starts
}

/// How many of `starts` fall on `now`'s day, in UTC.
fn today(starts: &[String], now: Timestamp) -> usize {
    let day = now.to_zoned_datetime(TimeZone::UTC).date();
    starts
        .iter()
        .filter_map(|start| start.parse::<Timestamp>().ok())
        .filter(|start| start.to_zoned_datetime(TimeZone::UTC).date() == day)
        .count()
}

/// What a row says of how often its key's situation started, once at
/// least 2 of its episodes started today: the open episode says its place
/// among today's, `3rd time today`, and the row of ended episodes says
/// how many there were, `2 times today`. Fewer say nothing. A key with
/// more than one episode draws its starts in any case, since the
/// browser's day may hold two that UTC's does not.
pub(crate) fn episodes(starts: &[String], open: bool, now: Timestamp) -> Option<Episodes> {
    if starts.len() < 2 {
        return None;
    }
    let count = today(starts, now);
    let text = if count < 2 {
        String::new()
    } else if open {
        format!("{} time today", ordinal(count))
    } else {
        format!("{count} times today")
    };
    Some(Episodes {
        starts: starts.join(" "),
        open,
        text,
    })
}

/// What a row or a page says of `exchange` at `now`, if it is ongoing.
/// `starts` are its key's episodes, for a row that counts them.
pub(crate) fn situation(
    exchange: &Value,
    starts: Option<&[String]>,
    now: Timestamp,
) -> Option<Situation> {
    if exchange["ongoing"] != true {
        return None;
    }
    let open = going_on(exchange);
    Some(Situation {
        span: open.then(|| span(exchange, now)).flatten(),
        ending: ending(exchange),
        rose: open.then(|| rose(exchange, now)).flatten(),
        episodes: starts.and_then(|starts| episodes(starts, open, now)),
    })
}

/// `until 15:00` for a situation with a known end, or `for 40m` for one
/// without.
fn span(exchange: &Value, now: Timestamp) -> Option<Span> {
    if let Some(until) = time(&exchange["until"]) {
        return Some(Span {
            class: "until",
            iso: text(&exchange["until"]),
            text: format!("until {}", clock(until, now)),
        });
    }
    let started = time(&exchange["started"])?;
    Some(Span {
        class: "for",
        iso: text(&exchange["started"]),
        text: format!("for {}", duration((now - started).as_secs())),
    })
}

/// When an urgent exchange rose to urgent: the time of the latest revision
/// that sounded, when that was an update rather than the start, since only
/// an update that raises the urgency sounds.
fn rose(exchange: &Value, now: Timestamp) -> Option<When> {
    let raised = exchange["message"]["urgency"] == "urgent"
        && exchange["alerted"]
            .as_u64()
            .is_some_and(|alerted| alerted > 1);
    if !raised {
        return None;
    }
    let at = time(&exchange["alerted_at"])?;
    Some(When {
        iso: text(&exchange["alerted_at"]),
        relative: ago(&super::inbox::relative(at, now)),
    })
}

/// How long ago something happened, after a verb, from how a row says a
/// time: `just now`, `2m ago`, `3h ago`, or the day, `yesterday` or `Tue`.
pub(crate) fn ago(relative: &str) -> String {
    match relative {
        "now" => "just now".to_owned(),
        "Yesterday" => "yesterday".to_owned(),
        _ if relative.ends_with(['m', 'h'])
            && relative.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            format!("{relative} ago")
        }
        _ => relative.to_owned(),
    }
}

/// How an ended `exchange` ended: `Resolved after 22m` for one the server
/// marked resolved, which it does to a problem at every end but its
/// lease's, `No end reported in 7d` for a problem whose lease ran out with
/// no known end, `Ended 18m early` before its known end, and `Ended after
/// 47m` otherwise.
pub(crate) fn ending(exchange: &Value) -> Option<Ending> {
    if !ended(exchange) {
        return None;
    }
    let ended = time(&exchange["ended"])?;
    let lasted = duration((ended - time(&exchange["started"])?).as_secs());
    let disposition = &exchange["message"]["disposition"];
    let lapsed = disposition == "problem" && exchange["ended_by"] == "deadline";
    let until = time(&exchange["until"]);
    let early = until.map_or(0, |until| (until - ended).as_secs());
    let (text, fire) = if disposition == "resolved" {
        (format!("Resolved after {lasted}"), false)
    } else if lapsed && until.is_none() {
        (format!("No end reported in {lasted}"), true)
    } else if early >= 60 {
        (format!("Ended {} early", duration(early)), false)
    } else {
        (format!("Ended after {lasted}"), false)
    };
    Some(Ending { text, fire })
}
