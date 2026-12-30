//! An answer is news to whoever asked: a reply by someone else makes an
//! exchange unread for its sender, until the sender marks it read.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{JSON, Pair, household, pair, send};
use crate::app::testing::{TestApp, decide, events, request};
use crate::exchanges::ongoing::lapses::lapse_due;
use crate::exchanges::records::now;

/// Asks `body` of `to` as `token`, and returns the exchange's id.
async fn ask(app: &TestApp, token: &str, to: &str, body: &Value) -> String {
    let (status, exchange) = send(app, token, to, &[JSON], &body.to_string()).await;
    assert_eq!(status, StatusCode::CREATED, "{exchange}");
    exchange["id"].as_str().unwrap().to_owned()
}

/// `@chris` asks `@review-bot`, whom he allowed, something.
async fn asked(pair: &Pair) -> String {
    let body = json!({ "body": "What changed overnight?", "prompt": "" });
    ask(&pair.app, &pair.recipient, "/@review-bot", &body).await
}

/// A situation of `@chris`'s that `@review-bot` may acknowledge for an
/// hour.
fn situation() -> Value {
    json!({
        "summary": "Moving the database", "ongoing": true, "key": "move",
        "choices": [{ "label": "Hold off", "for": "1h" }],
    })
}

async fn reply(app: &TestApp, token: &str, id: &str, body: &Value) {
    let path = format!("/exchanges/{id}/reply");
    let (status, _, text) = request(app, "PUT", &path, token, &[JSON], body.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{text}");
}

fn text() -> Value {
    json!({ "text": "Nothing did." })
}

/// The `read` of exchange `id` in `@{name}`'s own list, or null when it
/// has none.
async fn read(app: &TestApp, token: &str, name: &str, id: &str) -> Value {
    let path = format!("/@{name}/exchanges");
    let (_, _, text) = request(app, "GET", &path, token, &[], "").await;
    let list: Value = serde_json::from_str(&text).unwrap();
    let listed = list["exchanges"].as_array().unwrap();
    let found = listed.iter().find(|exchange| exchange["id"] == id).unwrap();
    found["read"].clone()
}

/// Requests `method` on `@chris`'s read state of exchange `id`.
async fn mark(pair: &Pair, method: &str, id: &str) -> StatusCode {
    let path = format!("/exchanges/{id}/@chris");
    request(&pair.app, method, &path, &pair.recipient, &[], "")
        .await
        .0
}

#[tokio::test]
async fn is_unread_from_the_reply_until_the_sender_reads_it() {
    let pair = pair().await;
    let id = asked(&pair).await;
    let read = async || read(&pair.app, &pair.recipient, "chris", &id).await;
    // There is nothing to read yet, and a read that comes too late, after
    // an update cleared the answer, looks the same, so it is no error.
    let early = [
        mark(&pair, "PUT", &id).await,
        mark(&pair, "DELETE", &id).await,
    ];
    let before = read().await;
    reply(&pair.app, &pair.sender, &id, &text()).await;
    let answered = read().await;
    mark(&pair, "PUT", &id).await;
    let marked = read().await;
    mark(&pair, "DELETE", &id).await;
    assert_eq!(
        (early, before, answered, marked, read().await),
        (
            [StatusCode::OK, StatusCode::NOT_FOUND],
            Value::Null,
            json!(false),
            json!(true),
            json!(false)
        )
    );
}

#[tokio::test]
async fn the_senders_feed_says_so_and_no_one_elses_does() {
    let pair = pair().await;
    let id = asked(&pair).await;
    let replying = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        reply(&pair.app, &pair.sender, &id, &text()).await;
    };
    let seen = events(&pair.app, "/@chris/exchanges", &pair.recipient, 1, replying).await;
    let (_, whole) = {
        let path = format!("/exchanges/{id}");
        let (status, _, text) = request(&pair.app, "GET", &path, &pair.sender, &[], "").await;
        (status, serde_json::from_str::<Value>(&text).unwrap())
    };
    assert_eq!(
        (
            seen[0].1["state"].clone(),
            seen[0].1["read"].clone(),
            whole["read"].clone()
        ),
        (json!("replied"), json!(false), Value::Null)
    );
}

#[tokio::test]
async fn an_answer_from_before_senders_heard_of_them_is_not_news() {
    let pair = pair().await;
    let id = asked(&pair).await;
    reply(&pair.app, &pair.sender, &id, &text()).await;
    let store = &pair.app.app.store;
    let mut connection = store.connection().await.unwrap();
    // A server that predates this writes the reply without this field.
    let () = redis::cmd("HDEL")
        .arg(store.key(&format!("exchange:{id}")))
        .arg("news")
        .query_async(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        read(&pair.app, &pair.recipient, "chris", &id).await,
        Value::Null
    );
}

/// `@chris` and `@spouse` in `@household`, and an exchange of `@chris`'s to
/// it that he has read.
async fn told_the_household() -> (TestApp, String, String, String) {
    let (app, chris, spouse) = household().await;
    request(&app, "PUT", "/@household/members/@spouse", &chris, &[], "").await;
    decide(&app, &spouse, "spouse", "join").await;
    let body = json!({ "summary": "Dinner?", "prompt": "" });
    let id = ask(&app, &chris, "/@household", &body).await;
    let path = format!("/exchanges/{id}/@chris");
    request(&app, "PUT", &path, &chris, &[], "").await;
    (app, chris, spouse, id)
}

#[tokio::test]
async fn is_news_to_a_sender_who_received_its_own_message() {
    let (app, chris, spouse, id) = told_the_household().await;
    let before = read(&app, &chris, "chris", &id).await;
    reply(&app, &spouse, &id, &text()).await;
    let after = read(&app, &chris, "chris", &id).await;
    assert_eq!((before, after), (json!(true), json!(false)));
}

#[tokio::test]
async fn a_senders_own_reply_is_not_news() {
    let (app, chris, _, id) = told_the_household().await;
    reply(&app, &chris, &id, &text()).await;
    assert_eq!(read(&app, &chris, "chris", &id).await, json!(true));
}

#[tokio::test]
async fn a_reply_to_a_situation_is_news_until_the_question_opens_again() {
    let pair = pair().await;
    let read = async |id: &str| read(&pair.app, &pair.recipient, "chris", id).await;
    let id = ask(&pair.app, &pair.recipient, "/@review-bot", &situation()).await;
    let hold = json!({ "choice": "Hold off" });
    reply(&pair.app, &pair.sender, &id, &hold).await;
    let replied = read(&id).await;
    let update = situation().to_string();
    send(&pair.app, &pair.recipient, "/@review-bot", &[JSON], &update).await;
    let updated = read(&id).await;
    reply(&pair.app, &pair.sender, &id, &hold).await;
    let again = read(&id).await;
    lapse_due(&pair.app.app, now() + 2 * 60 * 60 * 1000)
        .await
        .unwrap();
    assert_eq!(
        (replied, updated, again, read(&id).await),
        (json!(false), Value::Null, json!(false), Value::Null)
    );
}

/// Posts `body` to `/@chris/read`, and returns the ids it marked.
async fn mark_many(pair: &Pair, body: Value) -> Value {
    let body = body.to_string();
    let token = &pair.recipient;
    let (_, _, text) = request(&pair.app, "POST", "/@chris/read", token, &[JSON], body).await;
    serde_json::from_str::<Value>(&text).unwrap()["read"].clone()
}

#[tokio::test]
async fn marking_many_takes_answers_and_leaves_out_what_has_none() {
    let pair = pair().await;
    let (answered, open) = (asked(&pair).await, asked(&pair).await);
    reply(&pair.app, &pair.sender, &answered, &text()).await;
    let marked = mark_many(&pair, json!({ "exchanges": [open, answered] })).await;
    assert_eq!(marked, json!([answered]));
}

#[tokio::test]
async fn marking_up_to_a_time_takes_the_answers_that_came_by_then() {
    let pair = pair().await;
    let (early, late, open) = (asked(&pair).await, asked(&pair).await, asked(&pair).await);
    mark_many(
        &pair,
        json!({ "before": jiff::Timestamp::now().to_string() }),
    )
    .await;
    reply(&pair.app, &pair.sender, &early, &text()).await;
    let before = jiff::Timestamp::now().to_string();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    reply(&pair.app, &pair.sender, &late, &text()).await;
    let marked = mark_many(&pair, json!({ "before": before })).await;
    assert_eq!(marked, json!([early]), "{late} and {open} are not read");
}
