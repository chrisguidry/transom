//! How the inbox and the exchange page show someone's answer to what the
//! viewer asked.

use jiff::Timestamp;
use serde_json::{Value, json};

use super::inbox::{Inbox, inbox};
use crate::app::testing::{TestApp, decide, request};

fn now() -> Timestamp {
    "2026-11-05T12:00:00Z".parse().unwrap()
}

/// What `@chris` asked `@claude` at ten, answered in Markdown at 11:30 and
/// not read, with `changes` laid over it.
fn answered(id: &str, changes: &Value) -> Value {
    let mut exchange = json!({
        "id": id, "state": "replied", "question": true,
        "from": "@chris", "to": "@claude", "to_name": "Claude",
        "created": "2026-11-05T10:00:00Z", "read": false, "waiting": false,
        "message": { "summary": "What changed?", "key": "nightly", "urgency": "normal" },
        "reply": {
            "by": "@claude", "by_name": "Claude", "by_picture": "/@claude/picture?v=1",
            "at": "2026-11-05T11:30:00Z", "text": "**Two** releases\n\n- one\n- two",
        },
    });
    for (field, value) in changes.as_object().unwrap() {
        exchange[field] = value.clone();
    }
    exchange
}

fn of(exchanges: &[Value]) -> Inbox {
    inbox(exchanges, "@chris", now())
}

#[test]
fn an_unread_answer_is_titled_by_who_answered_and_what() {
    let inbox = of(&[answered("1", &json!({}))]);
    let row = &inbox.unread[0];
    assert_eq!(
        (
            row.title.as_str(),
            row.excerpt.as_str(),
            row.meta.as_str(),
            row.when.relative.as_str(),
            row.pictured.picture.as_deref(),
            row.badge.is_none(),
        ),
        (
            "Claude answered: Two releases",
            "What changed?",
            "To Claude",
            "30m",
            Some("/@claude/picture?v=1"),
            true,
        )
    );
}

#[test]
fn a_read_answer_is_an_earlier_message() {
    let inbox = of(&[answered("1", &json!({ "read": true }))]);
    let row = &inbox.earlier[0];
    assert_eq!(
        (row.title.as_str(), row.meta.as_str()),
        ("What changed?", "To Claude · Claude answered: Two releases")
    );
}

#[test]
fn each_unread_answer_has_a_row_whatever_its_key() {
    let inbox = of(&[answered("1", &json!({})), answered("2", &json!({}))]);
    assert_eq!(inbox.unread_ids(), ["1", "2"]);
}

#[test]
fn an_answer_moves_its_exchange_up() {
    let newer = answered(
        "newer",
        &json!({ "from": "@claude", "to": "@chris", "created": "2026-11-05T11:00:00Z", "reply": null }),
    );
    let inbox = of(&[newer, answered("answered", &json!({}))]);
    assert_eq!(inbox.unread_ids(), ["answered", "newer"]);
}

#[test]
fn an_answered_situation_keeps_its_title_and_is_unread() {
    let going_on = json!({
        "ongoing": true, "state": "open", "revision": 1,
        "started": "2026-11-05T10:00:00Z", "updated": "2026-11-05T10:00:00Z",
    });
    let inbox = of(&[answered("1", &going_on)]);
    let row = &inbox.ongoing[0];
    assert_eq!(
        (
            row.title.as_str(),
            row.meta.as_str(),
            inbox.unread_ongoing_ids()
        ),
        (
            "What changed?",
            "To Claude · Claude answered: Two releases",
            vec!["1"]
        )
    );
}

#[test]
fn a_long_answer_is_cut() {
    let reply = json!({ "by": "@claude", "at": "2026-11-05T11:30:00Z", "text": "a".repeat(200) });
    let inbox = of(&[answered("1", &json!({ "reply": reply }))]);
    let title = format!("@claude answered: {}…", "a".repeat(120));
    assert_eq!(inbox.unread[0].title, title);
}

/// `@chris`'s page of an exchange that `@review-bot` answered with `text`,
/// and `@review-bot`'s own page of it.
async fn pages(text: &str) -> (String, String) {
    let app = TestApp::new().await;
    let json = ("content-type", "application/json");
    let html = ("accept", "text/html");
    let chris = app.issuer.token("chris");
    let bot = app.issuer.token("review-bot");
    for (path, token) in [("/@chris", &chris), ("/@review-bot", &bot)] {
        request(&app, "PUT", path, token, &[], "").await;
    }
    let asked = json!({ "summary": "What changed?", "prompt": "" }).to_string();
    let (_, _, sent) = request(&app, "POST", "/@review-bot", &chris, &[json], asked).await;
    let sent: Value = serde_json::from_str(&sent).unwrap();
    decide(&app, &bot, "review-bot", "allow").await;
    let path = format!("/exchanges/{}", sent["id"].as_str().unwrap());
    let reply = json!({ "text": text }).to_string();
    request(&app, "PUT", &format!("{path}/reply"), &bot, &[json], reply).await;
    let (_, _, sent_page) = request(&app, "GET", &path, &chris, &[html], "").await;
    let (_, _, received_page) = request(&app, "GET", &path, &bot, &[html], "").await;
    (sent_page, received_page)
}

#[tokio::test]
async fn a_reply_is_markdown_that_keeps_its_line_breaks() {
    let (page, _) = pages("**Two** releases\nand <b>one</b> [fix](javascript:x)").await;
    let shown = "<p><strong>Two</strong> releases<br />\nand &lt;b&gt;one&lt;/b&gt; fix</p>";
    assert!(page.contains(shown), "{page}");
}

#[tokio::test]
async fn the_askers_page_reads_the_answer_once_it_is_seen() {
    let (sent, received) = pages("Nothing.").await;
    let reads = [&sent, &received].map(|page| {
        (
            page.contains("data-saw-answer=\"/exchanges/"),
            page.contains("hx-trigger=\"load\""),
        )
    });
    assert_eq!(reads, [(true, false), (false, true)]);
}
