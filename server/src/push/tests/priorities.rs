//! The priority a phone's one queued wake-up goes out at, when it absorbs
//! wake-ups while it is sent, and when the gateway is older than
//! priorities.

use std::sync::{Arc, Mutex, OnceLock};

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::post;
use serde_json::{Value, json};

use super::devices::phone;
use super::{JSON, Pair, paired};
use crate::app::testing::{TestApp, request};
use crate::exchanges::records::now;
use crate::push::wake_due;

const HOUR: i64 = 60 * 60 * 1000;

/// An ongoing alert at `urgency`.
fn alert(urgency: &str) -> Value {
    json!({ "summary": "Disk hot", "ongoing": true, "key": "disk", "urgency": urgency })
}

/// Sends `body` from `@review-bot` to `@chris` on `app`.
async fn send(app: &TestApp, bot: &str, body: &Value) {
    request(app, "POST", "/@chris", bot, &[JSON], body.to_string()).await;
}

/// A stand-in gateway, which records each body it is sent and answers
/// with what `answer` makes of it. While it answers its first wake-up, it
/// sends `@chris` the update it holds, as a change that lands while a
/// wake-up is being sent.
struct StandIn {
    url: String,
    bodies: Arc<Mutex<Vec<Value>>>,
    meanwhile: Arc<OnceLock<(TestApp, String, Value)>>,
}

impl StandIn {
    async fn start(answer: fn(&Value) -> StatusCode) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let meanwhile: Arc<OnceLock<(TestApp, String, Value)>> = Arc::new(OnceLock::new());
        let (recorded, during) = (bodies.clone(), meanwhile.clone());
        let router = Router::new().route(
            "/",
            post(move |Json(body): Json<Value>| async move {
                let first = {
                    let mut bodies = recorded.lock().unwrap();
                    bodies.push(body.clone());
                    bodies.len() == 1
                };
                if let (true, Some((app, bot, update))) = (first, during.get()) {
                    send(app, bot, update).await;
                }
                answer(&body)
            }),
        );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            url,
            bodies,
            meanwhile,
        }
    }

    fn bodies(&self) -> Vec<Value> {
        self.bodies.lock().unwrap().clone()
    }
}

/// `@chris`, whose phone wakes through `gateway`, which sends `update`
/// while it answers its first wake-up.
async fn phone_of_chris(gateway: &StandIn, update: Value) -> Pair {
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
    let replica = TestApp {
        app: pair.app.app.clone(),
        issuer: pair.app.issuer.clone(),
    };
    let _ = gateway.meanwhile.set((replica, pair.bot.clone(), update));
    pair
}

#[tokio::test]
async fn a_quiet_wake_up_absorbed_while_a_sound_is_sent_goes_out_at_normal() {
    let gateway = StandIn::start(|_| StatusCode::ACCEPTED).await;
    let pair = phone_of_chris(&gateway, alert("high")).await;
    send(&pair.app, &pair.bot, &alert("high")).await;
    let attempted = [
        wake_due(&pair.app.app, now()).await.unwrap(),
        wake_due(&pair.app.app, now()).await.unwrap(),
    ];
    assert_eq!(
        (attempted, gateway.bodies()),
        (
            [1, 1],
            vec![
                json!({ "token": "a-phone" }),
                json!({ "token": "a-phone", "priority": "normal" })
            ]
        )
    );
}

#[tokio::test]
async fn a_wake_up_given_up_on_is_still_sent_for_what_it_absorbed() {
    let gateway = StandIn::start(|_| StatusCode::SERVICE_UNAVAILABLE).await;
    let pair = phone_of_chris(&gateway, alert("urgent")).await;
    send(&pair.app, &pair.bot, &alert("high")).await;
    let later = now() + 2 * HOUR;
    let attempted = [
        wake_due(&pair.app.app, later).await.unwrap(),
        wake_due(&pair.app.app, later).await.unwrap(),
    ];
    assert_eq!(attempted, [1, 1]);
}

/// How a gateway that predates priorities answers: it refuses a field it
/// does not know.
fn older(body: &Value) -> StatusCode {
    if body.get("priority").is_some() {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::ACCEPTED
    }
}

#[tokio::test]
async fn an_older_gateway_is_sent_a_normal_wake_up_at_its_default() {
    let gateway = StandIn::start(older).await;
    let pair = phone_of_chris(&gateway, alert("high")).await;
    send(&pair.app, &pair.bot, &alert("high")).await;
    for _ in 0..2 {
        wake_due(&pair.app.app, now()).await.unwrap();
    }
    assert_eq!(
        gateway.bodies(),
        [
            json!({ "token": "a-phone" }),
            json!({ "token": "a-phone", "priority": "normal" }),
            json!({ "token": "a-phone" })
        ]
    );
}
