//! How long a session from a pairing code lasts: ten minutes, however much
//! it is used, until it registers a device, and then as long as the app's.

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use redis::AsyncCommands;
use tower::ServiceExt;

use super::app_tests::{self, ttl};
use super::pairing_tests::{app, paired, register, signed_in};
use super::sessions::hashed;
use crate::app::router;
use crate::app::testing::{TestApp, request};

const A_YEAR: std::ops::RangeInclusive<i64> = 364 * 24 * 60 * 60..=365 * 24 * 60 * 60;

/// The name of the key of the session behind `token`.
fn session_key(token: &str) -> String {
    format!(
        "session:{}",
        hashed(token.strip_prefix("transom_").unwrap())
    )
}

/// Leaves the session behind `token` this long to live, as if the rest of
/// its time had passed.
async fn leave(app: &TestApp, token: &str, milliseconds: i64) {
    let key = app.app.store.key(&session_key(token));
    let mut connection = app.app.store.connection().await.unwrap();
    let () = connection.pexpire(key, milliseconds).await.unwrap();
}

/// Makes a request with the session behind `token`, and returns how many
/// seconds the session then has left.
async fn left_after_use(app: &TestApp, token: &str) -> i64 {
    let (status, _, _) = request(app, "GET", "/@sam", token, &[], "").await;
    assert_eq!(status, StatusCode::OK);
    ttl(app, &session_key(token)).await
}

#[tokio::test]
async fn use_does_not_extend_a_session_that_registered_no_device() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    let first = left_after_use(&app, &token).await;
    leave(&app, &token, 60_000).await;
    let later = left_after_use(&app, &token).await;
    assert!((590..=600).contains(&first), "{first}");
    assert!((50..=60).contains(&later), "{later}");
}

#[tokio::test]
async fn a_session_that_registered_no_device_in_time_is_over() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    left_after_use(&app, &token).await;
    leave(&app, &token, 0).await;
    assert_eq!(register(&app, &token).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn registering_a_device_gives_its_session_the_apps_lifetime() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    register(&app, &token).await;
    let registered = ttl(&app, &session_key(&token)).await;
    leave(&app, &token, 60_000).await;
    let used = left_after_use(&app, &token).await;
    assert!(A_YEAR.contains(&registered), "{registered}");
    assert!(A_YEAR.contains(&used), "{used}");
}

#[tokio::test]
async fn registering_wins_over_requests_made_at_the_same_time() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    tokio::join!(
        left_after_use(&app, &token),
        left_after_use(&app, &token),
        register(&app, &token),
        left_after_use(&app, &token),
        left_after_use(&app, &token),
    );
    let left = ttl(&app, &session_key(&token)).await;
    assert!(A_YEAR.contains(&left), "{left}");
}

#[tokio::test]
async fn an_apps_own_sign_in_lasts_a_year_without_a_device() {
    let app = app().await;
    let token = app_tests::signed_in(&app).await;
    let started = ttl(&app, &session_key(&token)).await;
    request(&app, "GET", "/@chris", &token, &[], "").await;
    leave(&app, &token, 60_000).await;
    request(&app, "GET", "/@chris", &token, &[], "").await;
    let used = ttl(&app, &session_key(&token)).await;
    assert!(A_YEAR.contains(&started), "{started}");
    assert!(A_YEAR.contains(&used), "{used}");
}

/// Whether `@sam`'s live feed, opened with `token`, closes within three
/// seconds, `during` which something else happens.
async fn feed_closes(app: &TestApp, token: &str, during: impl Future) -> bool {
    let feed = Request::get("/@sam/exchanges")
        .header("authorization", format!("Bearer {token}"))
        .header("accept", "text/event-stream")
        .body(Body::empty())
        .unwrap();
    let feed = router(app.app.clone()).oneshot(feed).await.unwrap();
    during.await;
    tokio::time::timeout(Duration::from_secs(3), feed.into_body().collect())
        .await
        .is_ok()
}

#[tokio::test]
async fn a_live_feed_closes_when_its_session_registered_no_device_in_time() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    leave(&app, &token, 500).await;
    assert!(feed_closes(&app, &token, async {}).await);
}

#[tokio::test]
async fn a_live_feed_goes_on_once_its_session_registers_a_device() {
    let app = app().await;
    let sam = signed_in(&app, "sam").await;
    let token = paired(&app, &sam).await;
    leave(&app, &token, 1000).await;
    assert!(!feed_closes(&app, &token, register(&app, &token)).await);
}
