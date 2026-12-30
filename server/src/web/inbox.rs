//! The inbox page's model: which exchanges it lists, under which section,
//! and what each row says. It works on the same JSON view of an exchange
//! that the API returns, and the Android and desktop apps follow the same
//! rules, which plan 18 records, with the badge of plan 19 and the
//! ongoing exchanges of plan 29.

use std::collections::{HashMap, HashSet};

use jiff::{Timestamp, ToSpan, tz::TimeZone};
use serde_json::Value;

use super::answers::{self, answered, clip};
use super::markdown;
use super::ongoing::{self, Situation};
use super::ongoing_section;
use super::pages::{Badge, Party, text, title};

/// How many rows Earlier shows before "Show older", and how far back.
const EARLIER_ROWS: usize = 50;
const EARLIER_HOURS: i64 = 7 * 24;

/// The longest excerpt a row shows, in characters.
const EXCERPT: usize = 120;

/// One row of the inbox.
pub(crate) struct Row {
    pub(crate) id: String,
    /// Every exchange the row stands for: itself, and the older ones with
    /// the same key that it collapses.
    pub(crate) ids: Vec<String>,
    pub(crate) title: String,
    pub(crate) excerpt: String,
    pub(crate) pictured: Party,
    pub(crate) meta: String,
    pub(crate) when: When,
    pub(crate) unread: bool,
    /// Whether the row is drawn at full size: unread, or waiting on the
    /// viewer however it was read.
    pub(crate) full: bool,
    /// The badge of the message's disposition, on the picture.
    pub(crate) badge: Option<Badge>,
    /// The choices the row answers with, each its key and label.
    pub(crate) choices: Vec<(String, String)>,
    /// The revision the choices answer, for an ongoing exchange, whose
    /// choices can change while the row shows.
    pub(crate) revision: Option<u64>,
    /// Whether the row is one line: a read row in a long Ongoing section.
    pub(crate) compact: bool,
    /// The rows a merged row stands for, which share its title; none for
    /// a row of its own.
    pub(crate) members: Vec<Row>,
    /// What the row says of an ongoing exchange.
    pub(crate) situation: Option<Situation>,
}

/// When an exchange last changed: the RFC 3339 time, and how long ago, which
/// the page's script says again in the browser's own time zone.
#[derive(Clone)]
pub(crate) struct When {
    pub(crate) iso: String,
    pub(crate) relative: String,
}

/// The inbox's sections, newest first in each but Ongoing, which puts
/// what is urgent first, then what is unread.
pub(crate) struct Inbox {
    pub(crate) waiting: Vec<Row>,
    /// The first rows of Ongoing, and the rest behind "Show N more
    /// ongoing".
    pub(crate) ongoing: Vec<Row>,
    pub(crate) more_ongoing: Vec<Row>,
    /// How many exchanges are going on, which merged rows stand for more
    /// than one of.
    pub(crate) going_on: usize,
    pub(crate) unread: Vec<Row>,
    pub(crate) earlier: Vec<Row>,
    /// Earlier rows past the last week or the first 50, behind "Show older".
    pub(crate) older: Vec<Row>,
}

impl Inbox {
    /// Every exchange the unread section stands for, which Mark all read
    /// marks.
    pub(crate) fn unread_ids(&self) -> Vec<&str> {
        self.unread
            .iter()
            .flat_map(|row| row.ids.iter().map(String::as_str))
            .collect()
    }

    /// Every unread exchange in Ongoing, which its own Mark all read marks.
    pub(crate) fn unread_ongoing_ids(&self) -> Vec<&str> {
        self.ongoing
            .iter()
            .chain(&self.more_ongoing)
            .flat_map(|row| {
                let members = if row.members.is_empty() {
                    std::slice::from_ref(row)
                } else {
                    &row.members
                };
                members.iter().filter(|row| row.unread)
            })
            .map(|row| row.id.as_str())
            .collect()
    }

    /// Whether nothing waits on the viewer and nothing is unread, in which
    /// case the inbox says the viewer is caught up.
    pub(crate) fn caught_up(&self) -> bool {
        self.waiting.is_empty() && self.unread.is_empty() && self.unread_ongoing_ids().is_empty()
    }

    /// Whether the inbox has nothing to show at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
            && self.ongoing.is_empty()
            && self.unread.is_empty()
            && self.earlier.is_empty()
    }
}

/// Whether `exchange` waits on the viewer, as the view says.
fn waits(exchange: &Value) -> bool {
    exchange["waiting"] == true
}

/// Whether the inbox leaves `exchange` out: one that a later message with
/// the same key replaced, and a request from transom that was answered,
/// such as a sender's consent request, since its outcome is the sender's
/// own message in the list.
fn hidden(exchange: &Value, replaced: &HashSet<&str>) -> bool {
    exchange["state"] == "replaced"
        || replaced.contains(exchange["id"].as_str().unwrap_or_default())
        || (exchange["from"] == "@transom" && exchange["state"] != "open")
}

/// `exchanges` sorted into the sections `me` sees `now`. An ongoing
/// exchange that has not ended is in Ongoing, unless it waits on `me`,
/// and one that has ended is in Earlier, read or not.
pub(crate) fn inbox(exchanges: &[Value], me: &str, now: Timestamp) -> Inbox {
    let replaced: HashSet<&str> = exchanges
        .iter()
        .filter_map(|exchange| exchange["replaces"].as_str())
        .collect();
    let mut listed: Vec<&Value> = exchanges
        .iter()
        .filter(|exchange| !hidden(exchange, &replaced))
        .collect();
    // An update, an end, or an unread answer moves an exchange up, as a
    // new message would.
    listed.sort_by_cached_key(|exchange| {
        std::cmp::Reverse(changed(exchange, me).parse::<Timestamp>().ok())
    });
    let starts = ongoing::starts(&listed);
    let (waiting, rest): (Vec<&Value>, Vec<&Value>) =
        listed.into_iter().partition(|exchange| waits(exchange));
    let (mut going, rest): (Vec<&Value>, Vec<&Value>) = rest
        .into_iter()
        .partition(|exchange| ongoing::going_on(exchange));
    let (unread, read): (Vec<&Value>, Vec<&Value>) = rest
        .into_iter()
        .partition(|exchange| exchange["read"] == false && !ongoing::ended(exchange));
    let week_ago = now - EARLIER_HOURS.hours();
    let mut earlier = collapse(&read, me, now);
    let shown = earlier
        .iter()
        .take(EARLIER_ROWS)
        .take_while(|row| {
            row.when
                .iso
                .parse::<Timestamp>()
                .is_ok_and(|at| at >= week_ago)
        })
        .count();
    let older = earlier.split_off(shown);
    ongoing_section::sort(&mut going);
    let going_on = going.len();
    let going: Vec<Row> = going
        .into_iter()
        .map(|exchange| {
            let episodes = ongoing::key_of(exchange).and_then(|key| starts.get(&key));
            row(&[exchange], me, now, episodes.map(Vec::as_slice))
        })
        .collect();
    let (ongoing, more_ongoing) = ongoing_section::cap(going);
    Inbox {
        waiting: waiting
            .into_iter()
            .map(|exchange| row(&[exchange], me, now, None))
            .collect(),
        ongoing,
        more_ongoing,
        going_on,
        unread: collapse(&unread, me, now),
        earlier,
        older,
    }
}

/// Whether `exchange`'s row is of its answer, which `me` asked for and has
/// not read, rather than of its message. An ongoing exchange's row stays
/// the situation's, and its meta says who answered.
fn of_answer(exchange: &Value, me: &str) -> bool {
    exchange["ongoing"] != true && answers::unread(exchange, me)
}

/// The time `exchange`'s row says, and the inbox sorts by.
fn changed(exchange: &Value, me: &str) -> String {
    if of_answer(exchange, me) {
        answers::at(exchange)
    } else {
        ongoing::updated(exchange)
    }
}

/// One row for each exchange, except that the exchanges one sender sent
/// one recipient with the same key, which repeat one alert or are the
/// episodes of one situation, are one row: the newest, saying how many
/// times it came. An unread answer has a row of its own, since each says
/// something else.
fn collapse(exchanges: &[&Value], me: &str, now: Timestamp) -> Vec<Row> {
    let mut groups: Vec<Vec<&Value>> = Vec::new();
    let mut keyed: HashMap<(String, String, String), usize> = HashMap::new();
    for &exchange in exchanges {
        let key = ongoing::key_of(exchange).filter(|_| !of_answer(exchange, me));
        let Some(key) = key else {
            groups.push(vec![exchange]);
            continue;
        };
        if let Some(&group) = keyed.get(&key) {
            groups[group].push(exchange);
        } else {
            keyed.insert(key, groups.len());
            groups.push(vec![exchange]);
        }
    }
    groups
        .iter()
        .map(|group| {
            let starts: Vec<String> = group
                .iter()
                .filter(|exchange| exchange["ongoing"] == true)
                .map(|exchange| text(&exchange["started"]))
                .collect();
            row(group, me, now, Some(&starts))
        })
        .collect()
}

/// The row of `group`, the newest exchange first and the older ones with
/// its key after it. `starts` are the starts of its key's episodes, which
/// an ongoing row counts.
fn row(group: &[&Value], me: &str, now: Timestamp, starts: Option<&[String]>) -> Row {
    let exchange = group[0];
    let message = &exchange["message"];
    let unread = exchange["read"] == false;
    let waiting = waits(exchange);
    let going_on = ongoing::going_on(exchange);
    let other = if exchange["from"] == me { "to" } else { "from" };
    let situation = ongoing::situation(exchange, starts, now);
    let news = of_answer(exchange, me);
    let mut meta = if news {
        format!("To {}", name(exchange, "to"))
    } else {
        meta(exchange, me)
    };
    if group.len() > 1 && situation.is_none() {
        meta = format!("{meta} · {} times", group.len());
    }
    let updated = changed(exchange, me);
    let relative = updated
        .parse::<Timestamp>()
        .map_or_else(|_| updated.clone(), |at| super::inbox::relative(at, now));
    Row {
        id: text(&exchange["id"]),
        ids: group.iter().map(|exchange| text(&exchange["id"])).collect(),
        title: if news {
            answered(exchange, me)
        } else {
            title(message)
        },
        excerpt: if news {
            title(message)
        } else {
            excerpt(message)
        },
        pictured: if news {
            answers::by(exchange)
        } else {
            Party::of(exchange, other)
        },
        meta,
        when: When {
            iso: updated,
            relative,
        },
        unread,
        full: unread || waiting,
        badge: Badge::of(message).filter(|_| !news),
        choices: if unread || waiting || going_on {
            choices(exchange, me)
        } else {
            Vec::new()
        },
        revision: (exchange["ongoing"] == true)
            .then(|| exchange["revision"].as_u64())
            .flatten(),
        compact: false,
        members: Vec::new(),
        situation,
    }
}

/// The choices a row offers as buttons: those of a question `me` may
/// answer and did not send, when there are three at most and no prompt
/// asks for text. Anything else is answered on the exchange's page.
fn choices(exchange: &Value, me: &str) -> Vec<(String, String)> {
    let message = &exchange["message"];
    let choices = message["choices"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let answerable = exchange["replyable"] == true
        && exchange["from"] != me
        && !message["prompt"].is_string()
        && choices.len() <= 3;
    if !answerable {
        return Vec::new();
    }
    choices
        .iter()
        .map(|choice| {
            let label = text(&choice["label"]);
            let key = choice["id"]
                .as_str()
                .map_or_else(|| label.clone(), str::to_owned);
            (key, label)
        })
        .collect()
}

/// The first line of a message's body, without its Markdown, under its
/// summary, or nothing when the body's first line is already its title.
fn excerpt(message: &Value) -> String {
    if text(&message["summary"]).is_empty() {
        return String::new();
    }
    let line = markdown::first_line(message["body"].as_str().unwrap_or_default());
    clip(line.trim(), EXCERPT)
}

/// A party's name as a row says it: its display name, or its handle.
fn name(exchange: &Value, field: &str) -> String {
    exchange[format!("{field}_name")]
        .as_str()
        .map_or_else(|| text(&exchange[field]), str::to_owned)
}

/// Who an exchange is from and where it stands, in words, as `me` reads
/// it: `Alertmanager`, `Claude · You answered: Restart`, or `To Claude ·
/// Waiting for an answer`. An open exchange says nothing of its state,
/// since its section already does.
pub(crate) fn meta(exchange: &Value, me: &str) -> String {
    let sent = exchange["from"] == me;
    let mut parts = Vec::new();
    if sent {
        parts.push(format!("To {}", name(exchange, "to")));
    } else {
        parts.push(name(exchange, "from"));
        if exchange["to"] != me {
            parts.push(format!("to {}", name(exchange, "to")));
        }
    }
    let question = exchange["question"] == true;
    let ongoing = exchange["ongoing"] == true;
    let state = match exchange["state"].as_str().unwrap_or_default() {
        // An ongoing question stays open once answered, until an update
        // asks it again.
        "open" if ongoing && exchange["reply"].is_object() => Some(answered(exchange, me)),
        "open" if sent && question => Some("Waiting for an answer".to_owned()),
        "pending" => Some("Waiting to be accepted".to_owned()),
        "replied" => Some(answered(exchange, me)),
        "expired" if question => Some("Expired unanswered".to_owned()),
        "expired" => Some("Expired".to_owned()),
        "withdrawn" => Some("Withdrawn".to_owned()),
        "declined" => Some("Declined".to_owned()),
        // The row says how an ongoing exchange ended, beside its meta.
        "ended" if ongoing => None,
        "ended" => Some("Ended".to_owned()),
        _ => None,
    };
    parts.extend(state);
    parts.join(" · ")
}

/// How long ago `at` was, as a row says it: `now`, `4m`, `3h`, `Yesterday`,
/// a weekday within the week, then the date, with the year once it is not
/// this one. The days are UTC's here; the page's script says them again
/// in the browser's own time zone.
pub(crate) fn relative(at: Timestamp, now: Timestamp) -> String {
    let seconds = (now - at).as_secs();
    if seconds < 60 {
        return "now".to_owned();
    }
    if seconds < 60 * 60 {
        return format!("{}m", seconds / 60);
    }
    let then = at.to_zoned_datetime(TimeZone::UTC);
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    let days = then.date().until(today).map_or(0, |span| span.get_days());
    if days == 0 {
        format!("{}h", seconds / 3600)
    } else if days == 1 {
        "Yesterday".to_owned()
    } else if days < 7 {
        then.strftime("%a").to_string()
    } else if then.year() == today.year() {
        then.strftime("%b %-d").to_string()
    } else {
        then.strftime("%b %-d, %Y").to_string()
    }
}
