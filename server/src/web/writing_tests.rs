//! The New message page, and the ways to it from the inbox and from an
//! exchange with someone the viewer can write to.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::app::testing::{TestApp, decide, individual, request};
use crate::identities::dimensions::testing::png;

const HTML: (&str, &str) = ("accept", "text/html,application/xhtml+xml");
const JSON: (&str, &str) = ("content-type", "application/json");
const FORM: (&str, &str) = ("content-type", "application/x-www-form-urlencoded");

async fn page(app: &TestApp, path: &str, token: &str) -> String {
    let (status, _, page) = request(app, "GET", path, token, &[HTML], "").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    page
}

/// `@chris`, who allowed `@review-bot`, and `@dana`, whom no one allowed.
struct Three {
    app: TestApp,
    chris: String,
    bot: String,
    dana: String,
    /// The exchange that `@review-bot` sent `@chris`.
    received: String,
}

/// Sends `message` to `to` as `token`, and returns the exchange's path.
async fn sent(app: &TestApp, token: &str, to: &str, message: Value) -> String {
    let path = format!("/{to}");
    let (_, headers, _) = request(app, "POST", &path, token, &[JSON], message.to_string()).await;
    headers["location"].to_str().unwrap().to_owned()
}

async fn three() -> Three {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let bot = individual(&app, "review-bot").await;
    let dana = individual(&app, "dana").await;
    let received = sent(&app, &bot, "@chris", json!({ "summary": "Done" })).await;
    decide(&app, &chris, "chris", "allow").await;
    Three {
        app,
        chris,
        bot,
        dana,
        received,
    }
}

#[tokio::test]
async fn the_page_lists_whom_the_viewer_can_write_to() {
    let Three {
        app, chris, bot, ..
    } = three().await;
    let named = r#"{"display_name": "Review bot"}"#;
    request(&app, "PATCH", "/@review-bot", &bot, &[JSON], named).await;
    request(&app, "PUT", "/@review-bot/picture", &bot, &[], png(64, 64)).await;
    let page = page(&app, "/new", &chris).await;
    for expected in [
        r#"<a href="/new?to=@review-bot" data-name="review-bot">"#,
        r#"<img class="avatar" src="/@review-bot/picture?v="#,
        r#"Review bot <span class="handle">(@review-bot)</span>"#,
        r#"<input id="to" name="to" value="""#,
    ] {
        assert!(page.contains(expected), "{expected} in {page}");
    }
    assert!(!page.contains("dana"), "{page}");
}

#[tokio::test]
async fn a_link_to_the_page_can_name_whom_to_write_to() {
    let Three { app, chris, .. } = three().await;
    let cases = [
        ("/new?to=@review-bot", "@review-bot"),
        ("/new?to=dana", "@dana"),
        ("/new?to=%22%3E%3Cb%3E", "@&#34;&#62;&#60;b&#62;"),
        ("/new?to=", ""),
        ("/new?to=@", ""),
    ];
    for (path, to) in cases {
        let page = page(&app, path, &chris).await;
        let field = format!(r#"name="to" value="{to}""#);
        assert!(page.contains(&field), "{path}: {field} in {page}");
    }
}

#[tokio::test]
async fn whoever_is_signed_out_signs_in_and_comes_back_to_the_same_message() {
    let app = TestApp::new().await;
    let (status, headers, _) = request(&app, "GET", "/new?to=@dana", "", &[HTML], "").await;
    assert_eq!(
        (status, headers["location"].to_str().unwrap()),
        (StatusCode::SEE_OTHER, "/login?next=%2Fnew%3Fto%3D%40dana")
    );
}

/// The form's fields as the page sends them to a name: an empty `prompt`
/// asks, and no `prompt` tells.
#[tokio::test]
async fn the_forms_fields_ask_or_tell() {
    let Three { app, chris, .. } = three().await;
    let mut questions = Vec::new();
    for form in ["body=What+changed%3F&prompt=", "body=Thanks"] {
        let headers = [FORM, ("hx-request", "true")];
        let (_, _, sent) = request(&app, "POST", "/@review-bot", &chris, &headers, form).await;
        let sent: Value = serde_json::from_str(&sent).unwrap();
        questions.push((sent["message"]["body"].clone(), sent["question"].clone()));
    }
    assert_eq!(
        questions,
        [
            (json!("What changed?"), json!(true)),
            (json!("Thanks"), json!(false))
        ]
    );
}

#[tokio::test]
async fn the_inbox_opens_a_new_message() {
    let Three { app, chris, .. } = three().await;
    request(&app, "PUT", "/@home", &chris, &[], "").await;
    let own = page(&app, "/@chris/exchanges", &chris).await;
    let group = page(&app, "/@home/exchanges", &chris).await;
    let link = |to: &str| format!(r#"href="/new{to}">New message</a>"#);
    assert!(own.contains(&link("")), "{own}");
    assert!(group.contains(&link("?to=@home")), "{group}");
}

#[tokio::test]
async fn an_exchange_opens_a_new_message_to_its_other_party() {
    let Three {
        app,
        chris,
        bot,
        received,
        ..
    } = three().await;
    let to_bot = page(&app, &received, &chris).await;
    let to_chris = page(&app, &received, &bot).await;
    let link =
        r#"href="/new?to=@review-bot" aria-label="New message to @review-bot">New message</a>"#;
    assert!(to_bot.contains(link), "{to_bot}");
    assert!(to_chris.contains(r#"href="/new?to=@chris""#), "{to_chris}");
}

#[tokio::test]
async fn an_exchange_with_someone_the_viewer_cannot_write_to_opens_none() {
    let Three {
        app, chris, dana, ..
    } = three().await;
    let held = sent(&app, &dana, "@chris", json!({ "summary": "Hello" })).await;
    let request_path = held_request(&app, &chris).await;
    for path in [&held, &request_path] {
        let page = page(&app, path, &chris).await;
        assert!(!page.contains("New message"), "{path}: {page}");
    }
}

#[tokio::test]
async fn an_exchange_from_one_that_only_sends_opens_none() {
    let Three {
        app,
        chris,
        bot,
        received,
        ..
    } = three().await;
    let only_sends = r#"{"replies": false}"#;
    request(&app, "PATCH", "/@review-bot", &bot, &[JSON], only_sends).await;
    let exchange = page(&app, &received, &chris).await;
    let new = page(&app, "/new", &chris).await;
    assert!(!exchange.contains("New message"), "{exchange}");
    assert!(!new.contains("review-bot"), "{new}");
}

/// The path of the one request that `@transom` has open with `@chris`.
async fn held_request(app: &TestApp, chris: &str) -> String {
    let path = "/@chris/exchanges?state=open&question=true";
    let (_, _, listed) = request(app, "GET", path, chris, &[], "").await;
    let listed: Value = serde_json::from_str(&listed).unwrap();
    format!(
        "/exchanges/{}",
        listed["exchanges"][0]["id"].as_str().unwrap()
    )
}

#[tokio::test]
async fn a_held_message_says_to_its_sender_what_it_waits_for() {
    let Three {
        app, chris, dana, ..
    } = three().await;
    let held = sent(&app, &chris, "@dana", json!({ "body": "Lunch?" })).await;
    let waits = "Your message waits until @dana allows you.";
    let sender = page(&app, &held, &chris).await;
    let recipient = page(&app, &held, &dana).await;
    assert!(sender.contains(waits), "{sender}");
    assert!(!recipient.contains(waits), "{recipient}");
    decide(&app, &dana, "dana", "allow").await;
    let allowed = page(&app, &held, &chris).await;
    assert!(!allowed.contains(waits), "{allowed}");
}

/// A page left open belongs to whoever opened it, and someone else may
/// have signed in since.
#[tokio::test]
async fn a_message_from_a_page_that_someone_else_opened_is_refused() {
    let Three { app, chris, .. } = three().await;
    let send = async |writer: &str| {
        let headers = [FORM, ("hx-request", "true"), ("transom-from", writer)];
        let (status, _, answer) =
            request(&app, "POST", "/@review-bot", &chris, &headers, "body=Hi").await;
        (
            status,
            serde_json::from_str::<Value>(&answer).unwrap()["error"].clone(),
        )
    };
    let refusal = |writer: &str| {
        json!(format!(
            "this message was written as {writer}, and you are signed in as @chris now"
        ))
    };
    for writer in ["@dana", "@nobody", "@"] {
        assert_eq!(send(writer).await, (StatusCode::CONFLICT, refusal(writer)));
    }
    assert_eq!(send("@chris").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn a_page_opened_before_a_rename_still_sends() {
    let Three { app, chris, .. } = three().await;
    let renamed = r#"{"name": "christine"}"#;
    request(&app, "PATCH", "/@chris", &chris, &[JSON], renamed).await;
    let headers = [FORM, ("hx-request", "true"), ("transom-from", "@chris")];
    let (status, _, _) = request(&app, "POST", "/@review-bot", &chris, &headers, "body=Hi").await;
    assert_eq!(status, StatusCode::CREATED);
}
