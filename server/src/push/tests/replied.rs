//! A reply reaches whoever asked: a push to each of the sender's browsers
//! with who replied and what they said, and a wake-up for its phones.

use serde_json::{Value, json};

use super::devices::phone;
use super::gateway::Gateway;
use super::{Browser, JSON, Pair, PushService, paired, subscribed};
use crate::app::testing::{TestApp, decide, request};
use crate::exchanges::ongoing::{lapses::lapse_due, outbox};
use crate::exchanges::records::{self, Exchange, Found, Reply, now};
use crate::exchanges::{changes, retention};
use crate::push::{deliver_due, wake_due};

/// Sends `body` as `@chris`, who allowed `@review-bot`, to it, and returns
/// the exchange's id.
async fn ask(pair: &Pair, to: &str, body: &Value) -> String {
    let body = body.to_string();
    let (_, _, text) = request(&pair.app, "POST", to, &pair.chris, &[JSON], body).await;
    let exchange: Value = serde_json::from_str(&text).unwrap();
    exchange["id"].as_str().unwrap().to_owned()
}

async fn reply(pair: &Pair, token: &str, id: &str, body: &Value) {
    let path = format!("/exchanges/{id}/reply");
    let body = body.to_string();
    request(&pair.app, "PUT", &path, token, &[JSON], body).await;
}

/// Each push `@chris`'s browser has received, decrypted, once what is due
/// is delivered.
async fn pushed(pair: &Pair, service: &PushService, browser: &Browser) -> Vec<Value> {
    deliver_due(&pair.app.app, now()).await.unwrap();
    service
        .received()
        .iter()
        .map(|(_, body)| browser.read(body))
        .collect()
}

fn events(pushes: &[Value]) -> Vec<&str> {
    pushes
        .iter()
        .map(|push| push["event"].as_str().unwrap())
        .collect()
}

fn deploy() -> Value {
    json!({
        "summary": "Deploy?", "urgency": "high", "prompt": "",
        "choices": [{ "label": "Ship it", "id": "ship" }],
    })
}

#[tokio::test]
async fn a_push_says_who_replied_and_what() {
    let (pair, service, browser) = subscribed().await;
    let named = json!({ "display_name": "Review bot" }).to_string();
    request(
        &pair.app,
        "PATCH",
        "/@review-bot",
        &pair.bot,
        &[JSON],
        named,
    )
    .await;
    let id = ask(&pair, "/@review-bot", &deploy()).await;
    reply(&pair, &pair.bot, &id, &json!({ "choice": "ship" })).await;
    let pushes = pushed(&pair, &service, &browser).await;
    assert_eq!(
        pushes,
        [json!({
            "event": "replied",
            "id": id,
            "reader": "chris",
            "url": format!("/exchanges/{id}"),
            "title": "Review bot replied",
            "body": "Ship it\nDeploy?",
            "choices": [],
            "urgency": "high",
            "revision": 1,
            "tag": id,
        })]
    );
    let headers = &service.received()[0].0;
    assert_eq!(
        [&headers["urgency"], &headers["topic"]],
        ["high", id.as_str()]
    );
}

/// What the push of a reply `body` to a message with no summary shows
/// under its title.
async fn shown(asked: &str, body: Value) -> String {
    let (pair, service, browser) = subscribed().await;
    let asked = json!({ "body": asked, "prompt": "" });
    let id = ask(&pair, "/@review-bot", &asked).await;
    reply(&pair, &pair.bot, &id, &body).await;
    let pushes = pushed(&pair, &service, &browser).await;
    pushes[0]["body"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_push_shows_the_start_of_a_long_answer() {
    let long = "word ".repeat(100);
    let shown = shown("What changed?\nOvernight.", json!({ "text": long })).await;
    let (said, asked) = shown.rsplit_once('\n').unwrap();
    assert_eq!((said.chars().count(), asked), (300, "What changed?"));
    assert!(said.ends_with('…'), "{said}");
}

#[tokio::test]
async fn a_push_carries_the_picture_of_whoever_replied() {
    let (pair, service, browser) = subscribed().await;
    let picture = include_bytes!("../../identities/transom.png");
    let path = "/@review-bot/picture";
    request(&pair.app, "PUT", path, &pair.bot, &[], picture.to_vec()).await;
    let id = ask(&pair, "/@review-bot", &deploy()).await;
    reply(&pair, &pair.bot, &id, &json!({ "choice": "ship" })).await;
    let pushes = pushed(&pair, &service, &browser).await;
    let icon = pushes[0]["icon"].as_str().unwrap();
    assert!(icon.starts_with("/@review-bot/picture?v="), "{icon}");
}

#[tokio::test]
async fn a_reply_by_the_sender_itself_pushes_no_answer() {
    let (pair, service, browser) = subscribed().await;
    let id = ask(&pair, "/@chris", &deploy()).await;
    reply(&pair, &pair.chris, &id, &json!({ "choice": "ship" })).await;
    let pushes = pushed(&pair, &service, &browser).await;
    assert_eq!(events(&pushes), Vec::<&str>::new());
}

#[tokio::test]
async fn a_very_low_exchange_pushes_no_answer() {
    let (pair, service, browser) = subscribed().await;
    let asked = json!({ "summary": "Synced?", "prompt": "", "urgency": "very-low" });
    let id = ask(&pair, "/@review-bot", &asked).await;
    reply(&pair, &pair.bot, &id, &json!({ "text": "yes" })).await;
    assert_eq!(pushed(&pair, &service, &browser).await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_reply_to_a_situation_is_pushed_as_well() {
    let (pair, service, browser) = subscribed().await;
    let situation = json!({
        "summary": "Moving the database", "ongoing": true, "choices": ["Hold off"],
    });
    let id = ask(&pair, "/@review-bot", &situation).await;
    reply(&pair, &pair.bot, &id, &json!({ "choice": "Hold off" })).await;
    let pushes = pushed(&pair, &service, &browser).await;
    assert_eq!(
        (events(&pushes), pushes[0]["body"].as_str().unwrap()),
        (vec!["replied"], "Hold off\nMoving the database")
    );
}

#[tokio::test]
async fn reading_an_answer_clears_it_on_every_device() {
    let (pair, service, browser) = subscribed().await;
    let mut ids = Vec::new();
    for _ in 0..2 {
        let id = ask(&pair, "/@review-bot", &deploy()).await;
        reply(&pair, &pair.bot, &id, &json!({ "choice": "ship" })).await;
        ids.push(id);
    }
    let one = format!("/exchanges/{}/@chris", ids[0]);
    request(&pair.app, "PUT", &one, &pair.chris, &[], "").await;
    pushed(&pair, &service, &browser).await;
    let rest = json!({ "exchanges": ids }).to_string();
    request(
        &pair.app,
        "POST",
        "/@chris/read",
        &pair.chris,
        &[JSON],
        rest,
    )
    .await;
    let pushes = pushed(&pair, &service, &browser).await;
    let reads: Vec<&Value> = pushes
        .iter()
        .filter(|push| push["event"] == "read")
        .collect();
    assert_eq!(
        reads,
        [
            &json!({ "event": "read", "id": ids[0] }),
            &json!({ "event": "read", "ids": [ids[1]] })
        ]
    );
}

/// The events `@chris`'s browser hears of an answer until retention
/// deletes its exchange, when he does `first` in between.
async fn until_deleted(first: impl AsyncFnOnce(&Pair, &str)) -> Vec<String> {
    let (pair, service, browser) = subscribed().await;
    let id = ask(&pair, "/@review-bot", &deploy()).await;
    reply(&pair, &pair.bot, &id, &json!({ "choice": "ship" })).await;
    first(&pair, &id).await;
    pushed(&pair, &service, &browser).await;
    let later = now() + pair.app.app.retention.milliseconds() + 60_000;
    retention::delete_due(&pair.app.app, later).await.unwrap();
    let mut events: Vec<String> = pushed(&pair, &service, &browser)
        .await
        .iter()
        .filter(|push| push["id"] == id.as_str())
        .map(|push| push["event"].as_str().unwrap().to_owned())
        .collect();
    events.sort();
    events
}

#[tokio::test]
async fn retention_closes_an_answer_that_may_still_show() {
    let unread = until_deleted(async |_, _| {}).await;
    let read = until_deleted(async |pair, id| {
        let path = format!("/exchanges/{id}/@chris");
        request(&pair.app, "PUT", &path, &pair.chris, &[], "").await;
    })
    .await;
    assert_eq!(
        (unread, read),
        (
            vec!["gone".to_owned(), "replied".to_owned()],
            vec!["read".to_owned(), "replied".to_owned()],
        )
    );
}

/// A situation of `@chris`'s that `@review-bot` may answer for an hour.
fn situation() -> Value {
    json!({
        "summary": "Moving the database", "ongoing": true, "key": "move",
        "choices": [{ "label": "Hold off", "for": "1h" }],
    })
}

/// The events `@chris`'s browser hears of a situation that `@review-bot`
/// answers, when `then` happens after.
async fn after_the_answer(then: impl AsyncFnOnce(&Pair, &str)) -> Vec<String> {
    let (pair, service, browser) = subscribed().await;
    let id = ask(&pair, "/@review-bot", &situation()).await;
    reply(&pair, &pair.bot, &id, &json!({ "choice": "Hold off" })).await;
    pushed(&pair, &service, &browser).await;
    then(&pair, &id).await;
    let pushes = pushed(&pair, &service, &browser).await;
    events(&pushes).into_iter().map(str::to_owned).collect()
}

async fn read(pair: &Pair, id: &str) {
    let path = format!("/exchanges/{id}/@chris");
    request(&pair.app, "PUT", &path, &pair.chris, &[], "").await;
}

#[tokio::test]
async fn an_answer_that_an_update_or_a_lapse_clears_is_cleared_once() {
    let update = async |pair: &Pair, _: &str| {
        ask(pair, "/@review-bot", &situation()).await;
    };
    let lapse = async |pair: &Pair, _: &str| {
        let later = now() + 2 * 60 * 60 * 1000;
        lapse_due(&pair.app.app, later).await.unwrap();
        outbox::send_due(&pair.app.app, later).await.unwrap();
    };
    let cleared = ["replied", "read"];
    assert_eq!(after_the_answer(update).await, cleared);
    assert_eq!(after_the_answer(lapse).await, cleared);
    // One read already was cleared by the read.
    let read_first = after_the_answer(async |pair, id| {
        read(pair, id).await;
        update(pair, id).await;
    });
    assert_eq!(read_first.await, cleared);
    let read_first = after_the_answer(async |pair, id| {
        read(pair, id).await;
        lapse(pair, id).await;
    });
    assert_eq!(read_first.await, cleared);
}

/// `@review-bot`'s answer to a situation of `@chris`'s, written as the
/// server writes it before it announces it, and the situation's id.
async fn unannounced(pair: &Pair) -> (String, Exchange) {
    let id = ask(pair, "/@review-bot", &situation()).await;
    let store = &pair.app.app.store;
    let Found::Exchange(exchange) = records::load(store, &id).await.unwrap() else {
        panic!("{id} is stored");
    };
    let reply = Reply {
        choice: Some("Hold off".to_owned()),
        text: None,
        by: exchange.recipient.clone(),
        at: now(),
    };
    changes::reply(store, &id, &reply, 1, None).await.unwrap();
    (id, *exchange)
}

#[tokio::test]
async fn an_answer_read_before_it_is_announced_is_not_pushed_after() {
    let (pair, service, browser) = subscribed().await;
    let (id, _) = unannounced(&pair).await;
    read(&pair, &id).await;
    outbox::send_due(&pair.app.app, now() + 1).await.unwrap();
    let pushes = pushed(&pair, &service, &browser).await;
    assert_eq!(events(&pushes), ["read"]);
}

#[tokio::test]
async fn the_next_answer_is_not_cleared_with_the_one_before() {
    let (pair, service, browser) = subscribed().await;
    let (_, exchange) = unannounced(&pair).await;
    let app = &pair.app.app;
    let mut pipe = redis::pipe();
    pipe.atomic();
    // An update cleared an answer, and this one came before the server
    // announced that.
    outbox::enqueue(&mut pipe, app, &exchange, "unanswered", "", now());
    let mut connection = app.store.connection().await.unwrap();
    let () = pipe.query_async(&mut connection).await.unwrap();
    outbox::send_due(app, now() + 1).await.unwrap();
    let pushes = pushed(&pair, &service, &browser).await;
    assert_eq!(events(&pushes), ["replied"]);
}

#[tokio::test]
async fn deleting_a_group_closes_its_unread_answers() {
    let (pair, service, browser) = subscribed().await;
    let (app, bot) = (&pair.app, &pair.bot);
    request(app, "PUT", "/@household", bot, &[], "").await;
    let mut ids = Vec::new();
    for _ in 0..2 {
        let id = ask(
            &pair,
            "/@household",
            &json!({ "summary": "Dinner?", "prompt": "" }),
        )
        .await;
        ids.push(id);
    }
    decide(app, bot, "household", "allow").await;
    for id in &ids {
        reply(&pair, bot, id, &json!({ "text": "yes" })).await;
    }
    read(&pair, &ids[0]).await;
    pushed(&pair, &service, &browser).await;
    let leaving = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let path = "/@household/members/@review-bot";
        request(app, "DELETE", path, bot, &[], "").await;
    };
    let feed = crate::app::testing::events(app, "/@chris/exchanges", &pair.chris, 2, leaving).await;
    let pushes = pushed(&pair, &service, &browser).await;
    let gone: Vec<&Value> = pushes
        .iter()
        .filter(|push| push["event"] == "gone")
        .collect();
    assert_eq!(gone, [&json!({ "event": "gone", "id": ids[1] })]);
    assert_eq!(feed[0], ("gone".to_owned(), json!({ "id": ids[0] })));
}

/// The priority of each wake-up `@chris`'s phone gets when `@review-bot`
/// replies to `body`.
async fn wakes(body: Value) -> Vec<String> {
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
    let id = ask(&pair, "/@review-bot", &body).await;
    reply(&pair, &pair.bot, &id, &json!({ "choice": "ship" })).await;
    wake_due(&pair.app.app, now()).await.unwrap();
    gateway.priorities()
}

#[tokio::test]
async fn an_answer_wakes_the_senders_phone_at_once() {
    let mut lasting = deploy();
    lasting["ongoing"] = json!(true);
    let wakes = [wakes(deploy()).await, wakes(lasting).await];
    assert_eq!(wakes, [["HIGH"], ["HIGH"]]);
}
