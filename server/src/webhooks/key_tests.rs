//! The signing key follows Redis: servers sign with, and the JWKS publishes,
//! the key Redis holds when they use it.

use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::tests::{Receiver, jwks, now, queue, verify};
use crate::app::testing::{TestApp, request};

#[tokio::test]
async fn every_server_on_one_redis_publishes_and_signs_with_the_same_keys() {
    let app = TestApp::new().await;
    let first = jwks(&app).await;
    let other = crate::app::App::new(
        crate::store::Store::new(
            redis::Client::open(test_redis::url()).unwrap(),
            app.app.store.key("").trim_end_matches(':').to_owned(),
        ),
        crate::signin::Issuers::of(vec![]),
    );
    assert_eq!(first, other.webhooks.jwks(&other).await.unwrap());
    let signer = other.webhooks.signer(&other).await.unwrap();
    assert_eq!(first[0]["kid"], signer.kid);
}

#[tokio::test]
async fn a_server_signs_with_whatever_key_redis_holds_now() {
    let app = TestApp::new().await;
    let before = app.app.webhooks.signer(&app.app).await.unwrap().kid.clone();
    let replacement = STANDARD.encode(super::P384Key::generate());
    store(&app, "signing-key-p384", &replacement).await;
    let after = app.app.webhooks.signer(&app.app).await.unwrap().kid.clone();
    assert_ne!(before, after);
    assert_eq!(jwks(&app).await[0]["kid"], after);
}

#[tokio::test]
async fn a_server_signs_with_a_key_redis_lost_and_another_server_regenerated() {
    let app = TestApp::new().await;
    let receiver = Receiver::start().await;
    let stale = app.app.webhooks.signer(&app.app).await.unwrap().kid.clone();
    let mut connection = app.app.store.connection().await.unwrap();
    redis::cmd("DEL")
        .arg(app.app.store.key("signing-key-p384"))
        .query_async::<()>(&mut connection)
        .await
        .unwrap();
    app.replica()
        .app
        .webhooks
        .signer(&app.replica().app)
        .await
        .unwrap();
    queue(&app, &receiver.url, "{}", now()).await;
    super::deliver_due(&app.app, now()).await.unwrap();
    let posts = receiver.received.lock().unwrap().clone();
    let (headers, body) = &posts[0];
    assert!(
        !headers["signature-input"]
            .to_str()
            .unwrap()
            .contains(&stale)
    );
    verify(&app, &receiver.url, headers, body).await;
}

/// Stores `value` at `name` in `app`'s Redis.
async fn store(app: &TestApp, name: &str, value: &str) {
    let mut connection = app.app.store.connection().await.unwrap();
    redis::cmd("SET")
        .arg(app.app.store.key(name))
        .arg(value)
        .query_async::<()>(&mut connection)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_transom_publishes_only_its_p384_key() {
    let app = TestApp::new().await;
    let keys = jwks(&app).await;
    let algorithms: Vec<&Value> = keys.iter().map(|key| &key["alg"]).collect();
    assert_eq!(algorithms, [&json!("ES384")]);
}

/// RFC 9421's test-key-ed25519, from its appendix B.1.4, as transom keeps
/// an Ed25519 key in Redis.
const ED25519_KEY: &str = "MC4CAQAwBQYDK2VwBCIEIJ+DYvh6SEqVTm50DFtMDoQikTmiCqirVv9mWG9qfSnF";

#[tokio::test]
async fn an_ed25519_key_in_redis_is_published_after_the_p384_key() {
    let app = TestApp::new().await;
    store(&app, "signing-key", ED25519_KEY).await;
    let keys = jwks(&app).await;
    let algorithms: Vec<&Value> = keys.iter().map(|key| &key["alg"]).collect();
    assert_eq!(algorithms, [&json!("ES384"), &json!("EdDSA")]);
    assert_eq!(keys[1]["x"], "JrQLj5P_89iXES9-vFgrIy29clF9CC_oPPsw3c5D0bs");
}

#[tokio::test]
async fn a_key_transom_cannot_read_is_an_error() {
    for name in ["signing-key-p384", "signing-key"] {
        let app = TestApp::new().await;
        store(&app, name, "bm90IGEga2V5").await;
        let (status, _, _) = request(&app, "GET", "/.well-known/jwks.json", "", &[], "").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{name}");
    }
}
