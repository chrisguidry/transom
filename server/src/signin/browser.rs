//! Signing a person in to a browser, as RFC 10017 (OAuth 2.0 for
//! Browser-Based Applications) describes its most secure pattern, the
//! Backend for Frontend: transom runs the authorization code flow with
//! PKCE as a confidential client, keeps the tokens on the server, and
//! gives the browser only a session cookie.
//!
//! The app signs in through the same flow, in a Custom Tab, and gets a
//! one-time code in place of the cookie, as `app.rs` describes. A person
//! pairs a device that has no browser through it too, as `pairing.rs`
//! describes.
//!
//! - `login:{state}`, a hash of one sign-in in progress: the issuer, the
//!   PKCE verifier, the nonce, and the page to return to, and for a
//!   sign-in the app began, its PKCE challenge and its callback. A pairing
//!   has no page to return to, and holds the fields `pairing.rs` lists.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::header::{COOKIE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use redis::AsyncCommands;
use serde::Deserialize;

use super::app::AppSignIn;
use super::issuer::{Declined, Rejection};
use super::pairing::Pairing;
use super::sessions::{self, Kind, SignedIn, hashed, random};
use crate::app::{App, Failure};

/// The session cookie, with the `__Host-Http-` prefix RFC 10017 asks for.
pub(crate) const SESSION_COOKIE: &str = "__Host-Http-transom";

/// The cookie that binds a sign-in in progress to the browser that began
/// it. It is `Lax`, unlike the session's, because the issuer sends the
/// browser back from another site.
const LOGIN_COOKIE: &str = "__Host-transom-login";

/// How long a browser keeps its session's cookie: the most a browser
/// keeps any cookie (RFC 6265bis). The session's own lifetime on the
/// server, which each use extends, decides when it ends, so the cookie
/// never ends a session the server still holds.
const COOKIE_LIFETIME: u64 = 400 * 24 * 60 * 60;

/// How long a sign-in may take at the issuer.
const LOGIN_LIFETIME: u64 = 10 * 60;

/// The value of the cookie `name` in a request's headers.
pub(crate) fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            let (key, value) = pair.trim().split_once('=')?;
            (key == name).then(|| value.to_owned())
        })
}

fn set_cookie(name: &str, value: &str, same_site: &str, max_age: u64) -> String {
    format!("{name}={value}; Path=/; Secure; HttpOnly; SameSite={same_site}; Max-Age={max_age}")
}

/// Where the issuer sends a browser back to.
fn callback(app: &App, headers: &HeaderMap) -> String {
    format!("{}/login/callback", app.origin(headers))
}

fn unavailable(rejection: Rejection) -> Failure {
    match rejection {
        Rejection::Invalid(reason) => Failure::new(StatusCode::UNAUTHORIZED, reason),
        Rejection::Unavailable(reason) => Failure::new(StatusCode::SERVICE_UNAVAILABLE, reason),
    }
}

/// A code the issuer would not trade: `invalid_grant` is a code that is
/// spent, expired, or not for this sign-in, so the person signs in again.
/// Any other error is transom's configuration or the issuer's fault, which
/// signing in again does not fix.
fn declined(declined: Declined) -> Failure {
    match declined {
        Declined::Refused(error) if error == "invalid_grant" => {
            refused("the issuer would not trade the code; sign in again")
        }
        Declined::Refused(error) => {
            tracing::error!(%error, "an issuer refused to trade a sign-in's code");
            Failure::new(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("the issuer refused the sign-in: {error}"),
            )
        }
        Declined::Unavailable(reason) => Failure::new(StatusCode::SERVICE_UNAVAILABLE, reason),
    }
}

/// Only a path on this server is a place to return to, so a sign-in link
/// cannot send a person elsewhere.
/// It is read as a browser reads it: a browser takes a backslash for a
/// slash and leaves out tabs and line breaks.
pub(crate) fn local(next: Option<&str>) -> String {
    let here = url::Url::parse("http://transom.invalid").expect("the address is a URL");
    next.filter(|next| next.starts_with('/'))
        .and_then(|next| here.join(next).ok())
        .filter(|there| there.origin() == here.origin())
        .map(|there| there[url::Position::BeforePath..url::Position::AfterQuery].to_owned())
        // Dots in a path can leave it with two slashes in front.
        .filter(|path| !path.starts_with("//"))
        .unwrap_or_else(|| "/".to_owned())
}

#[derive(Deserialize)]
pub(crate) struct Beginning {
    next: Option<String>,
    /// The app's PKCE challenge, for a sign-in the app began.
    app: Option<String>,
    /// Where to send the app's one-time code.
    callback: Option<String>,
}

/// Sends the browser to the issuer named in the path to sign in.
pub(crate) async fn begin(
    State(app): State<Arc<App>>,
    Path(name): Path<String>,
    Query(next): Query<Beginning>,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let app_sign_in = AppSignIn::requested(&app, next.app, next.callback)?;
    let next = local(next.next.as_deref());
    let mut fields = vec![("next", next.as_str())];
    if let Some(app_sign_in) = &app_sign_in {
        fields.push(("app", &app_sign_in.challenge));
        fields.push(("callback", app_sign_in.callback.as_str()));
    }
    let (location, login) = to_issuer(&app, &headers, &name, &fields).await?;
    Ok((
        StatusCode::SEE_OTHER,
        [(LOCATION, location), (SET_COOKIE, login)],
    )
        .into_response())
}

/// Begins a sign-in with the issuer named `name`, which keeps `fields` for
/// [`finish`], and returns the issuer's URL to send the browser to and the
/// cookie that binds the sign-in to it.
pub(super) async fn to_issuer(
    app: &App,
    headers: &HeaderMap,
    name: &str,
    fields: &[(&str, &str)],
) -> Result<(String, String), Failure> {
    let issuer = app
        .issuers
        .named(name)
        .filter(|issuer| issuer.settings.client_id.is_some())
        .ok_or_else(|| {
            Failure::new(
                StatusCode::NOT_FOUND,
                format!("no issuer {name} signs in browsers"),
            )
        })?;
    let endpoints = issuer.endpoints().await.map_err(unavailable)?;
    let (state, verifier, nonce) = (random(), random(), random());
    let challenge = hashed(&verifier);
    let mut connection = app.store.connection().await?;
    let key = app.store.key(&format!("login:{state}"));
    let own = [("issuer", name), ("verifier", &verifier), ("nonce", &nonce)];
    let mut pipe = redis::pipe();
    pipe.atomic()
        .hset_multiple(&key, &[&own, fields].concat())
        .expire(&key, LOGIN_LIFETIME.cast_signed());
    pipe.query_async::<()>(&mut connection).await?;
    let mut url = url::Url::parse(&endpoints.authorization)
        .map_err(|error| Failure::new(StatusCode::SERVICE_UNAVAILABLE, error.to_string()))?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair(
            "client_id",
            issuer.settings.client_id.as_deref().unwrap_or_default(),
        )
        .append_pair("redirect_uri", &callback(app, headers))
        .append_pair("scope", &super::metadata::SCOPES.join(" "))
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    let login = set_cookie(LOGIN_COOKIE, &state, "Lax", LOGIN_LIFETIME);
    Ok((url.into(), login))
}

#[derive(Deserialize)]
pub(crate) struct Returned {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

fn refused(reason: impl std::fmt::Display) -> Failure {
    Failure::new(StatusCode::UNAUTHORIZED, reason)
}

/// Finishes signing in when the issuer sends the browser back: trades the
/// code for tokens, checks the ID token, and starts a session: in the
/// browser's cookie, or for the app or a paired device, behind a one-time
/// code.
pub(crate) async fn finish(
    State(app): State<Arc<App>>,
    Query(returned): Query<Returned>,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    if let Some(error) = returned.error {
        return Err(refused(format!("the issuer did not sign you in: {error}")));
    }
    let (Some(code), Some(state)) = (returned.code, returned.state) else {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            "the issuer sent no code",
        ));
    };
    if cookie(&headers, LOGIN_COOKIE).as_deref() != Some(state.as_str()) {
        return Err(refused("this sign-in began in another browser"));
    }
    let mut connection = app.store.connection().await?;
    let key = app.store.key(&format!("login:{state}"));
    let mut login: std::collections::HashMap<String, String> = connection.hgetall(&key).await?;
    let () = connection.del(&key).await?;
    let mut field = |name: &str| login.remove(name);
    let (Some(issuer), Some(verifier), Some(nonce)) =
        (field("issuer"), field("verifier"), field("nonce"))
    else {
        return Err(refused("this sign-in has expired; begin again"));
    };
    let issuer = app
        .issuers
        .named(&issuer)
        .ok_or_else(|| refused("the issuer is no longer trusted"))?;
    let redirect_uri = callback(&app, &headers);
    let tokens = issuer
        .token_request(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", &verifier),
        ])
        .await
        .map_err(declined)?;
    let client_id = issuer.settings.client_id.as_deref().unwrap_or_default();
    let id_token = tokens["id_token"]
        .as_str()
        .ok_or_else(|| refused("the issuer sent no ID token"))?;
    let claims = issuer
        .verify_for(id_token, client_id)
        .await
        .map_err(unavailable)?;
    if claims.rest.get("nonce").and_then(|value| value.as_str()) != Some(nonce.as_str()) {
        return Err(refused("the ID token is not for this sign-in"));
    }
    let person = SignedIn {
        issuer: issuer.settings.url.clone(),
        subject: claims.subject(&issuer.settings).map_err(refused)?,
        name: claims.name(&issuer.settings).unwrap_or_default(),
        refresh: tokens["refresh_token"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    };
    let cleared = set_cookie(LOGIN_COOKIE, "", "Lax", 0);
    if let Some(pairing) = Pairing::stored(&mut field) {
        let page = pairing.show(&app, &person).await?;
        return Ok(([(SET_COOKIE, cleared)], page).into_response());
    }
    // The callback is checked again, so one taken off app_callbacks during
    // the sign-in is not used.
    if let Some(app_sign_in) = AppSignIn::requested(&app, field("app"), field("callback"))? {
        let location = app_sign_in.hand_off(&app, &person).await?;
        return Ok((
            StatusCode::SEE_OTHER,
            [(LOCATION, location), (SET_COOKIE, cleared)],
        )
            .into_response());
    }
    let next = field("next").unwrap_or_else(|| "/".to_owned());
    let session = sessions::start(&app, &person, Kind::Browser).await?;
    let cookies = [
        set_cookie(SESSION_COOKIE, &session, "Strict", COOKIE_LIFETIME),
        cleared,
    ];
    let mut response = (StatusCode::SEE_OTHER, [(LOCATION, next)]).into_response();
    for value in cookies {
        response.headers_mut().append(
            SET_COOKIE,
            value.parse().expect("a cookie is a header value"),
        );
    }
    Ok(response)
}

/// Ends the browser's session.
pub(crate) async fn logout(app: &App, headers: &HeaderMap) -> Result<Response, Failure> {
    if let Some(value) = cookie(headers, SESSION_COOKIE) {
        sessions::end(app, &value).await?;
    }
    let cleared = set_cookie(SESSION_COOKIE, "", "Strict", 0);
    // htmx follows a redirect inside its own request; HX-Redirect asks it
    // to take the whole page there instead.
    if headers.contains_key("hx-request") {
        return Ok((
            StatusCode::OK,
            [
                (
                    axum::http::HeaderName::from_static("hx-redirect"),
                    "/login".to_owned(),
                ),
                (SET_COOKIE, cleared),
            ],
        )
            .into_response());
    }
    Ok((
        StatusCode::SEE_OTHER,
        [(LOCATION, "/login".to_owned()), (SET_COOKIE, cleared)],
    )
        .into_response())
}
