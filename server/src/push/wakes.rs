//! Waking phones that wake by FCM: a queue in Redis that every server
//! drains, of wake-ups for the wake-up gateway. A wake-up carries nothing
//! but the phone's installation ID, and the app syncs from the server
//! when it wakes, so one wake-up brings everything that changed since the
//! last.
//!
//! - `wakes`, a sorted set of wake-up ids by when each is next due, or
//!   while a server attempts it, when its lease runs out (`queue.rs`).
//! - `wake:{identity}:{device}`, a hash of the one wake-up a phone has
//!   queued: its `identity` and `device`, its FCM `priority`, how many
//!   `attempts` it has had, when it was `first` queued, its `generation`,
//!   which counts the wake-ups it absorbed, and `since`, the highest
//!   priority it absorbed since its current attempt began. The token is read
//!   from the device at each attempt, so a phone that registers a new
//!   token is woken by it. A wake-up of a phone that is forgotten as it is
//!   queued, as when its session ends, has an id of its own and carries
//!   its `token` instead.
//!
//! A phone has at most one wake-up queued, so a situation that changes
//! every few seconds wakes it once per attempt rather than queueing a
//! wake-up per change behind the gateway's limit. A wake-up queued while
//! another waits is absorbed by it, which keeps the higher priority. One
//! queued while another is being sent may come too late for that one, so
//! it bumps the generation, and the attempt that finds the generation
//! moved queues the phone again rather than finishing, at the priority of
//! what it absorbed while it was sent: a quiet redraw that arrives while a
//! sound is sent goes out at normal priority.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::LazyLock;
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use axum::http::StatusCode;
use axum::http::header::RETRY_AFTER;
use serde_json::{Value, json};

use super::devices::{self, Device, Wake};
use crate::app::{App, Failure};
use crate::metrics::{Channel, Outcome};
use crate::queue::Queue;
use crate::store::Store;

/// How long transom keeps trying a wake-up before giving up on it.
const GIVE_UP_AFTER: i64 = 60 * 60 * 1000;

/// The longest wait between two attempts the gateway gave no time for.
const LONGEST_BACKOFF: i64 = 5 * 60 * 1000;

/// How long the gateway has to answer one attempt. It waits on FCM for up
/// to 10 seconds itself.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The wake-ups waiting for an attempt. An attempt waits up to
/// [`TIMEOUT`] for the gateway, and a lease of a minute leaves room for the
/// writes around it.
pub(super) const WAKES: Queue = Queue::new("wakes", "wake", Duration::from_secs(60));

/// How soon FCM should deliver a wake-up: at once for a change that makes
/// a sound, and when the phone next wakes anyway for a quiet redraw, which
/// spends none of the high-priority messages FCM allows an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Priority {
    High,
    Normal,
}

impl Priority {
    fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Normal => "normal",
        }
    }
}

/// Queues a phone's wake-up, or folds it into the one the phone has
/// queued, as the module describes.
static QUEUE: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        r"
        local wakes, item = KEYS[1], KEYS[2]
        local id, now, identity, device, priority = ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5]
        if redis.call('ZSCORE', wakes, id) then
            if priority == 'high' then
                redis.call('HSET', item, 'priority', 'high', 'since', 'high')
            else
                redis.call('HSETNX', item, 'since', priority)
            end
            redis.call('HINCRBY', item, 'generation', 1)
            return 0
        end
        redis.call('HSET', item, 'identity', identity, 'device', device, 'priority', priority,
            'attempts', 0, 'first', now, 'generation', 0)
        redis.call('ZADD', wakes, now, id)
        return 1
        ",
    )
});

/// Finishes a wake-up that was sent, unless it absorbed another while it
/// was being sent, which queues it again at once at the priority of what
/// it absorbed.
static FINISH: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        r"
        local wakes, item = KEYS[1], KEYS[2]
        local id, generation, now = ARGV[1], ARGV[2], ARGV[3]
        if (redis.call('HGET', item, 'generation') or '0') == generation then
            redis.call('ZREM', wakes, id)
            redis.call('DEL', item)
            return 1
        end
        local since = redis.call('HGET', item, 'since')
        if since then
            redis.call('HSET', item, 'priority', since)
            redis.call('HDEL', item, 'since')
        end
        redis.call('HSET', item, 'attempts', 0, 'first', now)
        redis.call('ZADD', wakes, now, id)
        return 0
        ",
    )
});

/// Queues a wake-up at `priority` for each of `identity`'s `devices` that
/// wakes by FCM, due at once, in `pipe`, under the phone's one wake key.
pub(crate) fn enqueue(
    pipe: &mut redis::Pipeline,
    app: &App,
    identity: &str,
    devices: &[(String, Device)],
    now: i64,
    priority: Priority,
) {
    let phones = devices
        .iter()
        .filter(|(_, device)| matches!(device.wake, Wake::Fcm(_)));
    for (device, _) in phones {
        let id = format!("{identity}:{device}");
        // A transaction does not load a script it lacks, so it loads it
        // first.
        pipe.load_script(&QUEUE);
        let mut invocation = QUEUE.prepare_invoke();
        invocation
            .key(app.store.key(WAKES.name()))
            .key(WAKES.item_key(&app.store, &id))
            .arg(&id)
            .arg(now)
            .arg(identity)
            .arg(device)
            .arg(priority.as_str());
        pipe.invoke_script(&invocation);
    }
}

/// Removes wake-up `id`, which `generation` of was sent, at `now`, and
/// returns whether it did, rather than queueing it again for what it
/// absorbed.
pub(super) async fn finish(
    store: &Store,
    id: &str,
    generation: i64,
    now: i64,
) -> redis::RedisResult<bool> {
    let mut connection = store.connection().await?;
    let removed: i64 = FINISH
        .key(store.key(WAKES.name()))
        .key(WAKES.item_key(store, id))
        .arg(id)
        .arg(generation)
        .arg(now)
        .invoke_async(&mut connection)
        .await?;
    Ok(removed == 1)
}

/// Reads wake-up `id` as its attempt begins, and starts counting what it
/// absorbs from now, in one step, so a wake-up queued in between is
/// either read here or counted for the requeue.
pub(super) async fn begin(store: &Store, id: &str) -> redis::RedisResult<HashMap<String, String>> {
    let key = WAKES.item_key(store, id);
    let mut connection = store.connection().await?;
    let (stored,): (HashMap<String, String>,) = redis::pipe()
        .atomic()
        .hgetall(&key)
        .hdel(&key, "since")
        .ignore()
        .query_async(&mut connection)
        .await?;
    Ok(stored)
}

/// Queues a wake-up for the phone that wakes by `token`, the device
/// `device` of `identity`, which is forgotten in the same transaction, due
/// at once, in `pipe`.
pub(crate) fn enqueue_to(
    pipe: &mut redis::Pipeline,
    app: &App,
    (identity, device): (&str, &str),
    token: &str,
    now: i64,
) {
    let id = ulid::Ulid::generate().to_string();
    WAKES.add(
        pipe,
        &app.store,
        &id,
        &[
            ("identity", identity),
            ("device", device),
            ("token", token),
            ("attempts", "0"),
            ("first", &now.to_string()),
        ],
        now,
    );
}

/// A short, stable name for `token`, from which the token cannot be
/// recovered: the same one the gateway logs, so the server's log lines
/// and the gateway's name the same phone. Anyone who holds a token may ask
/// the gateway to wake that phone, so no log line holds one.
fn fingerprint(token: &str) -> String {
    let mut name = String::new();
    for byte in &digest(&SHA256, token.as_bytes()).as_ref()[..6] {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

/// What became of one attempt.
enum Attempt {
    /// The gateway took it, or it can never be delivered.
    Done,
    /// The gateway could not take it now: try again after this many
    /// milliseconds, when it said.
    Again(Option<i64>),
}

/// Makes one attempt at waking one phone.
async fn attempt(app: &App, fields: &Fields) -> Result<Attempt, Failure> {
    // A phone that is gone, or that no longer wakes by FCM, gets nothing
    // more.
    let token = match fields.token.clone() {
        Some(token) => token,
        None => match devices::current(app, &fields.identity, &fields.device).await? {
            Some(Device {
                wake: Wake::Fcm(token),
                ..
            }) => token,
            _ => return Ok(Attempt::Done),
        },
    };
    let device = fingerprint(&token);
    let mut sent = post(app, &token, fields.priority).await;
    // A gateway older than priorities refuses a body that names one, so a
    // normal-priority wake-up it refuses goes again at its default, high,
    // rather than not at all.
    if fields.priority == Priority::Normal
        && matches!(&sent, Ok(response) if response.status() == StatusCode::BAD_REQUEST)
    {
        sent = post(app, &token, Priority::High).await;
    }
    let response = match sent {
        Ok(response) => response,
        Err(error) => {
            tracing::warn!(%device, %error, "the wake-up gateway could not be reached");
            app.metrics.attempted(Channel::Wake, Outcome::Unreachable);
            return Ok(Attempt::Again(None));
        }
    };
    let status = response.status();
    let retry_after = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok()?.parse::<i64>().ok())
        .map(|seconds| seconds.saturating_mul(1000));
    let body: Value = response.json().await.unwrap_or_default();
    let reason = body["error"].as_str();
    let (outcome, attempt) = match (status.as_u16(), reason) {
        (200..=299, _) => {
            tracing::info!(%device, %status, "the gateway woke a phone");
            (Outcome::Delivered, Attempt::Done)
        }
        // Only the gateway's own 404, which names its reason, means FCM
        // will never deliver to the token. A 404 from anything else, such
        // as a setting that names the wrong URL, must not forget phones.
        (404, Some(reason)) => {
            tracing::info!(%device, reason, "the gateway forgot a phone");
            devices::forget(app, &fields.identity, &fields.device).await?;
            (Outcome::Forgotten, Attempt::Done)
        }
        // The gateway's limit for the token, FCM busy or failing, or a
        // proxy in front of the gateway that cannot reach it. A 502 is
        // left out: it is FCM refusing the wake-up for a reason that
        // trying again does not change.
        (429 | 500 | 501 | 503..=599, _) => {
            tracing::warn!(%device, %status, reason, "the wake-up gateway was busy");
            (Outcome::Busy, Attempt::Again(retry_after))
        }
        _ => {
            tracing::error!(%device, %status, reason, "the wake-up gateway refused a wake-up");
            (Outcome::Refused, Attempt::Done)
        }
    };
    app.metrics.attempted(Channel::Wake, outcome);
    Ok(attempt)
}

/// Asks the gateway to wake the phone of `token` at `priority`.
async fn post(app: &App, token: &str, priority: Priority) -> reqwest::Result<reqwest::Response> {
    app.http
        .post(&app.wake_gateway)
        .timeout(TIMEOUT)
        .json(&body(token, priority))
        .send()
        .await
}

/// What the gateway is sent. A gateway older than priorities refuses a
/// field it does not know, so a wake-up at high priority, its default,
/// names none.
fn body(token: &str, priority: Priority) -> Value {
    match priority {
        Priority::High => json!({ "token": token }),
        Priority::Normal => json!({ "token": token, "priority": "normal" }),
    }
}

/// One queued wake-up, as Redis holds it.
struct Fields {
    identity: String,
    device: String,
    priority: Priority,
    attempts: i64,
    first: i64,
    generation: i64,
    /// The token of a phone forgotten as the wake-up was queued.
    token: Option<String>,
}

/// Attempts every wake-up due by `now`, rescheduling each the gateway could
/// not take after the time it gave, or with a backoff that doubles, up to
/// five minutes, and dropping one that has failed for an hour. A phone has
/// one wake-up queued, as the module describes, so a pass wakes it once.
/// Returns how many were attempted. Servers sharing a Redis can all run
/// this: each claims a wake-up before it attempts it.
pub(crate) async fn wake_due(app: &App, now: i64) -> Result<usize, Failure> {
    let store = &app.store;
    let mut attempted = 0;
    for id in WAKES.due(store, now).await? {
        if !WAKES.claim(app, &id, now).await? {
            continue;
        }
        let stored = begin(store, &id).await?;
        let Some(fields) = fields(&stored) else {
            let generation = stored.get("generation").and_then(|at| at.parse().ok());
            finish(store, &id, generation.unwrap_or_default(), now).await?;
            continue;
        };
        attempted += 1;
        match attempt(app, &fields).await? {
            Attempt::Again(retry_after) if now - fields.first < GIVE_UP_AFTER => {
                let backoff = (1000_i64 << fields.attempts.min(22)).min(LONGEST_BACKOFF);
                let due = now + retry_after.unwrap_or(backoff);
                WAKES.retry(store, &id, fields.attempts + 1, due).await?;
            }
            // A wake-up given up on is still sent for what it absorbed
            // while it was tried.
            Attempt::Again(_) => {
                if finish(store, &id, fields.generation, now).await? {
                    app.metrics.dropped(Channel::Wake);
                }
            }
            Attempt::Done => {
                finish(store, &id, fields.generation, now).await?;
            }
        }
    }
    Ok(attempted)
}

fn fields(stored: &HashMap<String, String>) -> Option<Fields> {
    let number = |name: &str| stored.get(name)?.parse().ok();
    Some(Fields {
        identity: stored.get("identity")?.clone(),
        device: stored.get("device")?.clone(),
        priority: match stored.get("priority").map(String::as_str) {
            Some("normal") => Priority::Normal,
            _ => Priority::High,
        },
        attempts: number("attempts")?,
        first: number("first")?,
        generation: number("generation").unwrap_or_default(),
        token: stored.get("token").cloned(),
    })
}
