//! Ongoing exchanges in the pages, as a browser asks for them from a real
//! transom: the inbox's Ongoing section, and an exchange's page with End
//! and its question.

use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::app::testing::{TestApp, decide, request};

const HTML: (&str, &str) = ("accept", "text/html,application/xhtml+xml");
const JSON: (&str, &str) = ("content-type", "application/json");

async fn individual(app: &TestApp, name: &str) -> String {
    let token = app.issuer.token(&ulid::Ulid::generate().to_string());
    request(app, "PUT", &format!("/@{name}"), &token, &[], "").await;
    token
}

/// `@chris`, who allowed `@alertmanager`, and the ongoing exchange that
/// `@alertmanager` started with `body`: the app, the sender's token,
/// `@chris`'s token, and the exchange's id.
async fn going_on(body: &Value) -> (TestApp, String, String, String) {
    let app = TestApp::new().await;
    let sender = individual(&app, "alertmanager").await;
    let chris = individual(&app, "chris").await;
    let (_, _, sent) = request(&app, "POST", "/@chris", &sender, &[JSON], body.to_string()).await;
    decide(&app, &chris, "chris", "allow").await;
    let sent: Value = serde_json::from_str(&sent).unwrap();
    (app, sender, chris, sent["id"].as_str().unwrap().to_owned())
}

fn alert() -> Value {
    json!({
        "summary": "Disk hot on node-3", "ongoing": true, "key": "disk",
        "disposition": "problem", "urgency": "high",
        "choices": [{"label": "Silence 1h", "id": "silence", "for": "1h"}],
    })
}

async fn page(app: &TestApp, token: &str, path: &str) -> String {
    let (status, _, page) = request(app, "GET", path, token, &[HTML], "").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    page
}

fn has(page: &str, expected: &[&str]) {
    for expected in expected {
        assert!(page.contains(expected), "{expected} in {page}");
    }
}

#[tokio::test]
async fn the_inbox_shows_what_is_going_on_with_its_choices_and_how_long() {
    let (app, _, chris, id) = going_on(&alert()).await;
    let inbox = page(&app, &chris, "/@chris/exchanges").await;
    has(
        &inbox,
        &[
            r#"<h2 id="ongoing">Ongoing · 1</h2>"#,
            r#"<time class="for""#,
            ">for 1m</time>",
            r#"<input type="hidden" name="revision" value="1">"#,
            r#"value="silence">Silence 1h</button>"#,
            &format!(r#"<input type="hidden" name="exchanges" value="{id}">"#),
        ],
    );
    assert!(!inbox.contains("Unread ·"), "{inbox}");
}

#[tokio::test]
async fn once_read_the_inbox_is_caught_up_with_what_still_goes_on() {
    let (app, _, chris, id) = going_on(&alert()).await;
    request(
        &app,
        "PUT",
        &format!("/exchanges/{id}/@chris"),
        &chris,
        &[],
        "",
    )
    .await;
    let inbox = page(&app, &chris, "/@chris/exchanges").await;
    has(
        &inbox,
        &["You're all caught up. 1 thing is still going on."],
    );
}

#[tokio::test]
async fn an_ongoing_page_says_how_long_and_offers_to_end_it_after_asking() {
    let (app, _, chris, id) = going_on(&alert()).await;
    let exchange = page(&app, &chris, &format!("/exchanges/{id}")).await;
    has(
        &exchange,
        &[
            r#"Ongoing <time class="for""#,
            r#"<input type="hidden" name="revision" value="1">"#,
            "data-end-ask>End</button>",
            "<span>End for @chris?</span>",
            &format!(r#"hx-post="/exchanges/{id}/end""#),
        ],
    );
    assert!(!exchange.contains("Withdraw"), "{exchange}");
}

#[tokio::test]
async fn its_sender_may_withdraw_it_or_end_it() {
    let (app, sender, _, id) = going_on(&alert()).await;
    let exchange = page(&app, &sender, &format!("/exchanges/{id}")).await;
    has(
        &exchange,
        &[
            "<span>End for @chris?</span>",
            r#"title="For a message sent in error">Withdraw</button>"#,
        ],
    );
}

#[tokio::test]
async fn ending_for_a_group_names_everyone_in_it() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let spouse = individual(&app, "spouse").await;
    request(&app, "PUT", "/@homelab", &chris, &[], "").await;
    request(&app, "PUT", "/@homelab/members/@spouse", &chris, &[], "").await;
    decide(&app, &spouse, "spouse", "join").await;
    let body = json!({"summary": "NAS maintenance", "ongoing": true, "key": "nas"}).to_string();
    let (_, _, sent) = request(&app, "POST", "/@homelab", &chris, &[JSON], body).await;
    let id = serde_json::from_str::<Value>(&sent).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (token, who) in [(&spouse, "a member"), (&chris, "its sender")] {
        let exchange = page(&app, token, &format!("/exchanges/{id}")).await;
        assert!(
            exchange.contains("<span>End for everyone in @homelab?</span>"),
            "{who}: {exchange}"
        );
    }
}

#[tokio::test]
async fn an_ended_problem_says_it_resolved_and_offers_nothing() {
    let (app, _, chris, id) = going_on(&alert()).await;
    let (status, _, _) = request(
        &app,
        "POST",
        &format!("/exchanges/{id}/end"),
        &chris,
        &[],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let exchange = page(&app, &chris, &format!("/exchanges/{id}")).await;
    has(
        &exchange,
        &[
            r#"<span class="ending">Resolved after 1m</span>"#,
            r#"<span class="badge resolved">"#,
        ],
    );
    for unexpected in ["data-end-ask", "Silence 1h</button>", "Ended</span>"] {
        assert!(!exchange.contains(unexpected), "{unexpected} in {exchange}");
    }
    let inbox = page(&app, &chris, "/@chris/exchanges").await;
    has(
        &inbox,
        &[
            "Earlier",
            " · <span class=\"ending\">Resolved after 1m</span>",
        ],
    );
}

#[tokio::test]
async fn an_attachment_is_loaded_from_its_revisions_url() {
    let image = json!({"name": "graph.gif", "data": STANDARD.encode(b"GIF87a the rest of a gif")});
    let mut body = alert();
    body["attachments"] = json!([image]);
    let (app, _, chris, id) = going_on(&body).await;
    let exchange = page(&app, &chris, &format!("/exchanges/{id}")).await;
    has(
        &exchange,
        &[&format!(
            r#"src="/exchanges/{id}/attachments/graph.gif?revision=1""#
        )],
    );
}
