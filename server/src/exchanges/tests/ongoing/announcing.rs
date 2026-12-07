//! What each revision of an ongoing exchange tells the webhooks of its
//! parties, which never echo what a party did itself.

use std::collections::BTreeSet;

use redis::AsyncCommands;
use serde_json::{Value, json};

use super::super::{JSON, Pair, decide, individual, pair, send};
use super::{alert, call, post, start};
use crate::app::testing::{TestApp, request};

/// Points `@{name}`'s webhook at a URL named for it.
async fn hooked(app: &TestApp, token: &str, name: &str) {
    let body = json!({ "webhook": format!("https://hooks.example.com/{name}") }).to_string();
    request(app, "PATCH", &format!("/@{name}"), token, &[JSON], body).await;
}

/// Each webhook queued so far, as who it is for and its event, with
/// `ended_by` for an end.
async fn hooks(app: &TestApp) -> BTreeSet<String> {
    let store = &app.app.store;
    let mut connection = store.connection().await.unwrap();
    let queued: Vec<String> = connection
        .zrange(store.key("deliveries"), 0, -1)
        .await
        .unwrap();
    let mut hooks = BTreeSet::new();
    for id in queued {
        let (url, body): (String, String) = redis::cmd("HMGET")
            .arg(store.key(&format!("delivery:{id}")))
            .arg(&["url", "body"])
            .query_async(&mut connection)
            .await
            .unwrap();
        let body: Value = serde_json::from_str(&body).unwrap();
        let name = url.rsplit('/').next().unwrap();
        let ended_by = body["exchange"]["ended_by"].as_str().unwrap_or_default();
        hooks.insert(
            format!("{name} {} {ended_by}", body["event"].as_str().unwrap())
                .trim()
                .to_owned(),
        );
    }
    hooks
}

/// What the webhooks hear of a step, by the webhooks queued after it that
/// were not queued before.
async fn heard(app: &TestApp, step: impl Future<Output = ()>) -> BTreeSet<String> {
    let before = hooks(app).await;
    step.await;
    hooks(app).await.difference(&before).cloned().collect()
}

/// The pair, with a webhook each.
async fn hooked_pair() -> Pair {
    let pair = pair().await;
    hooked(&pair.app, &pair.sender, "review-bot").await;
    hooked(&pair.app, &pair.recipient, "chris").await;
    pair
}

fn set(hooks: &[&str]) -> BTreeSet<String> {
    hooks.iter().map(|hook| (*hook).to_owned()).collect()
}

#[tokio::test]
async fn a_start_is_received_and_an_update_is_updated_by_the_recipient_only() {
    let pair = hooked_pair().await;
    let started = heard(&pair.app, async {
        start(&pair, &alert()).await;
    })
    .await;
    let updated = heard(&pair.app, async {
        post(&pair, &alert()).await;
    })
    .await;
    assert_eq!(
        (started, updated),
        (set(&["chris received"]), set(&["chris updated"]))
    );
}

#[tokio::test]
async fn a_reply_tells_the_sender_and_leaves_the_replier_alone() {
    let pair = hooked_pair().await;
    let exchange = start(&pair, &alert()).await;
    let path = format!("/exchanges/{}/reply", exchange["id"].as_str().unwrap());
    let replied = heard(&pair.app, async {
        call(
            &pair,
            "PUT",
            &path,
            &pair.recipient,
            &json!({ "choice": "silence" }),
        )
        .await;
    })
    .await;
    assert_eq!(replied, set(&["review-bot replied"]));
}

#[tokio::test]
async fn an_end_tells_every_party_but_the_one_who_ended_it() {
    let pair = hooked_pair().await;
    start(&pair, &alert()).await;
    let by_sender = heard(&pair.app, async {
        post(&pair, &json!({ "key": "disk", "end": true })).await;
    })
    .await;
    let exchange = start(&pair, &alert()).await;
    let path = format!("/exchanges/{}/end", exchange["id"].as_str().unwrap());
    let by_recipient = heard(&pair.app, async {
        call(&pair, "POST", &path, &pair.recipient, &Value::Null).await;
    })
    .await;
    assert_eq!(
        (by_sender, by_recipient),
        (
            set(&["chris ended sender"]),
            set(&["review-bot ended @chris"])
        )
    );
}

#[tokio::test]
async fn a_sender_in_the_group_it_sends_to_hears_nothing_of_its_own_sends() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let spouse = individual(&app, "spouse").await;
    request(&app, "PUT", "/@homelab", &chris, &[], "").await;
    request(&app, "PUT", "/@homelab/members/@spouse", &chris, &[], "").await;
    decide(&app, &spouse, "spouse", "join").await;
    hooked(&app, &chris, "chris").await;
    hooked(&app, &spouse, "spouse").await;
    let body = json!({ "summary": "NAS maintenance", "ongoing": true, "key": "nas" }).to_string();
    let ending = json!({ "key": "nas", "end": true }).to_string();
    let heard = heard(&app, async {
        send(&app, &chris, "/@homelab", &[JSON], &body).await;
        send(&app, &chris, "/@homelab", &[JSON], &body).await;
        send(&app, &chris, "/@homelab", &[JSON], &ending).await;
    })
    .await;
    assert_eq!(
        heard,
        set(&["spouse received", "spouse updated", "spouse ended sender"])
    );
}
