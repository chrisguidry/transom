//! How each revision of an ongoing exchange reaches devices: a sound as
//! an arrival and a high-priority wake-up, a quiet revision as a
//! normal-priority wake-up and no web push, and a phone's wake-ups folded
//! into the one it has queued.

use serde_json::{Value, json};

use super::devices::phone;
use super::gateway::Gateway;
use super::{Browser, JSON, Pair, PushService, paired, subscribed};
use crate::app::testing::{TestApp, request};
use crate::exchanges::records::now;
use crate::push::{deliver_due, wake_due};

/// Sends `body` from `@review-bot` to `@chris`.
async fn send(pair: &Pair, body: &Value) -> Value {
    let (_, _, text) = request(
        &pair.app,
        "POST",
        "/@chris",
        &pair.bot,
        &[JSON],
        body.to_string(),
    )
    .await;
    serde_json::from_str(&text).unwrap()
}

/// An ongoing alert at `urgency`.
fn alert(urgency: &str) -> Value {
    json!({ "summary": "Disk hot", "ongoing": true, "key": "disk", "urgency": urgency })
}

/// The pushes the browser has been delivered since the last time, read.
async fn pushed(pair: &Pair, service: &PushService, browser: &Browser) -> Vec<Value> {
    let before = service.received().len();
    deliver_due(&pair.app.app, now()).await.unwrap();
    service.received()[before..]
        .iter()
        .map(|(_, body)| browser.read(body))
        .collect()
}

#[tokio::test]
async fn a_sounding_revision_pushes_an_arrival_and_a_quiet_one_pushes_nothing() {
    let (pair, service, browser) = subscribed().await;
    send(&pair, &alert("high")).await;
    let started = pushed(&pair, &service, &browser).await;
    send(&pair, &alert("high")).await;
    let quiet = pushed(&pair, &service, &browser).await;
    send(&pair, &alert("urgent")).await;
    let sounding = pushed(&pair, &service, &browser).await;
    send(&pair, &json!({ "key": "disk", "end": true })).await;
    let ended = pushed(&pair, &service, &browser).await;
    let fields = |pushes: &[Value]| -> Vec<(Value, Value, Value)> {
        pushes
            .iter()
            .map(|push| {
                (
                    push["event"].clone(),
                    push["revision"].clone(),
                    push["alerted"].clone(),
                )
            })
            .collect()
    };
    assert_eq!(
        [
            fields(&started),
            fields(&quiet),
            fields(&sounding),
            fields(&ended)
        ],
        [
            vec![(json!("received"), json!(1), json!(1))],
            vec![],
            vec![(json!("received"), json!(3), json!(3))],
            vec![(json!("ended"), json!(4), Value::Null)],
        ]
    );
}

/// Queues announcement `item` again, as a server that stopped before it
/// finished sending it leaves it for the next pass.
async fn left(pair: &Pair, item: &str) {
    let store = &pair.app.app.store;
    let mut connection = store.connection().await.unwrap();
    let () = redis::AsyncCommands::zadd(&mut connection, store.key("announcements"), item, now())
        .await
        .unwrap();
}

#[tokio::test]
async fn an_arrival_retried_after_the_end_pushes_nothing() {
    let (pair, service, browser) = subscribed().await;
    let started = send(&pair, &alert("high")).await;
    send(&pair, &alert("urgent")).await;
    send(&pair, &json!({ "key": "disk", "end": true })).await;
    pushed(&pair, &service, &browser).await;
    let id = started["id"].as_str().unwrap();
    for item in [format!("{id}:1:start"), format!("{id}:2:sounding")] {
        left(&pair, &item).await;
    }
    crate::exchanges::ongoing::outbox::send_due(&pair.app.app, now())
        .await
        .unwrap();
    assert_eq!(pushed(&pair, &service, &browser).await, Vec::<Value>::new());
}

/// `@chris`, whose phone wakes through a gateway of the test's own.
async fn phone_of_chris() -> (Pair, Gateway) {
    let gateway = Gateway::start().await;
    let pair = paired(TestApp::waking_through(&gateway.url).await).await;
    let path = "/@chris/devices/phone";
    request(
        &pair.app,
        "PUT",
        path,
        &pair.chris,
        &[JSON],
        phone("a-phone"),
    )
    .await;
    (pair, gateway)
}

async fn wake(pair: &Pair) -> usize {
    wake_due(&pair.app.app, now()).await.unwrap()
}

#[tokio::test]
async fn a_quiet_revision_wakes_at_normal_priority_and_a_sound_at_high() {
    let (pair, gateway) = phone_of_chris().await;
    for urgency in ["high", "high", "urgent"] {
        send(&pair, &alert(urgency)).await;
        wake(&pair).await;
    }
    assert_eq!(gateway.priorities(), ["HIGH", "NORMAL", "HIGH"]);
}

#[tokio::test]
async fn a_phone_has_one_wake_up_queued_which_keeps_the_higher_priority() {
    let (pair, gateway) = phone_of_chris().await;
    let mut attempted = Vec::new();
    for urgencies in [
        &["high", "high"][..],
        &["high", "high"],
        &["high", "urgent"],
    ] {
        for urgency in urgencies {
            send(&pair, &alert(urgency)).await;
        }
        attempted.push(wake(&pair).await);
    }
    assert_eq!(
        (attempted, gateway.priorities()),
        (
            vec![1, 1, 1],
            vec!["HIGH".to_owned(), "NORMAL".to_owned(), "HIGH".to_owned()]
        )
    );
}

#[tokio::test]
async fn a_wake_up_queued_while_one_is_sent_is_sent_after_it() {
    let (pair, _gateway) = phone_of_chris().await;
    send(&pair, &alert("high")).await;
    let app = &pair.app.app;
    let store = &app.store;
    let mut connection = store.connection().await.unwrap();
    let queued: Vec<String> =
        redis::AsyncCommands::zrange(&mut connection, store.key("wakes"), 0, -1)
            .await
            .unwrap();
    let at = now();
    assert!(
        super::super::wakes::WAKES
            .claim(app, &queued[0], at)
            .await
            .unwrap()
    );
    send(&pair, &alert("high")).await;
    super::super::wakes::finish(store, &queued[0], 0, at)
        .await
        .unwrap();
    assert_eq!(wake(&pair).await, 1);
}
