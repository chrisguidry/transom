//! Pairing a device that has no browser: from the button on the devices
//! page, through the issuer, to the code the page shows and the session
//! the device trades it for.

use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use redis::AsyncCommands;

use super::app_tests::{redeem, ttl};
use super::browser_tests::{age, browser_app, query, session, set_cookie, sign_in};
use super::sessions::hashed;
use super::test_issuer::TestIssuer;
use super::{Issuer, Issuers};
use crate::app::App;
use crate::app::testing::{TestApp, request};
use crate::logs::testing::Captured;
use crate::metrics::testing::scrape;
use crate::settings::IssuerSettings;
use crate::web::qr::testing::scanned;

const HTML: (&str, &str) = ("accept", "text/html,application/xhtml+xml");
const HTMX: (&str, &str) = ("hx-request", "true");

/// transom at an https URL, as pairing needs it.
pub(super) async fn app() -> TestApp {
    browser_app(None, Some("https://transom.example.com")).await
}

/// Signs a browser in as `@{name}`, and returns its session cookie.
pub(super) async fn signed_in(app: &TestApp, name: &str) -> String {
    let cookie = sign_in(app, &format!("{name}-subject"), name).await;
    request(app, "GET", "/", "", &[("cookie", &session(&cookie))], "").await;
    cookie
}

/// The devices page of `@sam`, as the browser with `cookie` sees it.
async fn devices_page(app: &TestApp, cookie: &str) -> String {
    let headers = [HTML, ("cookie", &session(cookie))];
    request(app, "GET", "/@sam/devices", "", &headers, "")
        .await
        .2
}

/// Presses "Pair a device" on `@sam`'s devices page, in the browser with
/// `cookie`.
async fn press(app: &TestApp, cookie: &str) -> (StatusCode, HeaderMap) {
    let headers = [HTMX, ("cookie", &session(cookie))];
    let (status, headers, _) = request(app, "POST", "/@sam/devices", "", &headers, "").await;
    (status, headers)
}

/// Comes back from the issuer to `app`, in the browser that `pressed`
/// sent there, signed in as `subject`.
async fn come_back(
    app: &TestApp,
    pressed: &HeaderMap,
    subject: &str,
) -> (StatusCode, HeaderMap, String) {
    let location = pressed["hx-redirect"].to_str().unwrap();
    let (state, nonce) = (query(location, "state"), query(location, "nonce"));
    let login = set_cookie(pressed, "__Host-transom-login").unwrap();
    let path = format!("/login/callback?code={subject}%7Csam%7C{nonce}&state={state}");
    let cookie = format!("__Host-transom-login={login}");
    request(app, "GET", &path, "", &[HTML, ("cookie", &cookie)], "").await
}

/// Presses the button and signs in again as `@sam`, and returns the
/// answer that shows the code.
async fn shown(app: &TestApp, cookie: &str) -> (HeaderMap, String) {
    let (_, pressed) = press(app, cookie).await;
    let (status, headers, page) = come_back(app, &pressed, "sam-subject").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    (headers, page)
}

/// The code and the verifier in the text a device scans, which holds
/// nothing else but the server.
fn read(text: &str) -> (String, String) {
    let (code, verifier) = text
        .strip_prefix("transom-pair:1?server=https%3A%2F%2Ftransom.example.com&code=")
        .and_then(|rest| rest.split_once("&verifier="))
        .unwrap();
    (code.to_owned(), verifier.to_owned())
}

/// Pairs a device with `@sam`, and returns its session's token.
pub(super) async fn paired(app: &TestApp, cookie: &str) -> String {
    let (_, page) = shown(app, cookie).await;
    let (code, verifier) = read(&scanned(&page));
    let (_, body) = redeem(app, &code, &verifier).await;
    body["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_devices_page_offers_to_pair_a_device() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let page = devices_page(&app, &sam).await;
    assert!(page.contains(r#"hx-post="/@sam/devices""#), "{page}");
}

/// transom like [`app`], which also trusts an issuer that comes before
/// the test issuer by name.
async fn app_with_another_issuer_first() -> TestApp {
    let app = app().await;
    let first = IssuerSettings {
        name: "another".to_owned(),
        ..TestIssuer::start().await.browser_settings(None)
    };
    let issuers = [first, app.issuer.browser_settings(None)]
        .map(|settings| Issuer::new(settings).unwrap())
        .into();
    let prefix = app.app.store.key("");
    let store = crate::store::testing::prefixed(&test_redis::url(), prefix.trim_end_matches(':'));
    let two = App::new(store, Issuers::of(issuers)).reached_at(app.app.public_url.clone());
    TestApp {
        app: Arc::new(two),
        issuer: app.issuer,
    }
}

#[tokio::test]
async fn pressing_the_button_goes_to_the_sessions_own_issuer() {
    let app = app_with_another_issuer_first().await;
    let sam = signed_in(&app, "sam").await;
    let (status, headers) = press(&app, &sam).await;
    let location = headers["hx-redirect"].to_str().unwrap();
    assert_eq!(status, StatusCode::OK);
    assert!(
        location.starts_with(&format!("{}/authorize?", app.issuer.url)),
        "{location}"
    );
}

/// Registers a device of `@sam`'s with the session behind `token`.
pub(super) async fn register(app: &TestApp, token: &str) -> StatusCode {
    let device = r#"{"name": "A device", "wake": {"connection": true}}"#;
    let json = [("content-type", "application/json")];
    let path = "/@sam/devices/a-device";
    request(app, "PUT", path, token, &json, device).await.0
}

#[tokio::test]
async fn a_device_trades_the_code_for_a_session_as_the_person() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    assert_eq!(register(&app, &token).await, StatusCode::CREATED);
}

#[tokio::test]
async fn forgetting_the_device_ends_its_session() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    register(&app, &token).await;
    let browser = [HTMX, ("cookie", &session(&sam))];
    request(&app, "DELETE", "/@sam/devices/a-device", "", &browser, "").await;
    let (status, _, _) = request(&app, "GET", "/@sam", &token, &[], "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_code_holds_the_server_a_code_and_a_verifier() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (_, page) = shown(&app, &sam).await;
    let text = scanned(&page);
    let (code, verifier) = read(&text);
    assert_eq!((code.len(), verifier.len()), (43, 43), "{text}");
}

#[tokio::test]
async fn the_page_says_who_a_scan_signs_in_as() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (_, page) = shown(&app, &sam).await;
    assert!(
        page.contains("Whoever scans this code signs in as <strong>@sam</strong>"),
        "{page}"
    );
}

#[tokio::test]
async fn no_cache_keeps_the_page() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (headers, _) = shown(&app, &sam).await;
    assert_eq!(headers["cache-control"], "no-store");
}

#[tokio::test]
async fn the_code_and_verifier_are_only_in_the_page() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let logs = Captured::start();
    let (headers, page) = shown(&app, &sam).await;
    let (code, verifier) = read(&scanned(&page));
    redeem(&app, &code, &verifier).await;
    let elsewhere = format!("{headers:?}{}{}", logs.all(), scrape(&app).await);
    let text_of_page = page.contains(&code) || page.contains(&verifier);
    assert!(!elsewhere.contains(&code) && !elsewhere.contains(&verifier));
    assert!(!text_of_page, "{page}");
}

#[tokio::test]
async fn a_code_pairs_one_device() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (_, page) = shown(&app, &sam).await;
    let (code, verifier) = read(&scanned(&page));
    let (first, _) = redeem(&app, &code, &verifier).await;
    let (second, _) = redeem(&app, &code, &verifier).await;
    assert_eq!((first, second), (StatusCode::OK, StatusCode::BAD_REQUEST));
}

#[tokio::test]
async fn a_code_lasts_five_minutes() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (_, page) = shown(&app, &sam).await;
    let (code, _) = read(&scanned(&page));
    let left = ttl(&app, &format!("app-code:{}", hashed(&code))).await;
    assert!((295..=300).contains(&left), "{left}");
}

#[tokio::test]
async fn an_expired_code_pairs_nothing() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (_, page) = shown(&app, &sam).await;
    let (code, verifier) = read(&scanned(&page));
    let key = app.app.store.key(&format!("app-code:{}", hashed(&code)));
    let mut connection = app.app.store.connection().await.unwrap();
    let () = connection.expire(key, 0).await.unwrap();
    let (status, _) = redeem(&app, &code, &verifier).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn signing_in_again_as_someone_else_shows_no_code() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (_, pressed) = press(&app, &sam).await;
    let (status, _, page) = come_back(&app, &pressed, "alex-subject").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!page.contains("<svg class=\"qr\""), "{page}");
}

#[tokio::test]
async fn the_same_subject_of_another_issuer_shows_no_code() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (_, pressed) = press(&app, &sam).await;
    let other = TestIssuer::start().await;
    let prefix = app.app.store.key("");
    let store = crate::store::testing::prefixed(&test_redis::url(), prefix.trim_end_matches(':'));
    let issuers = Issuers::of(vec![Issuer::new(other.browser_settings(None)).unwrap()]);
    let replica = TestApp {
        app: Arc::new(App::new(store, issuers)),
        issuer: Arc::new(other),
    };
    let (status, _, _) = come_back(&replica, &pressed, "sam-subject").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn no_one_pairs_a_device_from_another_persons_page() {
    let app = app().await;
    signed_in(&app, "sam").await;
    let alex = signed_in(&app, "alex").await;
    let (status, headers) = press(&app, &alex).await;
    assert_eq!(
        (status, headers.contains_key("hx-redirect")),
        (StatusCode::FORBIDDEN, false)
    );
}

#[tokio::test]
async fn a_former_name_begins_no_pairing() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let cookie = session(&sam);
    let headers = [
        HTMX,
        ("cookie", cookie.as_str()),
        ("content-type", "application/json"),
    ];
    let rename = r#"{"name": "samantha"}"#;
    request(&app, "PATCH", "/@sam", "", &headers, rename).await;
    let (status, headers) = press(&app, &sam).await;
    assert_eq!(
        (status, headers["location"].to_str().unwrap()),
        (StatusCode::PERMANENT_REDIRECT, "/@samantha")
    );
}

#[tokio::test]
async fn another_site_cannot_begin_a_pairing() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let cookie = session(&sam);
    let headers = [("cookie", cookie.as_str())];
    let (status, _, _) = request(&app, "POST", "/@sam/devices", "", &headers, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn pairing_leaves_the_browser_its_session() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let (headers, _) = shown(&app, &sam).await;
    let cookie = session(&sam);
    let cookie = [("cookie", cookie.as_str())];
    let (status, _, _) = request(&app, "GET", "/@sam", "", &cookie, "").await;
    assert_eq!(
        (status, set_cookie(&headers, "__Host-Http-transom")),
        (StatusCode::OK, None)
    );
}

#[tokio::test]
async fn the_browser_and_the_device_each_refresh_a_session_of_their_own() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    let cookie = session(&sam);
    let mut statuses = Vec::new();
    for _ in 0..2 {
        age(&app, &sam).await;
        age(&app, token.strip_prefix("transom_").unwrap()).await;
        let browser = [("cookie", cookie.as_str())];
        statuses.push(request(&app, "GET", "/@sam", "", &browser, "").await.0);
        statuses.push(request(&app, "GET", "/@sam", &token, &[], "").await.0);
    }
    assert_eq!(statuses, [StatusCode::OK; 4]);
    assert_eq!(app.issuer.refreshes(), 4);
}

/// transom without an https URL that a device could be given: none at
/// all, and one over http.
async fn unreachable() -> [TestApp; 2] {
    [
        browser_app(None, None).await,
        browser_app(None, Some("http://transom.example.com")).await,
    ]
}

#[tokio::test]
async fn without_an_https_url_the_devices_page_says_why_it_pairs_nothing() {
    for app in unreachable().await {
        let sam = signed_in(&app, "sam").await;
        let page = devices_page(&app, &sam).await;
        assert!(
            page.contains("<code>public_url</code>") && !page.contains("hx-post=\"/@sam/devices\""),
            "{page}"
        );
    }
}

#[tokio::test]
async fn without_an_https_url_no_pairing_begins() {
    for app in unreachable().await {
        let sam = signed_in(&app, "sam").await;
        let (status, _) = press(&app, &sam).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }
}
