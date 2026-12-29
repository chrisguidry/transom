//! Pairing a device that has no browser of its own, but has a camera. The
//! person presses "Pair a device" on their devices page, and transom sends
//! their browser through their session's issuer again, so the device gets
//! a session with a refresh token of its own: an issuer that rotates
//! refresh tokens ends one of two sessions that share one. The browser
//! comes back to a page with a QR code, which holds the server, a one-time
//! code, and its PKCE verifier. The device scans it and POSTs both to
//! `/login/app`, as the app does.
//!
//! The person sees a paired device, and ends its session, on their devices
//! page, so its session ends soon if it registers no device there, as
//! `sessions.rs` describes.
//!
//! The page is the body of the issuer's callback and not a page to be sent
//! to, for two reasons: the code then appears in no URL, and the browser
//! may leave its `Strict` session cookie off a request that another site
//! redirected.
//!
//! The verifier travels beside the code, so here it adds no secrecy. It
//! lets a paired device redeem its code exactly as the app does.
//!
//! - `login:{state}`, which `browser.rs` describes, holds for a pairing
//!   the issuer and subject of the session that began it, and the server's
//!   origin.

use axum::http::header::{CACHE_CONTROL, SET_COOKIE};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};

use super::app::{Redeemer, mint};
use super::sessions::{SignedIn, hashed, random};
use super::{Verified, browser};
use crate::app::{App, Failure};
use crate::identities::caller;

/// A pairing in progress: who began it, and the server its device will
/// use.
pub(super) struct Pairing {
    /// The URL of the issuer of the session that began it.
    issuer: String,
    /// That session's subject.
    subject: String,
    /// The server's origin.
    server: String,
}

/// The origin a paired device uses, or `None` without a `public_url` over
/// https. The device sends its session's token there for as long as it is
/// paired, so the address must be one that reaches this server from
/// anywhere and keeps the token private.
pub(crate) fn server(app: &App) -> Option<String> {
    let url = url::Url::parse(app.public_url.as_deref()?).ok()?;
    (url.scheme() == "https").then(|| url.origin().ascii_serialization())
}

/// Sends the browser of `verified`, which htmx asked from, to sign in
/// again with its session's issuer, for a device.
pub(crate) async fn begin(
    app: &App,
    verified: &Verified,
    headers: &HeaderMap,
) -> Result<Response, Failure> {
    let server = server(app).ok_or_else(|| {
        Failure::new(
            StatusCode::CONFLICT,
            "pairing a device needs this server's public_url to be an https URL",
        )
    })?;
    let fields = [
        ("pair-issuer", verified.issuer.as_str()),
        ("pair-subject", &verified.subject),
        ("pair-server", &server),
    ];
    let issuer = app.issuers.name_of(&verified.issuer);
    let (location, login) = browser::to_issuer(app, headers, issuer, &fields).await?;
    // htmx takes the whole page there, as it does for a sign-out.
    let redirect = [
        (HeaderName::from_static("hx-redirect"), location),
        (SET_COOKIE, login),
    ];
    Ok(redirect.into_response())
}

impl Pairing {
    /// The pairing that a sign-in's stored fields describe, if it is one.
    pub(super) fn stored(mut field: impl FnMut(&str) -> Option<String>) -> Option<Self> {
        Some(Self {
            issuer: field("pair-issuer")?,
            subject: field("pair-subject")?,
            server: field("pair-server")?,
        })
    }

    /// The page that shows `person`'s device its code, if `person` is who
    /// began the pairing. Someone who signs in as anyone else at the issuer
    /// would otherwise pair the device with an identity the devices page
    /// did not name.
    pub(super) async fn show(self, app: &App, person: &SignedIn) -> Result<Response, Failure> {
        if (&person.issuer, &person.subject) != (&self.issuer, &self.subject) {
            return Err(Failure::new(
                StatusCode::FORBIDDEN,
                "you signed in as someone other than who began pairing the device; \
                 begin again from your devices page",
            ));
        }
        let me = Verified {
            issuer: person.issuer.clone(),
            subject: person.subject.clone(),
            name: Some(person.name.clone()),
            session: None,
        };
        let me = caller(app, &me).await?;
        let verifier = random();
        let code = mint(app, person, &hashed(&verifier), Redeemer::PairedDevice).await?;
        let server: String = url::form_urlencoded::byte_serialize(self.server.as_bytes()).collect();
        let text = format!("transom-pair:1?server={server}&code={code}&verifier={verifier}");
        let page = crate::web::pages::pairing(&me.name, &text)?;
        Ok(([(CACHE_CONTROL, "no-store")], page).into_response())
    }
}
