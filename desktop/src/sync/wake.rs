//! The moments a lost connection is worth trying again at once: the
//! computer woke from sleep, or the network came back. Each arrives as a
//! signal on the system bus, so the app never asks on a timer.

use futures_util::StreamExt;
use futures_util::stream::BoxStream;

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login {
    /// `true` just before the computer sleeps, and `false` once it wakes.
    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait Network {
    #[zbus(signal)]
    fn state_changed(&self, state: u32) -> zbus::Result<()>;
}

/// `NetworkManager`'s state for a connection that reaches the internet,
/// `NM_STATE_CONNECTED_GLOBAL`, and for one that reaches only its own
/// site, which a server on the home network still answers on.
const CONNECTED: [u32; 2] = [70, 60];

/// The signals that say the computer woke or the network changed, from
/// a connection to the system bus. A computer without logind or
/// `NetworkManager` sends neither, and the feed's own backoff reconnects.
pub struct Signals {
    sleeps: BoxStream<'static, PrepareForSleep>,
    networks: BoxStream<'static, StateChanged>,
}

/// Subscribes to both signals on `system`. The bus has added the match
/// rules by the time this returns, so every signal sent after it reaches
/// the app.
pub async fn subscribe(system: &zbus::Connection) -> Signals {
    let sleeps = async {
        let proxy = LoginProxy::new(system).await.ok()?;
        proxy.receive_prepare_for_sleep().await.ok()
    }
    .await;
    let networks = async {
        let proxy = NetworkProxy::new(system).await.ok()?;
        proxy.receive_state_changed().await.ok()
    }
    .await;
    Signals {
        sleeps: sleeps.map_or_else(|| futures_util::stream::pending().boxed(), StreamExt::boxed),
        networks: networks
            .map_or_else(|| futures_util::stream::pending().boxed(), StreamExt::boxed),
    }
}

impl Signals {
    /// Calls `woke` each time the computer wakes or the network
    /// connects, for as long as the connection is open.
    pub async fn watch(mut self, woke: impl Fn() + Send + 'static) {
        loop {
            tokio::select! {
                Some(signal) = self.sleeps.next() => {
                    if signal.args().is_ok_and(|args| !args.start) {
                        woke();
                    }
                }
                Some(signal) = self.networks.next() => {
                    if signal.args().is_ok_and(|args| CONNECTED.contains(&args.state)) {
                        woke();
                    }
                }
                else => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use test_desktop::system::{CONNECTED_GLOBAL, CONNECTED_SITE, DISCONNECTED};
    use test_desktop::{TestBus, TestSystem};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use tokio::task::JoinHandle;

    use super::*;

    /// logind and `NetworkManager` on a bus of their own, the app
    /// watching them, and each wake it was told of.
    struct Watching {
        system: TestSystem,
        wakes: UnboundedReceiver<()>,
        task: JoinHandle<()>,
        bus: TestBus,
    }

    impl Watching {
        /// Waits until the app is told of one more wake.
        async fn told(&mut self) {
            let next = tokio::time::timeout(Duration::from_secs(10), self.wakes.recv());
            next.await.expect("the wake is told").unwrap();
        }
    }

    async fn watching() -> Watching {
        let bus = TestBus::start();
        let system = TestSystem::serve(bus.connect().await.unwrap());
        let system = system.await.unwrap();
        let (sender, wakes) = unbounded_channel();
        let woke = move || {
            let _ = sender.send(());
        };
        let signals = subscribe(&bus.connect().await.unwrap()).await;
        let task = tokio::spawn(signals.watch(woke));
        Watching {
            system,
            wakes,
            task,
            bus,
        }
    }

    // A signal that is not told is followed by one that is, from the same
    // service: the app hears each service's signals in the order they
    // were sent, so the first wake it is told of comes after the signal
    // before it was heard. It does not hear one service's signals in
    // order with the other's.

    #[tokio::test]
    async fn waking_from_sleep_is_told_and_going_to_sleep_is_not() {
        let mut watching = watching().await;
        watching.system.sleep().await.unwrap();
        watching.system.wake().await.unwrap();
        watching.told().await;
        assert_eq!(watching.wakes.len(), 0);
    }

    #[tokio::test]
    async fn a_network_that_connects_is_told() {
        let mut watching = watching().await;
        watching.system.network(CONNECTED_GLOBAL).await.unwrap();
        watching.system.network(CONNECTED_SITE).await.unwrap();
        watching.told().await;
        watching.told().await;
    }

    #[tokio::test]
    async fn a_network_that_disconnects_is_not_told() {
        let mut watching = watching().await;
        watching.system.network(DISCONNECTED).await.unwrap();
        watching.system.network(CONNECTED_GLOBAL).await.unwrap();
        watching.told().await;
        assert_eq!(watching.wakes.len(), 0);
    }

    #[tokio::test]
    async fn the_watch_ends_with_the_bus() {
        let Watching { task, bus, .. } = watching().await;
        drop(bus);
        let ended = tokio::time::timeout(Duration::from_secs(10), task);
        ended.await.expect("the watch ends").unwrap();
    }
}
