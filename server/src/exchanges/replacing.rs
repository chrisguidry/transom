//! Replacing: a message with a `key` replaces the exchange with the same
//! key that its sender last sent the same recipient, while that one is
//! open. The earlier exchange ends as `replaced`, and the new one names it
//! in `replaces`, so a client shows one notification per key.
//!
//! A message held for consent can be let through after its sender sent a
//! later one with the same key, which reached the recipient some other
//! way. The later one says more than the held one, so it stays, and the
//! held one ends as `replaced` without having been shown.
//!
//! `keyed:{sender}:{recipient}:{key}` holds the id of the latest exchange
//! with that key to open. A replaced exchange is kept until retention
//! deletes it, as any other that ended.

use std::sync::LazyLock;

use redis::{AsyncCommands, Script};

use super::ongoing::script;
use super::records::{self, Exchange, Found, State};
use crate::app::{App, Failure};

/// Points the key's index at the new exchange and replaces the one it
/// pointed at, if that one is still open, in one step, so two messages
/// with the same key that open at once leave exactly one of them open. One
/// let through after a later message with its key is replaced itself, and
/// the script answers with its own id.
static REPLACE: LazyLock<Script> = LazyLock::new(|| {
    Script::new(&format!(
        "{SUPERSEDED}{}",
        r"
        local index, exchange, expiries = KEYS[1], KEYS[2], KEYS[3]
        local id, prefix, index_name = ARGV[1], ARGV[2], ARGV[3]
        local ongoing, created, releasing = KEYS[4], ARGV[4], ARGV[5] == '1'
        if releasing and superseded(index, ongoing, id, created) then
            redis.call('HSET', exchange, 'state', 'replaced')
            redis.call('ZREM', expiries, id)
            return id
        end
        local earlier = redis.call('GET', index)
        redis.call('SET', index, id)
        redis.call('HSET', exchange, 'keyed', index_name)
        if not earlier or earlier == id then
            return false
        end
        local earlier_key = prefix .. 'exchange:' .. earlier
        if redis.call('HGET', earlier_key, 'state') ~= 'open' then
            return false
        end
        redis.call('HSET', earlier_key, 'state', 'replaced')
        redis.call('ZREM', expiries, earlier)
        redis.call('HSET', exchange, 'replaces', earlier)
        return earlier
        ",
    ))
});

/// Whether a later message than exchange `id`, made at `created`, has its
/// key: one that the key's index names, whatever became of it, a situation
/// that is open or held, or one that began since and has ended. Exchange
/// ids are ULIDs, which sort by when they were made.
const SUPERSEDED: &str = r"
        local function superseded(index, ongoing, id, created)
            local later = redis.call('GET', index)
            local situation = redis.call('HGET', ongoing, 'id')
            local ended = redis.call('HGET', ongoing, 'last_ended_started')
            return (later and later > id) or (situation and situation > id)
                or (ended and tonumber(ended) >= tonumber(created))
        end
";

static IS_SUPERSEDED: LazyLock<Script> = LazyLock::new(|| {
    Script::new(&format!(
        "{SUPERSEDED}return superseded(KEYS[1], KEYS[2], ARGV[1], ARGV[2]) and 1 or 0"
    ))
});

/// Whether `exchange`, which waits for consent, is older than another
/// message with its key from its sender to its recipient, so letting it
/// through would show what the later one replaced.
pub(super) async fn superseded(app: &App, exchange: &Exchange) -> Result<bool, Failure> {
    let Some(key) = &exchange.message.key else {
        return Ok(false);
    };
    let mut connection = app.store.connection().await?;
    Ok(IS_SUPERSEDED
        .key(app.store.key(&named(exchange, key)))
        .key(app.store.key(&situation(exchange, key)))
        .arg(&exchange.id)
        .arg(exchange.created)
        .invoke_async(&mut connection)
        .await?)
}

/// A replacement written in a transaction, and what it expected to
/// replace.
pub(super) struct Replacing {
    /// Where the script's answer is among the transaction's answers.
    answer: usize,
    expected: Option<String>,
}

/// The index of `exchange`'s key, once it opens with one.
fn index(exchange: &Exchange) -> Option<String> {
    let (Some(key), State::Open) = (&exchange.message.key, exchange.state) else {
        return None;
    };
    Some(named(exchange, key))
}

fn named(exchange: &Exchange, key: &str) -> String {
    format!("keyed:{}:{}:{key}", exchange.sender, exchange.recipient)
}

/// The index of the situations with `key`.
fn situation(exchange: &Exchange, key: &str) -> String {
    script::index(&exchange.sender, &exchange.recipient, key)
}

/// Replaces the open exchange with `exchange`'s key, once `exchange`
/// opens, in `pipe`, which also creates or opens `exchange`. A message held
/// for consent replaces nothing until it is let through.
///
/// What it replaces is read first, so that `exchange`'s own announcement
/// names it and the earlier exchange's end is announced in the same
/// transaction. The script decides in that transaction; when another
/// message with the key changed the index in between, [`Replacing::settle`]
/// announces what the script did replace.
pub(super) async fn replace(
    app: &App,
    exchange: &mut Exchange,
    pipe: &mut redis::Pipeline,
) -> Result<Option<Replacing>, Failure> {
    replacing(app, exchange, pipe, false).await
}

/// Replaces as [`replace`] does for `exchange`, which consent let through,
/// unless a later message with its key came between [`superseded`] and the
/// transaction: then `exchange` itself is replaced.
pub(super) async fn release(
    app: &App,
    exchange: &mut Exchange,
    pipe: &mut redis::Pipeline,
) -> Result<Option<Replacing>, Failure> {
    replacing(app, exchange, pipe, true).await
}

async fn replacing(
    app: &App,
    exchange: &mut Exchange,
    pipe: &mut redis::Pipeline,
    releasing: bool,
) -> Result<Option<Replacing>, Failure> {
    let (Some(index), Some(key)) = (index(exchange), &exchange.message.key) else {
        return Ok(None);
    };
    let situation = situation(exchange, key);
    let mut connection = app.store.connection().await?;
    let named: Option<String> = connection.get(app.store.key(&index)).await?;
    let earlier = match named {
        Some(id) if id != exchange.id => match records::load(&app.store, &id).await? {
            Found::Exchange(earlier) if earlier.state == State::Open => Some(*earlier),
            _ => None,
        },
        _ => None,
    };
    exchange.replaces = earlier.as_ref().map(|earlier| earlier.id.clone());
    if let Some(mut earlier) = earlier {
        earlier.state = State::Replaced;
        super::announcing(app, &earlier, pipe).await?;
    }
    // A transaction does not load a script it lacks, so it loads it
    // first.
    pipe.load_script(&REPLACE);
    let answer = pipe.len();
    let mut invocation = REPLACE.prepare_invoke();
    invocation
        .key(app.store.key(&index))
        .key(app.store.key(&records::key(&exchange.id)))
        .key(app.store.key("expiries"))
        .key(app.store.key(&situation))
        .arg(&exchange.id)
        .arg(app.store.key(""))
        .arg(&index)
        .arg(exchange.created)
        .arg(if releasing { "1" } else { "0" });
    pipe.invoke_script(&invocation);
    Ok(Some(Replacing {
        answer,
        expected: exchange.replaces.clone(),
    }))
}

impl Replacing {
    /// Announces the end of what the script replaced, when that is not
    /// what [`replace`] expected, from the transaction's `answers`, and
    /// names it in `exchange`.
    pub(super) async fn settle(
        self,
        app: &App,
        exchange: &mut Exchange,
        answers: &[redis::Value],
    ) -> Result<(), Failure> {
        let replaced: Option<String> = answers
            .get(self.answer)
            .and_then(|answer| redis::from_redis_value_ref(answer).ok())
            .flatten();
        if replaced == self.expected {
            return Ok(());
        }
        if replaced.as_ref() == Some(&exchange.id) {
            exchange.replaces = None;
            exchange.state = State::Replaced;
            return super::announce(app, exchange).await;
        }
        exchange.replaces.clone_from(&replaced);
        let Some(earlier) = replaced else {
            return Ok(());
        };
        let earlier = super::visible(app, &earlier, &exchange.sender).await?;
        super::announce(app, &earlier).await
    }
}

/// Writes `pipe`, a transaction, and finishes the replacement in it, if
/// it holds one.
pub(super) async fn write(
    app: &App,
    exchange: &mut Exchange,
    pipe: &redis::Pipeline,
    replacing: Option<Replacing>,
) -> Result<(), Failure> {
    let mut connection = app.store.connection().await?;
    let answers: Vec<redis::Value> = pipe.query_async(&mut connection).await?;
    finish(app, exchange, &answers, replacing).await
}

/// Settles the replacement in a transaction that was written, if it held
/// one, from the transaction's `answers`, and counts it.
pub(super) async fn finish(
    app: &App,
    exchange: &mut Exchange,
    answers: &[redis::Value],
    replacing: Option<Replacing>,
) -> Result<(), Failure> {
    if let Some(replacing) = replacing {
        replacing.settle(app, exchange, answers).await?;
    }
    if exchange.replaces.is_some() || exchange.state == State::Replaced {
        app.metrics
            .ended(exchange.message.is_question(), State::Replaced);
    }
    Ok(())
}
