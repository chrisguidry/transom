//! Replacing: a message with a key replaces the open exchange with the
//! same key from the same sender to the same recipient.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{JSON, Pair, decide, individual, pair, send};
use crate::app::testing::{TestApp, request};

/// Sends `@chris` a message from `token` with `key`, and returns it.
async fn keyed(pair: &Pair, token: &str, key: &str) -> Value {
    let body = json!({ "summary": "Disk is filling", "key": key }).to_string();
    let (status, exchange) = send(&pair.app, token, "/@chris", &[JSON], &body).await;
    assert_eq!(status, StatusCode::CREATED);
    exchange
}

/// The exchange `id`, as `@chris` sees it.
async fn exchange(pair: &Pair, id: &Value) -> Value {
    let path = format!("/exchanges/{}", id.as_str().unwrap());
    let (_, _, text) = request(&pair.app, "GET", &path, &pair.recipient, &[], "").await;
    serde_json::from_str(&text).unwrap()
}

#[tokio::test]
async fn a_message_with_the_same_key_replaces_the_open_one() {
    let pair = pair().await;
    let earlier = keyed(&pair, &pair.sender, "disk").await;
    let later = keyed(&pair, &pair.sender, "disk").await;
    assert_eq!(
        (
            exchange(&pair, &earlier["id"]).await["state"].clone(),
            later["state"].clone(),
            later["replaces"].clone(),
            later["message"]["key"].clone(),
        ),
        (
            json!("replaced"),
            json!("open"),
            earlier["id"].clone(),
            json!("disk")
        )
    );
}

#[tokio::test]
async fn a_message_with_another_key_replaces_nothing() {
    let pair = pair().await;
    let earlier = keyed(&pair, &pair.sender, "disk").await;
    let later = keyed(&pair, &pair.sender, "memory").await;
    assert_eq!(
        (
            exchange(&pair, &earlier["id"]).await["state"].clone(),
            later["replaces"].clone()
        ),
        (json!("open"), Value::Null)
    );
}

#[tokio::test]
async fn another_senders_message_with_the_same_key_replaces_nothing() {
    let pair = pair().await;
    let other = individual(&pair.app, "ci-bot").await;
    send(&pair.app, &other, "/@chris", &[], "hello").await;
    decide(&pair.app, &pair.recipient, "chris", "allow").await;
    let earlier = keyed(&pair, &pair.sender, "disk").await;
    keyed(&pair, &other, "disk").await;
    assert_eq!(exchange(&pair, &earlier["id"]).await["state"], "open");
}

#[tokio::test]
async fn a_message_that_ended_is_not_replaced() {
    let pair = pair().await;
    let earlier = keyed(&pair, &pair.sender, "disk").await;
    let path = format!("/exchanges/{}/message", earlier["id"].as_str().unwrap());
    request(&pair.app, "DELETE", &path, &pair.sender, &[], "").await;
    let later = keyed(&pair, &pair.sender, "disk").await;
    assert_eq!(
        (
            exchange(&pair, &earlier["id"]).await["state"].clone(),
            later["replaces"].clone()
        ),
        (json!("withdrawn"), Value::Null)
    );
}

#[tokio::test]
async fn held_messages_with_one_key_replace_each_other_once_let_through() {
    let pair = pair().await;
    let stranger = individual(&pair.app, "grocery-bot").await;
    let first = keyed(&pair, &stranger, "milk").await;
    let second = keyed(&pair, &stranger, "milk").await;
    decide(&pair.app, &pair.recipient, "chris", "allow").await;
    let (first, second) = (
        exchange(&pair, &first["id"]).await,
        exchange(&pair, &second["id"]).await,
    );
    assert_eq!(
        (
            first["state"].clone(),
            second["state"].clone(),
            second["replaces"].clone()
        ),
        (json!("replaced"), json!("open"), first["id"].clone())
    );
}

#[tokio::test]
async fn a_key_arrives_as_a_header_or_a_form_field() {
    let pair = pair().await;
    let form = ("content-type", "application/x-www-form-urlencoded");
    let (_, by_header) = send(&pair.app, &pair.sender, "/@chris", &[("key", "disk")], "a").await;
    let (_, by_form) = send(
        &pair.app,
        &pair.sender,
        "/@chris",
        &[form],
        "body=b&key=disk",
    )
    .await;
    assert_eq!(
        (
            by_header["message"]["key"].clone(),
            by_form["replaces"].clone()
        ),
        (json!("disk"), by_header["id"].clone())
    );
}

#[tokio::test]
async fn an_empty_key_is_refused() {
    let pair = pair().await;
    let (status, _) = send(&pair.app, &pair.sender, "/@chris", &[("key", "")], "a").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// A message with the key `disk` that `@chris` sent `@review-bot` before
/// either allowed the other, which waits for consent, once `@chris` allowed
/// `@review-bot`, so that what he sends next arrives at once.
async fn held() -> (Pair, Value) {
    let app = TestApp::new().await;
    let sender = individual(&app, "review-bot").await;
    let recipient = individual(&app, "chris").await;
    let pair = Pair {
        app,
        sender,
        recipient,
    };
    let held = asked(&pair, &json!({})).await;
    send(&pair.app, &pair.sender, "/@chris", &[], "hello").await;
    decide(&pair.app, &pair.recipient, "chris", "allow").await;
    (pair, held)
}

/// Sends `@review-bot` a message from `@chris` with the key `disk` and
/// `fields`, and returns it.
async fn asked(pair: &Pair, fields: &Value) -> Value {
    let mut body = json!({ "summary": "Disk?", "key": "disk" });
    for (name, value) in fields.as_object().unwrap() {
        body[name] = value.clone();
    }
    let body = body.to_string();
    let token = &pair.recipient;
    send(&pair.app, token, "/@review-bot", &[JSON], &body)
        .await
        .1
}

/// The states of the held message, and of one sent later with its key,
/// once `@review-bot` allows `@chris`, for a later one of `sends` in turn.
async fn released(sends: &[Value]) -> (Value, Value) {
    let (pair, held) = held().await;
    let mut later = Value::Null;
    for fields in sends {
        later = asked(&pair, fields).await;
    }
    decide(&pair.app, &pair.sender, "review-bot", "allow").await;
    let state = async |sent: &Value| exchange(&pair, &sent["id"]).await["state"].clone();
    (state(&held).await, state(&later).await)
}

#[tokio::test]
async fn a_held_message_let_through_replaces_no_later_one() {
    let ongoing = json!({ "ongoing": true });
    let end = json!({ "end": true });
    let cases = [
        (vec![json!({})], "open"),
        (vec![ongoing.clone()], "open"),
        (vec![ongoing, end], "ended"),
    ];
    for (sends, later) in cases {
        let states = released(&sends).await;
        assert_eq!(states, (json!("replaced"), json!(later)), "{sends:?}");
    }
}

#[tokio::test]
async fn of_two_held_messages_let_through_the_later_one_stays() {
    for fields in [json!({}), json!({ "ongoing": true })] {
        let app = TestApp::new().await;
        let sender = individual(&app, "review-bot").await;
        let recipient = individual(&app, "chris").await;
        let pair = Pair {
            app,
            sender,
            recipient,
        };
        let older = asked(&pair, &json!({})).await;
        let later = asked(&pair, &fields).await;
        decide(&pair.app, &pair.sender, "review-bot", "allow").await;
        let states = [
            exchange(&pair, &older["id"]).await["state"].clone(),
            exchange(&pair, &later["id"]).await["state"].clone(),
        ];
        assert_eq!(states, ["replaced", "open"], "{fields}");
    }
}

#[tokio::test]
async fn a_later_message_that_comes_while_one_is_let_through_replaces_it() {
    use crate::exchanges::{records, replacing};
    let (pair, held) = held().await;
    let app = &pair.app.app;
    let found = records::load(&app.store, held["id"].as_str().unwrap()).await;
    let records::Found::Exchange(mut releasing) = found.unwrap() else {
        panic!("the held message is stored");
    };
    releasing.state = records::State::Open;
    let mut pipe = redis::pipe();
    pipe.atomic();
    let replacing = replacing::release(app, &mut releasing, &mut pipe)
        .await
        .unwrap();
    let later = asked(&pair, &json!({})).await;
    replacing::write(app, &mut releasing, &pipe, replacing)
        .await
        .unwrap();
    let states = [
        exchange(&pair, &held["id"]).await["state"].clone(),
        exchange(&pair, &later["id"]).await["state"].clone(),
    ];
    assert_eq!(states, ["replaced", "open"]);
}

/// A second message with `@chris`'s first message's key, which replaces
/// it in `pipe`, and `pipe`'s replacement, not yet written.
async fn replacing_first(
    pair: &Pair,
    first: &Value,
    pipe: &mut redis::Pipeline,
) -> (
    crate::exchanges::records::Exchange,
    Option<crate::exchanges::replacing::Replacing>,
) {
    use crate::exchanges::{records, replacing, visible};
    let app = &pair.app.app;
    let mut connection = app.store.connection().await.unwrap();
    let chris: String = redis::cmd("HGET")
        .arg(app.store.key("names"))
        .arg("chris")
        .query_async(&mut connection)
        .await
        .unwrap();
    let mut later = visible(app, first["id"].as_str().unwrap(), &chris)
        .await
        .unwrap();
    later.id = records::new_id();
    pipe.atomic();
    records::create(pipe, &app.store, &later);
    let replacing = replacing::replace(app, &mut later, pipe).await.unwrap();
    (later, replacing)
}

#[tokio::test]
async fn a_replacement_announces_what_it_replaced_when_another_message_came_between() {
    let pair = pair().await;
    let first = keyed(&pair, &pair.sender, "disk").await;
    let mut pipe = redis::pipe();
    let (mut later, replacing) = replacing_first(&pair, &first, &mut pipe).await;
    let between = keyed(&pair, &pair.sender, "disk").await;
    crate::exchanges::replacing::write(&pair.app.app, &mut later, &pipe, replacing)
        .await
        .unwrap();
    let between = exchange(&pair, &between["id"]).await;
    assert_eq!(
        (later.replaces, between["state"].clone()),
        (between["id"].as_str().map(str::to_owned), json!("replaced"))
    );
}

#[tokio::test]
async fn a_replacement_names_nothing_when_what_it_expected_ended_between() {
    let pair = pair().await;
    let first = keyed(&pair, &pair.sender, "disk").await;
    let mut pipe = redis::pipe();
    let (mut later, replacing) = replacing_first(&pair, &first, &mut pipe).await;
    let withdraw = format!("/exchanges/{}/message", first["id"].as_str().unwrap());
    request(&pair.app, "DELETE", &withdraw, &pair.sender, &[], "").await;
    crate::exchanges::replacing::write(&pair.app.app, &mut later, &pipe, replacing)
        .await
        .unwrap();
    assert_eq!(later.replaces, None);
}
