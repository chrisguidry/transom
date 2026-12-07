//! An ongoing exchange in words: how long it has gone on or when it
//! ends, how it ended, and how many times today its key has started.

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use crate::exchange::{DEADLINE, Disposition, Exchange, State};

/// A length of time as a row says it, in its largest whole unit: `40m`,
/// `3h`, or `7d`, and never less than `1m`.
pub fn span(length: SignedDuration) -> String {
    let minutes = (length.as_secs() / 60).max(1);
    match (minutes / 1440, minutes / 60) {
        (0, 0) => format!("{minutes}m"),
        (0, hours) => format!("{hours}h"),
        (days, _) => format!("{days}d"),
    }
}

/// When `until` is, as `until 15:00` says it: the time alone on the day
/// of `now`, with the weekday within the next 6 days, and with the date
/// past that, by the days of `zone`, on a 24-hour clock.
fn when(until: Timestamp, now: Timestamp, zone: &TimeZone) -> String {
    let at = until.to_zoned_datetime(zone.clone());
    let today = now.to_zoned_datetime(zone.clone());
    let pattern = match (at.date() - today.date()).get_days() {
        0 => "%H:%M",
        1..7 => "%a %H:%M",
        _ => "%b %-d %H:%M",
    };
    at.strftime(pattern).to_string()
}

/// How long an open ongoing exchange has gone on, `for 40m`, or when it
/// ends, `until 15:00`, at `now`. Anything else says nothing.
pub fn lasting(exchange: &Exchange, now: Timestamp, zone: &TimeZone) -> Option<String> {
    if !exchange.going_on() {
        return None;
    }
    Some(match exchange.until {
        Some(until) => format!("until {}", when(until, now, zone)),
        None => format!("for {}", span(now.duration_since(exchange.started()))),
    })
}

/// How an ongoing exchange ended: `Resolved after 22m` for a problem a
/// person ended, `No end reported in 7d` for one whose lease ran out,
/// `Ended 18m early` for one that ended a minute or more before its known
/// end, and `Ended after 47m` for the rest.
pub fn ending(exchange: &Exchange) -> Option<String> {
    let ended = exchange.ended.filter(|_| exchange.state == State::Ended)?;
    let lasted = span(ended.duration_since(exchange.started()));
    let lapsed = exchange.ended_by.as_deref() == Some(DEADLINE);
    if let Some(until) = exchange.until {
        let early = until.duration_since(ended);
        return Some(if early >= SignedDuration::from_mins(1) {
            format!("Ended {} early", span(early))
        } else {
            format!("Ended after {lasted}")
        });
    }
    Some(match exchange.disposition() {
        Disposition::Problem if lapsed => format!("No end reported in {lasted}"),
        Disposition::Resolved => format!("Resolved after {lasted}"),
        _ => format!("Ended after {lasted}"),
    })
}

/// Whether the words of `ending` tell of a problem nothing reported the
/// end of, which a row draws in the fire color.
pub fn unreported(exchange: &Exchange) -> bool {
    exchange.state == State::Ended
        && exchange.until.is_none()
        && exchange.ended_by.as_deref() == Some(DEADLINE)
        && exchange.disposition() == Disposition::Problem
}

/// When an update raised it to urgent, `rose to urgent 2m ago`, at `now`.
pub fn rose(exchange: &Exchange, now: Timestamp) -> Option<String> {
    let at = exchange.rose_to_urgent()?;
    Some(format!(
        "rose to urgent {} ago",
        span(now.duration_since(at))
    ))
}

/// `number` as an ordinal: `2nd`, `3rd`, `11th`, `21st`.
fn ordinal(number: usize) -> String {
    let suffix = match (number % 10, number % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

/// How many times today a key's situation started, once there is more
/// than one: `3rd time today` on the open episode, which is the latest,
/// and `2 times today` on a row of ended ones.
pub fn today(episodes: usize, open: bool) -> Option<String> {
    (episodes > 1).then(|| {
        if open {
            format!("{} time today", ordinal(episodes))
        } else {
            format!("{episodes} times today")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange::testing::{end, ongoing};

    fn now() -> Timestamp {
        "2026-11-19T13:00:00Z".parse().unwrap()
    }

    #[test]
    fn a_length_reads_in_its_largest_whole_unit() {
        let cases = [
            (20, "1m"),
            (40 * 60, "40m"),
            (3 * 3600, "3h"),
            (3 * 3600 + 59 * 60, "3h"),
            (7 * 86400 + 59, "7d"),
            (2 * 86400 + 23 * 3600, "2d"),
        ];
        for (seconds, said) in cases {
            assert_eq!(span(SignedDuration::from_secs(seconds)), said);
        }
    }

    #[test]
    fn an_open_situation_says_how_long_or_until_when() {
        let zone = TimeZone::UTC;
        let mut hot = ongoing("a", "2026-11-19T12:20:00Z", "2026-11-19T12:50:00Z");
        assert_eq!(lasting(&hot, now(), &zone).unwrap(), "for 40m");
        let cases = [
            ("2026-11-19T15:00:00Z", "until 15:00"),
            ("2026-11-21T09:30:00Z", "until Sat 09:30"),
            ("2026-11-25T23:00:00Z", "until Wed 23:00"),
            ("2026-11-26T09:30:00Z", "until Nov 26 09:30"),
            ("2026-12-02T09:30:00Z", "until Dec 2 09:30"),
        ];
        for (until, said) in cases {
            hot.until = Some(until.parse().unwrap());
            assert_eq!(lasting(&hot, now(), &zone).unwrap(), said);
        }
        assert_eq!(
            lasting(&end(hot, "2026-11-19T12:55:00Z", "sender"), now(), &zone),
            None
        );
    }

    #[test]
    fn an_ended_situation_says_how_it_ended() {
        let mut hot = ongoing("a", "2026-11-19T12:00:00Z", "2026-11-19T12:00:00Z");
        hot.message.disposition = Some(Disposition::Problem);
        let at = "2026-11-19T12:22:00Z";
        assert_eq!(ending(&hot), None);
        let mut resolved = end(hot.clone(), at, "sender");
        assert_eq!(ending(&resolved).unwrap(), "Ended after 22m");
        resolved.message.disposition = Some(Disposition::Resolved);
        assert_eq!(ending(&resolved).unwrap(), "Resolved after 22m");
        let lapsed = end(hot.clone(), "2026-11-26T12:00:00Z", DEADLINE);
        assert_eq!(ending(&lapsed).unwrap(), "No end reported in 7d");
        assert!(unreported(&lapsed));
        let mut told = hot.clone();
        told.message.disposition = None;
        assert_eq!(ending(&end(told, at, "@bob")).unwrap(), "Ended after 22m");
        hot.until = Some("2026-11-19T12:40:00Z".parse().unwrap());
        assert_eq!(
            ending(&end(hot.clone(), at, "sender")).unwrap(),
            "Ended 18m early"
        );
        let planned = end(hot, "2026-11-19T12:40:00Z", DEADLINE);
        assert_eq!(ending(&planned).unwrap(), "Ended after 40m");
        assert!(!unreported(&planned));
    }

    #[test]
    fn an_update_that_rose_to_urgent_says_when() {
        let mut hot = ongoing("a", "2026-11-19T12:00:00Z", "2026-11-19T12:58:00Z");
        hot.message.urgency = crate::exchange::Urgency::Urgent;
        assert_eq!(rose(&hot, now()), None);
        hot.alerted = 2;
        hot.alerted_at = Some("2026-11-19T12:58:00Z".parse().unwrap());
        assert_eq!(rose(&hot, now()).unwrap(), "rose to urgent 2m ago");
    }

    #[test]
    fn episodes_today_are_counted_from_the_second() {
        let cases = [
            (1, true, None),
            (2, true, Some("2nd time today")),
            (3, true, Some("3rd time today")),
            (4, true, Some("4th time today")),
            (11, true, Some("11th time today")),
            (21, true, Some("21st time today")),
            (2, false, Some("2 times today")),
        ];
        for (episodes, open, said) in cases {
            assert_eq!(today(episodes, open).as_deref(), said);
        }
    }
}
