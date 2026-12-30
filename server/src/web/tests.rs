//! The pages, as a browser asks for them.

use axum::http::StatusCode;

use crate::app::testing::{TestApp, decide, request};

const HTML: (&str, &str) = ("accept", "text/html,application/xhtml+xml");
const JSON: (&str, &str) = ("content-type", "application/json");

async fn individual(app: &TestApp, name: &str) -> String {
    let token = app.issuer.token(&ulid::Ulid::generate().to_string());
    request(app, "PUT", &format!("/@{name}"), &token, &[], "").await;
    token
}

/// `@chris`, and an exchange from `@review-bot` that `@chris` allowed.
async fn with_a_question(body: &str) -> (TestApp, String, String, String) {
    let app = TestApp::new().await;
    let bot = individual(&app, "review-bot").await;
    let chris = individual(&app, "chris").await;
    let (_, _, sent) = request(&app, "POST", "/@chris", &bot, &[JSON], body.to_owned()).await;
    let sent: serde_json::Value = serde_json::from_str(&sent).unwrap();
    decide(&app, &chris, "chris", "allow").await;
    (app, bot, chris, sent["id"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn home_is_the_inbox() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let (status, headers, _) = request(&app, "GET", "/", &chris, &[], "").await;
    assert_eq!(
        (status, headers["location"].to_str().unwrap()),
        (StatusCode::SEE_OTHER, "/@chris/exchanges")
    );
}

/// The status and `HX-Redirect` of an htmx request from the page at
/// `current`, when it is not signed in.
async fn htmx_signed_out(current: Option<&str>) -> (StatusCode, String) {
    let app = TestApp::new().await;
    let mut headers = vec![("hx-request", "true")];
    headers.extend(current.map(|url| ("hx-current-url", url)));
    let (status, headers, _) = request(&app, "GET", "/@chris/devices", "", &headers, "").await;
    (status, headers["hx-redirect"].to_str().unwrap().to_owned())
}

#[tokio::test]
async fn htmx_that_is_not_signed_in_takes_the_whole_page_to_sign_in() {
    let cases = [
        (
            Some("https://transom.example.com/@chris/exchanges?state=open"),
            "/login?next=%2F%40chris%2Fexchanges%3Fstate%3Dopen",
        ),
        (
            Some("https://transom.example.com/exchanges/1"),
            "/login?next=%2Fexchanges%2F1",
        ),
        (
            Some("https://transom.example.com/login/callback?code=c&state=s"),
            "/login?next=%2F",
        ),
        (Some("not a url"), "/login?next=%2F"),
        (None, "/login?next=%2F"),
    ];
    for (current, redirect) in cases {
        assert_eq!(
            htmx_signed_out(current).await,
            (StatusCode::UNAUTHORIZED, redirect.to_owned()),
            "{current:?}"
        );
    }
}

#[tokio::test]
async fn a_sign_in_that_failed_begins_again_from_the_start() {
    let app = TestApp::new().await;
    let cancelled = "/login/callback?error=access_denied&state=s";
    let (status, headers, _) = request(&app, "GET", cancelled, "", &[HTML], "").await;
    assert_eq!(
        (status, headers["location"].to_str().unwrap()),
        (StatusCode::SEE_OTHER, "/login?next=%2F")
    );
}

#[tokio::test]
async fn a_browser_that_is_not_signed_in_is_sent_to_sign_in() {
    let app = TestApp::new().await;
    let (status, headers, _) = request(&app, "GET", "/@chris/exchanges", "", &[HTML], "").await;
    assert_eq!(
        (status, headers["location"].to_str().unwrap()),
        (StatusCode::SEE_OTHER, "/login?next=%2F%40chris%2Fexchanges")
    );
    let (api, _, _) = request(&app, "GET", "/@chris/exchanges", "", &[], "").await;
    assert_eq!(api, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_sign_in_page_offers_each_browser_issuer() {
    let app = TestApp::new().await;
    let (status, headers, page) =
        request(&app, "GET", "/login?next=/@chris", "", &[HTML], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("No issuer is set up"), "{page}");
    assert!(
        headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("script-src 'self'")
    );
}

#[tokio::test]
async fn the_inbox_puts_what_waits_on_you_first() {
    let body = r#"{"summary": "Restart postgres?", "choices": ["Restart", "Leave it"]}"#;
    let (app, _, chris, _) = with_a_question(body).await;
    let (status, _, page) = request(&app, "GET", "/@chris/exchanges", &chris, &[HTML], "").await;
    assert_eq!(status, StatusCode::OK);
    let waiting = page.find("Waiting on you · 1").unwrap();
    let question = page.find("Restart postgres?").unwrap();
    assert!(waiting < question, "{page}");
    // The request to accept @review-bot was answered, so it is gone.
    assert!(!page.contains("wants to send you"), "{page}");
}

/// `@chris`'s inbox, with a notification from `@review-bot` that he has
/// read if `read`, and the notification's id.
async fn inbox_with_a_notification(read: bool) -> (String, String) {
    let body = r#"{"summary": "Backup finished", "body": "Took 4 minutes.\nNothing failed."}"#;
    let (app, _, chris, id) = with_a_question(body).await;
    let method = if read { "PUT" } else { "DELETE" };
    let path = format!("/exchanges/{id}/@chris");
    request(&app, method, &path, &chris, &[], "").await;
    let (_, _, page) = request(&app, "GET", "/@chris/exchanges", &chris, &[HTML], "").await;
    (page, id)
}

#[tokio::test]
async fn an_unread_row_shows_its_first_line_and_offers_to_mark_it_read() {
    let (page, id) = inbox_with_a_notification(false).await;
    for expected in [
        r#"<li class="card full unread">"#.to_owned(),
        r#"<span class="excerpt">Took 4 minutes.</span>"#.to_owned(),
        "Unread · 1".to_owned(),
        r#"aria-label="Mark read: Backup finished""#.to_owned(),
        r#"hx-post="/@chris/read""#.to_owned(),
        format!(r#"<input type="hidden" name="exchanges" value="{id}">"#),
    ] {
        assert!(page.contains(&expected), "{expected} in {page}");
    }
    assert!(!page.contains("Nothing failed."), "{page}");
}

#[tokio::test]
async fn a_problem_has_its_badge_in_the_inbox_and_on_its_page() {
    let body = r#"{"summary": "The disk is full", "disposition": "problem"}"#;
    let (app, _, chris, id) = with_a_question(body).await;
    let badge = r#"<span class="badge problem"><span class="visually-hidden">Problem: </span>"#;
    for path in ["/@chris/exchanges".to_owned(), format!("/exchanges/{id}")] {
        let (_, _, page) = request(&app, "GET", &path, &chris, &[HTML], "").await;
        assert!(page.contains(badge), "{badge} in {page}");
    }
}

#[tokio::test]
async fn an_informational_message_has_no_badge() {
    let (page, _) = inbox_with_a_notification(false).await;
    assert!(!page.contains(r#"class="badge"#), "{page}");
}

/// The excerpt an unread row of the message `body` shows, if any.
async fn excerpt_of(body: &str) -> Option<String> {
    let (app, _, chris, _) = with_a_question(body).await;
    let (_, _, page) = request(&app, "GET", "/@chris/exchanges", &chris, &[HTML], "").await;
    let start = page.find(r#"<span class="excerpt">"#)? + r#"<span class="excerpt">"#.len();
    let end = start + page[start..].find("</span>").unwrap();
    Some(page[start..end].to_owned())
}

#[tokio::test]
async fn an_excerpt_is_the_first_line_under_a_summary() {
    let long = "word ".repeat(30);
    let excerpts = [
        excerpt_of(r#"{"body": "Took 4 minutes.\nNothing failed."}"#).await,
        excerpt_of(&format!(r#"{{"summary": "Backup", "body": "\n{long}"}}"#)).await,
    ];
    let clipped = format!("{}…", &long[..120]);
    assert_eq!(excerpts, [None, Some(clipped)]);
}

#[tokio::test]
async fn a_read_row_is_quiet_with_nothing_to_mark() {
    let (page, _) = inbox_with_a_notification(true).await;
    for expected in [
        r#"<li class="card read">"#,
        "Earlier",
        "You're all caught up.",
    ] {
        assert!(page.contains(expected), "{expected} in {page}");
    }
    for unexpected in ["Took 4 minutes.", "Mark read", "Mark all read"] {
        assert!(!page.contains(unexpected), "{unexpected} in {page}");
    }
}

#[tokio::test]
async fn an_empty_inbox_says_so() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    let (_, _, page) = request(&app, "GET", "/@chris/exchanges", &chris, &[HTML], "").await;
    assert!(page.contains("Nothing here yet"), "{page}");
}

#[tokio::test]
async fn a_question_page_offers_its_choices_and_a_text_box() {
    let body = r#"{"summary": "Restart postgres?", "body": "The disk is at **94%**.",
        "choices": [{"label": "Restart", "id": "restart", "description": "About *30 seconds* down."}, "Leave it"],
        "prompt": "Why not?", "link": [{"href": "https://grafana/d", "rel": "related"}, "https://runbooks/disk",
        {"href": "https://ci/run/7", "rel": "related", "title": "View run"}]}"#;
    let (app, _, chris, id) = with_a_question(body).await;
    let (status, _, page) = request(
        &app,
        "GET",
        &format!("/exchanges/{id}"),
        &chris,
        &[HTML],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for expected in [
        "<strong>94%</strong>",
        r#"name="choice" value="restart">Restart</button>"#,
        "<em>30 seconds</em>",
        "Why not?",
        ">related: https://grafana/d</a>",
        ">https://runbooks/disk</a>",
        ">View run</a>",
        "hx-put=\"/exchanges/",
    ] {
        assert!(page.contains(expected), "{expected} in {page}");
    }
}

#[tokio::test]
async fn reply_sends_text_alone_and_stays_quiet_beside_choices() {
    for (body, reply) in [
        (
            r#"{"summary": "Restart postgres?", "choices": ["Restart"]}"#,
            r#"<button type="submit" class="quiet" data-needs-text disabled>Reply</button>"#,
        ),
        (
            r#"{"summary": "Why did it fail?", "prompt": ""}"#,
            r#"<button type="submit" class="primary" data-needs-text disabled>Reply</button>"#,
        ),
    ] {
        let (app, _, chris, id) = with_a_question(body).await;
        let (_, _, page) = request(
            &app,
            "GET",
            &format!("/exchanges/{id}"),
            &chris,
            &[HTML],
            "",
        )
        .await;
        assert!(page.contains(reply), "{reply} in {page}");
    }
}

#[tokio::test]
async fn a_question_with_choices_takes_text_with_no_choice() {
    let body = r#"{"summary": "Restart postgres?", "choices": ["Restart", "Leave it"]}"#;
    let (app, bot, chris, id) = with_a_question(body).await;
    let form = ("content-type", "application/x-www-form-urlencoded");
    let (status, _, _) = request(
        &app,
        "PUT",
        &format!("/exchanges/{id}/reply"),
        &chris,
        &[form, ("hx-request", "true")],
        "text=Not+until+the+backup+finishes",
    )
    .await;
    assert!(status.is_success(), "{status}");
    let (_, _, page) = request(&app, "GET", &format!("/exchanges/{id}"), &bot, &[HTML], "").await;
    assert!(
        page.contains("<p>Not until the backup finishes</p>"),
        "{page}"
    );
    assert!(!page.contains(r#"class="chosen""#), "{page}");
}

/// A reply as a page's form sends it.
async fn reply_from_a_page(
    app: &TestApp,
    token: &str,
    id: &str,
    form: &str,
) -> (StatusCode, serde_json::Value) {
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("hx-request", "true"),
    ];
    let path = format!("/exchanges/{id}/reply");
    let (status, _, body) = request(app, "PUT", &path, token, &headers, form.to_owned()).await;
    (status, serde_json::from_str(&body).unwrap())
}

/// transom.js reads who answered first from the refusal, to say whose
/// answer was used in place of the person's own.
#[tokio::test]
async fn a_page_whose_reply_came_second_is_told_who_answered_first() {
    let body = r#"{"summary": "Restart postgres?", "choices": ["Restart", "Leave it"]}"#;
    let (app, _, chris, id) = with_a_question(body).await;
    reply_from_a_page(&app, &chris, &id, "choice=Restart&text=").await;
    let (status, refusal) = reply_from_a_page(&app, &chris, &id, "choice=Leave+it&text=").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal["reply"]["by"], "@chris");
    assert!(refusal["reply"]["by_name"].is_null(), "{refusal}");
}

#[tokio::test]
async fn a_replied_question_shows_the_reply_by_its_choices_label() {
    let body = r#"{"summary": "Restart postgres?", "choices": [{"label": "Restart now", "id": "restart"}]}"#;
    let (app, bot, chris, id) = with_a_question(body).await;
    request(
        &app,
        "PUT",
        &format!("/exchanges/{id}/reply"),
        &chris,
        &[JSON],
        r#"{"choice": "restart", "text": "after 5pm"}"#,
    )
    .await;
    let (_, _, page) = request(&app, "GET", &format!("/exchanges/{id}"), &bot, &[HTML], "").await;
    assert!(page.contains("@chris replied"), "{page}");
    assert!(
        page.contains(r#"<p class="chosen">Restart now</p>"#),
        "{page}"
    );
    assert!(page.contains("after 5pm"), "{page}");
    assert!(!page.contains("Withdraw"), "{page}");
}

#[tokio::test]
async fn the_sender_can_withdraw_an_open_question() {
    let body = r#"{"body": "A very long first line that keeps going well past the eighty characters a title may have before it is cut"}"#;
    let (app, bot, _, id) = with_a_question(body).await;
    let (_, _, page) = request(&app, "GET", &format!("/exchanges/{id}"), &bot, &[HTML], "").await;
    assert!(page.contains("Withdraw"), "{page}");
    assert!(page.contains("eighty characters a title …"), "{page}");
}

#[tokio::test]
async fn a_groups_members_page_lists_them_and_invites() {
    let app = TestApp::new().await;
    let chris = individual(&app, "chris").await;
    request(&app, "PUT", "/@household", &chris, &[], "").await;
    let (status, _, page) = request(&app, "GET", "/@household/members", &chris, &[HTML], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        page.contains("@chris") && page.contains("data-invite=\"/@household/members/@\""),
        "{page}"
    );
}

#[tokio::test]
async fn serves_its_static_files() {
    let app = TestApp::new().await;
    for (file, content_type) in [
        ("htmx-2.0.11.min.js", "text/javascript"),
        ("htmx-ext-sse-2.2.4.min.js", "text/javascript"),
        ("transom.js", "text/javascript"),
        ("notifications.js", "text/javascript"),
        ("ongoing.js", "text/javascript"),
        ("writing.js", "text/javascript"),
        ("transom.css", "text/css"),
        ("transom.svg", "image/svg+xml"),
        ("transom.webmanifest", "application/manifest+json"),
    ] {
        let (status, headers, _) =
            request(&app, "GET", &format!("/static/{file}"), "", &[], "").await;
        assert_eq!(
            (status, headers["content-type"].to_str().unwrap()),
            (StatusCode::OK, content_type),
            "{file}"
        );
    }
    let (missing, _, _) = request(&app, "GET", "/static/nothing.js", "", &[], "").await;
    assert_eq!(missing, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn serves_its_service_worker_from_the_root() {
    let app = TestApp::new().await;
    let (status, headers, script) = request(&app, "GET", "/sw.js", "", &[], "").await;
    assert_eq!(
        (status, headers["content-type"].to_str().unwrap()),
        (StatusCode::OK, "text/javascript")
    );
    assert!(script.contains("showNotification"));
}

#[tokio::test]
async fn the_bar_offers_notifications_for_the_person_reading() {
    let (app, _, chris, _) = with_a_question(r#"{"summary": "hello"}"#).await;
    let (_, _, page) = request(&app, "GET", "/@chris/exchanges", &chris, &[HTML], "").await;
    assert!(page.contains(r#"data-devices="/@chris/devices""#), "{page}");
}

#[tokio::test]
async fn htmx_gets_html_without_asking_for_it_by_accept() {
    let body = r#"{"summary": "Restart postgres?", "choices": ["Restart"]}"#;
    let (app, _, chris, id) = with_a_question(body).await;
    let (_, _, part) = request(
        &app,
        "GET",
        &format!("/exchanges/{id}"),
        &chris,
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert!(part.contains(r#"<article id="exchange""#), "{part}");
}
