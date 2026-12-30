//! Replies that lapse: a reply with a choice that lasts `for` a while,
//! such as Silence 1h, holds for that long, and then transom clears it as
//! a quiet revision, so the question waits again. Alertmanager sends
//! nothing when a silence runs out until its next daily resend, so without
//! this a Silence button would stay gone for up to a day while the alert
//! still fires.
//!
//! `lapses` is a queue (`queue.rs`) of `{id}:{revision}`, the reply to
//! exchange `id`'s revision `revision`, by when it lapses, with no fields.
//! The reply's script adds it.

use std::sync::LazyLock;
use std::time::Duration;

use redis::Script;

use super::outbox;
use crate::app::{App, Failure};
use crate::queue::Queue;

/// The replies waiting to lapse. Clearing one is a single script.
pub(crate) const LAPSES: Queue = Queue::new("lapses", "lapse", Duration::from_secs(60));

/// Clears the reply to one revision, if it is still the exchange's reply
/// and the exchange is open, as a new revision, and queues its
/// announcement, and one more when the sender had not read the reply; and takes the lapse off the queue either way.
static LAPSE: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r"
        local prefix, id, revision, now, item = ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5]
        local exchange = prefix .. 'exchange:' .. id
        redis.call('ZREM', prefix .. 'lapses', item)
        if redis.call('HGET', exchange, 'state') ~= 'open'
            or redis.call('HGET', exchange, 'reply_revision') ~= revision then
            return {}
        end
        local sender = redis.call('HGET', exchange, 'sender')
        local kinds = {'quiet'}
        if redis.call('HGET', exchange, 'news')
            and redis.call('SISMEMBER', prefix .. 'read:' .. sender, id) == 0 then
            kinds[2] = 'unanswered'
        end
        redis.call('HDEL', exchange, 'reply', 'reply_revision', 'news')
        local current = redis.call('HINCRBY', exchange, 'revision', 1)
        redis.call('HSET', exchange, 'updated', now)
        local announcements = {}
        for i, kind in ipairs(kinds) do
            local announcement = id .. ':' .. current .. ':' .. kind
            redis.call('HSET', prefix .. 'announcement:' .. announcement, 'actor', '')
            redis.call('ZADD', prefix .. 'announcements', 'NX', now, announcement)
            announcements[i] = announcement
        end
        redis.call('PUBLISH', prefix .. 'events:exchange:' .. id, 'open')
        redis.call('PUBLISH', prefix .. 'events:identity:' .. sender, id)
        redis.call('PUBLISH', prefix .. 'events:identity:' .. redis.call('HGET', exchange, 'recipient'), id)
        return announcements
        ",
    )
});

/// Clears every reply whose time is up by `now`, and returns how many it
/// cleared. Servers sharing a Redis can all run this: each claims a lapse
/// before it clears it.
pub(crate) async fn lapse_due(app: &App, now: i64) -> Result<usize, Failure> {
    let store = &app.store;
    let mut lapsed = 0;
    for item in LAPSES.due(store, now).await? {
        if !LAPSES.claim(app, &item, now).await? {
            continue;
        }
        let (id, revision) = item.rsplit_once(':').unwrap_or_default();
        let mut connection = store.connection().await?;
        let announcements: Vec<String> = LAPSE
            .arg(store.key(""))
            .arg(id)
            .arg(revision)
            .arg(now)
            .arg(&item)
            .invoke_async(&mut connection)
            .await?;
        if !announcements.is_empty() {
            outbox::send(app, &announcements).await?;
            lapsed += 1;
        }
    }
    Ok(lapsed)
}
