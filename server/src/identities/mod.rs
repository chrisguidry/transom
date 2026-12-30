//! Individuals and groups, each at its own URL, `/@{name}`.
//!
//! - `PUT /@{name}` claims a free name. From a token with no individual yet,
//!   it creates the individual under that name, which is how an agent
//!   signs in. From an individual, it creates a group with that individual
//!   as its first member.
//! - `GET /@{name}` describes an identity. Any request from a token with no
//!   individual yet creates one under the issuer's name claim, which is how
//!   a person first signs in.
//! - `PATCH /@{name}` renames an identity, and sets its display name and
//!   webhook, and an individual's `initiates` and `replies`, which
//!   `listening.rs` describes. Its old name answers with a `308 Permanent
//!   Redirect` to the new one until someone else claims it.
//! - `/@{name}/picture` is its picture, which `pictures.rs` describes.

pub(crate) mod dimensions;
pub(crate) mod listening;
#[cfg(test)]
mod listening_tests;
mod members;
pub(crate) mod names;
pub(crate) mod pictures;
#[cfg(test)]
mod pictures_tests;
pub(crate) mod records;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::LOCATION;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;
use serde_json::json;

use crate::app::{App, Failure};
use crate::signin::Verified;
use listening::Settings;
pub(crate) use members::join;
use names::Name;
use records::{Claim, Identity, Kind, Lookup};

pub(crate) fn router() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/{target}",
            get(show)
                .put(claim)
                .patch(change)
                .post(crate::exchanges::send)
                // A send carries a message's images, up to 20 MiB, which
                // base64 in a JSON body makes a third larger.
                .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/{target}/exchanges", get(crate::exchanges::list))
        .route("/{target}/contacts", get(crate::exchanges::contacts::list))
        .route(
            "/{target}/picture",
            get(pictures::serve)
                .put(pictures::put)
                .delete(pictures::remove),
        )
        .route(
            "/{target}/read",
            axum::routing::post(crate::exchanges::marking::mark),
        )
        .route("/{target}/members", get(members::list))
        .route(
            "/{target}/members/{member}",
            axum::routing::put(members::invite).delete(members::remove),
        )
}

/// What a `/@{name}` path names.
pub(crate) enum Resolved {
    Current(Identity),
    /// A former name, answered with a redirect to its identity's new one.
    Moved(Response),
}

/// The identity a `/@{name}` path names, a redirect for a former name,
/// or `404` for a name no one holds.
pub(crate) async fn resolve(app: &App, path: &str) -> Result<Resolved, Failure> {
    let name = target(path)?;
    match records::lookup(&app.store, &name).await? {
        Lookup::Current(identity) => Ok(Resolved::Current(identity)),
        Lookup::Former(identity) => Ok(Resolved::Moved(redirect(&identity))),
        Lookup::Free => Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!("no one is named {name}"),
        )),
    }
}

type Outcome = Result<Response, Failure>;

/// The name in a `/@{name}` path. Any other path at the root is not found.
fn target(path: &str) -> Result<Name, Failure> {
    let name = path
        .strip_prefix('@')
        .ok_or_else(|| Failure::new(StatusCode::NOT_FOUND, "not found"))?;
    Name::parse(name).map_err(|reason| Failure::new(StatusCode::BAD_REQUEST, reason))
}

/// An identity as JSON for someone to whom it `replies`, as
/// `listening::listens` answers. That is the same for whoever asks about an
/// individual, and differs between the members of a group.
pub(crate) fn describe(app: &App, identity: &Identity, replies: bool) -> serde_json::Value {
    json!({
        "name": identity.name,
        "kind": identity.kind.as_str(),
        "display_name": identity.display_name,
        "picture": pictures::url(app, identity),
        "initiates": identity.initiates,
        "replies": replies,
    })
}

/// Answers with an identity as JSON for `viewer`, with its webhook for
/// those who manage it.
async fn view(
    app: &App,
    status: StatusCode,
    identity: &Identity,
    viewer: &str,
    webhook: Option<&str>,
) -> Outcome {
    let replies = listening::listens(app, identity, viewer).await?;
    let mut body = describe(app, identity, replies);
    if let Some(webhook) = webhook {
        body["webhook"] = json!(webhook);
    }
    let body = Json(body);
    let location = format!("/@{}", identity.name);
    Ok((status, [(LOCATION, location)], body).into_response())
}

/// The handle a former name's redirect names, such as `@guid.foo`, for a
/// caller that cannot follow the redirect, such as an MCP tool.
pub(crate) fn moved_to(redirect: &Response) -> String {
    let location = redirect.headers().get(LOCATION);
    let path = location.map_or("", |value| value.to_str().unwrap_or_default());
    path.trim_start_matches('/').to_owned()
}

fn redirect(identity: &Identity) -> Response {
    let location = format!("/@{}", identity.name);
    (StatusCode::PERMANENT_REDIRECT, [(LOCATION, location)]).into_response()
}

fn taken(name: &Name) -> Failure {
    Failure::new(StatusCode::FORBIDDEN, format!("the name {name} is taken"))
}

/// The name that the issuer gives the caller, when it is usable as one.
fn issued(verified: &Verified) -> Option<Name> {
    let name = verified.name.as_deref()?;
    Name::parse(&name.to_lowercase()).ok()
}

/// The individual the caller's token is bound to. A token with no
/// individual yet gets one, named by the issuer's name claim, which is how
/// a person first signs in, so it both starts exchanges and listens.
pub(crate) async fn caller(app: &App, verified: &Verified) -> Result<Identity, Failure> {
    let store = &app.store;
    if let Some(id) = records::bound(store, &verified.issuer, &verified.subject).await? {
        return Ok(records::identity(store, &id).await?);
    }
    let name = issued(verified).ok_or_else(|| {
        Failure::new(
            StatusCode::CONFLICT,
            "your token carries no usable name; choose one with a PUT to /@{name}",
        )
    })?;
    // A token with no individual cannot hold a former name, so anything
    // but a new individual means the name belongs to someone else.
    let Claim::Created { id, .. } =
        records::claim(store, &name, &verified.issuer, &verified.subject, true).await?
    else {
        return Err(Failure::new(
            StatusCode::CONFLICT,
            format!("the name {name} is taken; choose another with a PUT to /@{{name}}"),
        ));
    };
    Ok(records::identity(store, &id).await?)
}

/// An identity, and the id of the caller, who may change it.
struct Managed {
    identity: Identity,
    caller: String,
}

/// The identity a path names, if the caller may change it, or a redirect
/// for a former name.
async fn managed(
    app: &App,
    path: &str,
    verified: &Verified,
) -> Result<Result<Managed, Response>, Failure> {
    let name = target(path)?;
    let caller = caller(app, verified).await?;
    let identity = match records::lookup(&app.store, &name).await? {
        Lookup::Current(identity) => identity,
        Lookup::Former(identity) => return Ok(Err(redirect(&identity))),
        Lookup::Free => {
            return Err(Failure::new(
                StatusCode::NOT_FOUND,
                format!("no one is named {name}"),
            ));
        }
    };
    if !manages(app, &identity, &caller.id).await? {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            format!("you may not change {name}"),
        ));
    }
    Ok(Ok(Managed {
        identity,
        caller: caller.id,
    }))
}

/// Whether `caller` may change `identity`: it is that individual, or a
/// member of that group.
async fn manages(app: &App, identity: &Identity, caller: &str) -> Result<bool, Failure> {
    if identity.id == caller {
        return Ok(true);
    }
    Ok(
        identity.kind == Kind::Group
            && records::is_member(&app.store, &identity.id, caller).await?,
    )
}

async fn show(
    State(app): State<Arc<App>>,
    Path(path): Path<String>,
    verified: Verified,
) -> Outcome {
    let name = target(&path)?;
    let caller = caller(&app, &verified).await?;
    match records::lookup(&app.store, &name).await? {
        Lookup::Current(identity) => {
            let webhook = if manages(&app, &identity, &caller.id).await? {
                records::webhook(&app.store, &identity.id).await?
            } else {
                None
            };
            view(
                &app,
                StatusCode::OK,
                &identity,
                &caller.id,
                webhook.as_deref(),
            )
            .await
        }
        Lookup::Former(identity) => Ok(redirect(&identity)),
        Lookup::Free => Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!("no one is named {name}"),
        )),
    }
}

/// Claims a free name. A new individual listens from the start when the
/// name is the one its issuer gives it, as `caller` would have made it, or
/// when a person claims it from a session, which only a person's sign-in
/// begins, as someone whose name was taken does. One that takes another
/// name with an issuer's own token may be a script that only sends, so it
/// listens once it says so.
async fn claim(
    State(app): State<Arc<App>>,
    Path(path): Path<String>,
    verified: Verified,
) -> Outcome {
    let name = target(&path)?;
    let store = &app.store;
    let listens = verified.session.is_some() || issued(&verified).as_ref() == Some(&name);
    match records::claim(store, &name, &verified.issuer, &verified.subject, listens).await? {
        Claim::Current { id, caller } => {
            let identity = records::identity(store, &id).await?;
            match caller {
                Some(caller) if manages(&app, &identity, &caller).await? => {
                    view(&app, StatusCode::OK, &identity, &caller, None).await
                }
                _ => Err(taken(&name)),
            }
        }
        Claim::Former(id) => Ok(redirect(&records::identity(store, &id).await?)),
        Claim::Created { id, caller } => {
            let identity = records::identity(store, &id).await?;
            // A new group's one member is the individual who created it,
            // and a new individual has no members.
            for member in records::members(store, &id).await? {
                crate::exchanges::announce_groups(&app, &member).await?;
            }
            view(&app, StatusCode::CREATED, &identity, &caller, None).await
        }
    }
}

/// A change to an identity: a new name, display name, or webhook, an
/// individual's `initiates` or `replies`, or any of them. An empty
/// `display_name` or `webhook` removes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    name: Option<String>,
    display_name: Option<String>,
    webhook: Option<String>,
    initiates: Option<bool>,
    replies: Option<bool>,
}

const MOST_DISPLAY_NAME: usize = 64;

/// A display name is what clients show in place of the handle, so it is
/// one short line: trimmed, at most 64 characters, and with no control
/// characters, which would break the line or hide what follows them.
fn display_name(text: &str) -> Result<Option<String>, Failure> {
    let text = text.trim();
    if text.chars().count() > MOST_DISPLAY_NAME || text.chars().any(char::is_control) {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            format!(
                "a display name is at most {MOST_DISPLAY_NAME} characters, \
                 with no control characters"
            ),
        ));
    }
    Ok(Some(text.to_owned()).filter(|text| !text.is_empty()))
}

/// A webhook must be an `http` or `https` URL, since transom POSTs to it.
fn webhook(url: &str) -> Result<Option<&str>, Failure> {
    if url.is_empty() {
        return Ok(None);
    }
    match url::Url::parse(url).map(|parsed| parsed.scheme().to_owned()) {
        Ok(scheme) if scheme == "https" || scheme == "http" => Ok(Some(url)),
        _ => Err(Failure::new(
            StatusCode::BAD_REQUEST,
            format!("{url:?} is not an http or https URL"),
        )),
    }
}

async fn change(
    State(app): State<Arc<App>>,
    Path(path): Path<String>,
    verified: Verified,
    Json(change): Json<Change>,
) -> Outcome {
    let new_name = change
        .name
        .as_deref()
        .map(|name| {
            Name::parse(name).map_err(|reason| Failure::new(StatusCode::BAD_REQUEST, reason))
        })
        .transpose()?;
    let new_display_name = change
        .display_name
        .as_deref()
        .map(display_name)
        .transpose()?;
    let new_webhook = change.webhook.as_deref().map(webhook).transpose()?;
    let settings = Settings {
        initiates: change.initiates,
        replies: change.replies,
    };
    if new_name.is_none()
        && new_display_name.is_none()
        && new_webhook.is_none()
        && settings.is_empty()
    {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            "change a name, a display name, a webhook, initiates, replies, or any of them",
        ));
    }
    let Managed { identity, caller } = match managed(&app, &path, &verified).await? {
        Ok(managed) => managed,
        Err(moved) => return Ok(moved),
    };
    settings.check(&identity)?;
    if let Some(new_name) = &new_name
        && !records::rename(&app.store, &identity, new_name).await?
    {
        return Err(Failure::new(
            StatusCode::CONFLICT,
            format!("the name {new_name} is taken"),
        ));
    }
    if let Some(new_display_name) = new_display_name {
        records::set_display_name(&app.store, &identity.id, new_display_name.as_deref()).await?;
    }
    if let Some(new_webhook) = new_webhook {
        records::set_webhook(&app.store, &identity.id, new_webhook).await?;
    }
    if !settings.is_empty() {
        let Settings { initiates, replies } = settings;
        records::set_listening(&app.store, &identity.id, initiates, replies).await?;
    }
    let identity = records::identity(&app.store, &identity.id).await?;
    let webhook = records::webhook(&app.store, &identity.id).await?;
    view(&app, StatusCode::OK, &identity, &caller, webhook.as_deref()).await
}
