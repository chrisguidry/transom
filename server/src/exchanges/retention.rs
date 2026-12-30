//! Retention: transom deletes an exchange once the `retention` setting has
//! passed since it ended, or for a notification, since it arrived. An open
//! question is never deleted for its age; its own time to live bounds it.
//! Nor is an open ongoing exchange, whatever it asks: its lease bounds it,
//! and its end schedules its deletion from when it ended.
//! A notification still open when its deletion comes due expires first, so
//! its sender hears that it ended, the live feeds say it expired, and
//! browsers close its notification. It is deleted a minute later.
//!
//! Each exchange to delete waits in `deletions`, a sorted set of ids by
//! when each is due. The maintenance pass deletes what is due, and the
//! live feeds say each one is gone.

use std::sync::LazyLock;
use std::time::Duration;

use futures_util::TryStreamExt;
use redis::{AsyncCommands, Script};
use tokio::sync::OnceCell;

use super::changes;
use super::records::{self, Exchange, Found, State};
use crate::app::{App, Failure};

const DELETIONS: &str = "deletions";

/// How many exchanges one pass deletes at most, so a pass after a long
/// time without one, or the first over data from before retention, stays
/// short and the passes after it delete the rest.
const PER_PASS: isize = 500;

/// The longest an open notification that retention expired is kept before
/// it is deleted. A live feed that hears it expired reads it back to send
/// it, and finds it gone if it was deleted first. A retention shorter than
/// this keeps it for the retention instead.
const EXPIRED_KEPT: i64 = 60_000;

/// How long exchanges are kept, and whether this server has scheduled the
/// exchanges that ended before retention existed.
pub(crate) struct Retention {
    kept: Duration,
    backfilled: OnceCell<()>,
}

impl Retention {
    pub(crate) fn new(kept: Duration) -> Self {
        Self {
            kept,
            backfilled: OnceCell::new(),
        }
    }

    pub(crate) fn milliseconds(&self) -> i64 {
        i64::try_from(self.kept.as_millis()).unwrap_or(i64::MAX)
    }

    /// How long an open notification that retention expired is kept, in
    /// milliseconds: [`EXPIRED_KEPT`], or the retention if it is shorter.
    pub(crate) fn expired_kept(&self) -> i64 {
        self.milliseconds().min(EXPIRED_KEPT)
    }
}

/// Whether `exchange` is aging now: a question once it ends, and a
/// notification once it arrives, which for one held for consent is when it
/// is let through.
fn aging(exchange: &Exchange) -> bool {
    exchange.state.is_final()
        || (exchange.state == State::Open
            && !exchange.message.is_question()
            && exchange.lasting.is_none())
}

/// Schedules `exchange`'s deletion when it starts to age, at `now`. A
/// notification is scheduled when it arrives, and its later end leaves
/// that time alone. The deletion is scheduled in `pipe`.
pub(super) fn schedule(pipe: &mut redis::Pipeline, app: &App, exchange: &Exchange, now: i64) {
    if !aging(exchange) {
        return;
    }
    let due = now.saturating_add(app.retention.milliseconds());
    pipe.cmd("ZADD")
        .arg(app.store.key(DELETIONS))
        .arg("NX")
        .arg(due)
        .arg(&exchange.id);
}

/// When an exchange from before retention existed started to age, from
/// what it records: a notification's creation, a reply's time, or an
/// expiry. A withdrawal, a decline, or a replacement records no time, so
/// one of those ages from `now`, and is kept a whole retention from the
/// backfill rather than less.
fn aged_from(exchange: &Exchange, now: i64) -> Option<i64> {
    if exchange.state == State::Pending {
        return None;
    }
    if let Some(lasting) = &exchange.lasting {
        return match exchange.state {
            State::Open | State::Pending => None,
            _ => Some(lasting.ended.unwrap_or(now)),
        };
    }
    if !exchange.message.is_question() && exchange.state != State::Declined {
        return Some(exchange.created);
    }
    match exchange.state {
        State::Replied => Some(exchange.reply.as_ref().map_or(now, |reply| reply.at)),
        State::Expired => Some(exchange.expires.unwrap_or(now)),
        State::Withdrawn | State::Declined | State::Replaced | State::Ended => Some(now),
        State::Open | State::Pending => None,
    }
}

/// Schedules every exchange that ended, or notification that arrived,
/// without a deletion scheduled, by when it ended or arrived, and returns
/// how many it looked at. Scheduling leaves a scheduled exchange alone, so
/// this can run again at any time and change nothing.
pub(crate) async fn backfill(app: &App, now: i64) -> Result<usize, Failure> {
    let mut connection = app.store.connection().await?;
    let prefix = app.store.key(&records::key(""));
    let keys: Vec<String> = connection
        .scan_match(format!("{prefix}*"))
        .await?
        .try_collect()
        .await?;
    let mut scheduling = redis::cmd("ZADD");
    scheduling.arg(app.store.key(DELETIONS)).arg("NX");
    let mut any = false;
    for key in &keys {
        let id = key.strip_prefix(&prefix).unwrap_or(key);
        let Found::Exchange(exchange) = records::load(&app.store, id).await? else {
            continue;
        };
        if let Some(from) = aged_from(&exchange, now) {
            scheduling
                .arg(from.saturating_add(app.retention.milliseconds()))
                .arg(id);
            any = true;
        }
    }
    if any {
        let _: i64 = scheduling.query_async(&mut connection).await?;
    }
    Ok(keys.len())
}

/// Runs the backfill once in this server's life, at its first pass that
/// reaches Redis.
pub(crate) async fn backfill_once(app: &App) -> Result<(), Failure> {
    app.retention
        .backfilled
        .get_or_try_init(|| async {
            let looked = backfill(app, records::now()).await?;
            tracing::info!(exchanges = looked, "scheduled what retention deletes");
            Ok::<(), Failure>(())
        })
        .await?;
    Ok(())
}

/// Deletes one exchange whose time has come by `now`, if this server is
/// the first to take it from `deletions` and no server has moved its
/// deletion later, and says on its channels that it is gone.
/// It takes the exchange out of its sender's and recipient's lists, the
/// expiry index, its key's index while that still names it, a hold for
/// consent, and the read state of its recipient, the recipient's members,
/// and every reader the exchange records, which includes members who have
/// since left. A key whose exchange has no
/// sender, such as a deleted group's tombstone, is deleted alone. An
/// ongoing exchange that has not ended keeps its data and loses only the
/// deletion, which a server that predates ongoing exchanges may have
/// scheduled for it: its end schedules the one that counts.
static DELETE: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r"
        local id, prefix, now = ARGV[1], ARGV[2], tonumber(ARGV[3])
        local due = redis.call('ZSCORE', KEYS[1], id)
        if not due or tonumber(due) > now then
            return 0
        end
        if redis.call('ZREM', KEYS[1], id) == 0 then
            return 0
        end
        local lasting = redis.call('HMGET', KEYS[2], 'ongoing', 'state')
        if lasting[1] == '1' and (lasting[2] == 'open' or lasting[2] == 'pending') then
            return 0
        end
        local fields = redis.call('HGETALL', KEYS[2])
        redis.call('DEL', KEYS[2], KEYS[3])
        local exchange, readers = {}, {}
        for i = 1, #fields, 2 do
            local reader = string.match(fields[i], '^reader:(.*)$')
            if reader then
                readers[#readers + 1] = reader
            else
                exchange[fields[i]] = fields[i + 1]
            end
        end
        local sender, recipient = exchange['sender'], exchange['recipient']
        if not sender or not recipient then
            return 0
        end
        redis.call('ZREM', prefix .. 'sent:' .. sender, id)
        redis.call('ZREM', prefix .. 'received:' .. recipient, id)
        redis.call('ZREM', prefix .. 'expiries', id)
        local keyed = exchange['keyed']
        if keyed and redis.call('GET', prefix .. keyed) == id then
            redis.call('DEL', prefix .. keyed)
        end
        -- An ongoing key's index goes once it names no open episode and
        -- its last ended one is this exchange's.
        local index = exchange['ongoing_index']
        if index then
            index = prefix .. index
            local current = redis.call('HGET', index, 'id')
            if current == id then
                redis.call('HDEL', index, 'id')
                current = false
            end
            if not current
                and redis.call('HGET', index, 'last_ended_started') == exchange['started'] then
                redis.call('DEL', index)
            end
        end
        redis.call('LREM', prefix .. 'held:' .. recipient .. ':' .. sender, 0, id)
        readers[#readers + 1] = recipient
        for _, member in ipairs(redis.call('SMEMBERS', prefix .. 'members:' .. recipient)) do
            readers[#readers + 1] = member
        end
        for _, reader in ipairs(readers) do
            redis.call('SREM', prefix .. 'read:' .. reader, id)
        end
        redis.call('PUBLISH', prefix .. 'events:exchange:' .. id, 'gone')
        redis.call('PUBLISH', prefix .. 'events:identity:' .. sender, id)
        redis.call('PUBLISH', prefix .. 'events:identity:' .. recipient, id)
        return 1
        ",
    )
});

/// Expires `exchange`, an open notification whose deletion is due at
/// `now`, unless it ended some other way first. It tells its sender's
/// webhook and anything waiting on it that it ended, and closes its
/// browser notifications without waking a phone, as [`crate::push::gone`]
/// says. First its deletion is set to [`Retention::expired_kept`] after
/// `now`, and
/// never earlier than it was, so no server deletes it before the live
/// feeds that heard it expired have read it back.
async fn expire(app: &App, exchange: &mut Exchange, now: i64) -> Result<(), Failure> {
    let showing = crate::push::showing(app, exchange).await?;
    let mut connection = app.store.connection().await?;
    redis::cmd("ZADD")
        .arg(app.store.key(DELETIONS))
        .arg("XX")
        .arg("GT")
        .arg(now + app.retention.expired_kept())
        .arg(&exchange.id)
        .query_async::<()>(&mut connection)
        .await?;
    let (moved, _) =
        changes::transition(&app.store, &exchange.id, &[State::Open], State::Expired).await?;
    if moved {
        exchange.state = State::Expired;
        app.metrics
            .ended(exchange.message.is_question(), State::Expired);
        let mut pipe = redis::pipe();
        pipe.atomic();
        changes::publish(&mut pipe, &app.store, exchange);
        let sender = std::slice::from_ref(&exchange.sender);
        super::hook(app, exchange, "ended", sender, records::now(), &mut pipe).await?;
        pipe.query_async::<()>(&mut connection).await?;
        crate::push::gone(app, exchange, &showing).await?;
    }
    Ok(())
}

/// Deletes the exchanges due by `now`, at most [`PER_PASS`], and returns
/// how many it deleted. An open notification that is due expires instead,
/// and is deleted [`Retention::expired_kept`] later. Two servers sharing a Redis can
/// both run this: only one of them moves a notification from open to
/// expired, and announces that, and each exchange is taken from
/// `deletions` and deleted in one script, so only one of them deletes it
/// and announces that.
pub(crate) async fn delete_due(app: &App, now: i64) -> Result<usize, Failure> {
    let mut connection = app.store.connection().await?;
    let due: Vec<String> = connection
        .zrangebyscore_limit(app.store.key(DELETIONS), "-inf", now, 0, PER_PASS)
        .await?;
    let mut deleted = 0;
    for id in due {
        let mut answered = None;
        if let Found::Exchange(mut exchange) = records::load(&app.store, &id).await? {
            if exchange.state == State::Open && exchange.lasting.is_none() {
                expire(app, &mut exchange, now).await?;
                continue;
            }
            // Its sender may not have read the answer, whose notification
            // would then open an exchange that is gone.
            let showing = crate::push::showing(app, &exchange).await?;
            answered = Some((exchange, showing));
        }
        let done: i64 = DELETE
            .key(app.store.key(DELETIONS))
            .key(app.store.key(&records::key(&id)))
            .key(app.store.key(&super::attachments::key(&id)))
            .arg(&id)
            .arg(app.store.key(""))
            .arg(now)
            .invoke_async(&mut connection)
            .await?;
        if let (1, Some((exchange, showing))) = (done, answered) {
            crate::push::gone(app, &exchange, &showing).await?;
        }
        deleted += usize::try_from(done).unwrap_or_default();
    }
    Ok(deleted)
}
