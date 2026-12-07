//! Expiring exchanges whose time to live has passed.

use std::sync::Arc;
use std::time::Duration;

use super::changes;
use super::records::{self, Found, State};
use crate::app::{App, Failure};
use crate::identities::records::register_transom;

/// How often transom looks for exchanges that have expired, which bounds
/// how late an expiry can be.
const EVERY: Duration = Duration::from_secs(1);

/// Expires every open or pending exchange due by `now`, and announces each.
/// An ongoing exchange whose lease ran out ends instead.
/// Two servers sharing a Redis can both run this: the transition is atomic,
/// so each exchange expires, and is announced, once.
pub(crate) async fn expire_due(app: &App, now: i64) -> Result<usize, Failure> {
    let mut expired = 0;
    for id in changes::due(&app.store, now).await? {
        if let Some(ended) = super::ongoing::ending::lapse_lease(app, &id, now).await? {
            expired += usize::from(ended);
            continue;
        }
        let (moved, _) = changes::transition(
            &app.store,
            &id,
            &[State::Open, State::Pending],
            State::Expired,
        )
        .await?;
        match (moved, records::load(&app.store, &id).await?) {
            (true, Found::Exchange(exchange)) => {
                app.metrics
                    .ended(exchange.message.is_question(), State::Expired);
                super::announce(app, &exchange).await?;
                expired += 1;
            }
            // An exchange that ended some other way, or is gone, needs no
            // more looking at.
            _ => changes::forget_expiry(&app.store, &id).await?,
        }
    }
    Ok(expired)
}

/// One pass: registers `@transom`, if it is not yet, schedules the deletion
/// of what ended before retention existed, in this server's first pass that
/// reaches Redis, expires and deletes what is due now, and attempts the
/// webhook deliveries, repeats, pushes, and wake-ups that are due.
/// Registering here rather than once at startup means transom starts
/// while Redis is down and registers as soon as Redis is back. Every
/// server registers and backfills, and both change nothing when they run
/// again. A failure is logged rather than stopping the passes, so a Redis
/// outage delays them instead of ending them.
pub(crate) async fn tick(app: &App) {
    let pass = async {
        register_transom(&app.store).await?;
        super::retention::backfill_once(app).await?;
        expire_due(app, records::now()).await?;
        super::retention::delete_due(app, records::now()).await?;
        crate::webhooks::deliver_due(app, records::now()).await?;
        super::repeat_due(app, records::now()).await?;
        super::ongoing::outbox::send_due(app, records::now()).await?;
        super::ongoing::lapses::lapse_due(app, records::now()).await?;
        crate::push::deliver_due(app, records::now()).await?;
        crate::push::wake_due(app, records::now()).await
    };
    if let Err(error) = pass.await {
        app.metrics.maintenance_failed();
        tracing::warn!(%error, "the maintenance pass failed");
    }
}

/// Expires and deletes exchanges as they come due, until the server stops.
/// The first pass runs at once, so exchanges that came due while no server
/// was running expire, or are deleted, at startup. A pass already running
/// when the server stops runs to its end, claiming nothing more.
pub(crate) async fn run(app: Arc<App>) {
    let mut ticks = tokio::time::interval(EVERY);
    loop {
        tokio::select! {
            _ = ticks.tick() => tick(&app).await,
            () = app.stopping.cancelled() => return,
        }
    }
}
