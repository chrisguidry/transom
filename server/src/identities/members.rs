//! A group's members, at `/@{group}/members/@{name}`. Members are peers:
//! any member can list the others, invite someone, or remove someone, and
//! joining takes the invitee's consent: a `join` reply to its invitation,
//! or a `PUT` of its own name here. When the last member leaves, the
//! group is deleted with every exchange it received.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::records::{self, Identity, Kind};
use super::{Resolved, caller, resolve};
use crate::app::{App, Failure};
use crate::exchanges::legs::reply_as;
use crate::exchanges::reading::Replied;
use crate::signin::Verified;

type Outcome = Result<Response, Failure>;

/// The group a path names, or a redirect for a former name.
async fn group(app: &App, path: &str) -> Result<Result<Identity, Response>, Failure> {
    let group = match resolve(app, path).await? {
        Resolved::Current(group) => group,
        Resolved::Moved(response) => return Ok(Err(response)),
    };
    if group.kind != Kind::Group {
        return Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!("@{} is not a group", group.name),
        ));
    }
    Ok(Ok(group))
}

fn members_only(group: &Identity) -> Failure {
    Failure::new(
        StatusCode::FORBIDDEN,
        format!("only members of @{} may do that", group.name),
    )
}

/// The group a path names, if the caller is one of its members.
async fn membership(
    app: &App,
    path: &str,
    verified: &Verified,
) -> Result<Result<(Identity, Identity), Response>, Failure> {
    let group = match group(app, path).await? {
        Ok(group) => group,
        Err(moved) => return Ok(Err(moved)),
    };
    let caller = caller(app, verified).await?;
    if !records::is_member(&app.store, &group.id, &caller.id).await? {
        return Err(members_only(&group));
    }
    Ok(Ok((group, caller)))
}

/// Joins `caller` to the group a path names, as [`join_group`] does, and
/// returns what a `PUT` of the caller's own name answers.
pub(crate) async fn join(app: &App, path: &str, caller: &Identity) -> Result<Value, Failure> {
    let group = match group(app, path).await? {
        Ok(group) => group,
        Err(redirect) => {
            let now = super::moved_to(&redirect);
            return Err(Failure::new(
                StatusCode::NOT_FOUND,
                format!("{path} is now {now}"),
            ));
        }
    };
    join_group(app, &group, caller).await?;
    Ok(joined(caller))
}

fn joined(member: &Identity) -> Value {
    json!({ "member": format!("@{}", member.name) })
}

/// Joins `caller` to `group` by replying `join` to its invitation, so the
/// invitation ends as replied and announces it as any reply does. A
/// member is already joined.
async fn join_group(app: &App, group: &Identity, caller: &Identity) -> Result<(), Failure> {
    if records::is_member(&app.store, &group.id, &caller.id).await? {
        return Ok(());
    }
    let Some(invitation) = crate::exchanges::invitation(app, &group.id, &caller.id).await? else {
        return Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!(
                "@{} has not invited you: ask one of its members to invite you",
                group.name
            ),
        ));
    };
    let replied = Replied {
        choice: Some("join".to_owned()),
        ..Replied::default()
    };
    reply_as(app, &caller.id, &invitation, replied, false).await?;
    Ok(())
}

pub(super) async fn list(
    State(app): State<Arc<App>>,
    Path(path): Path<String>,
    headers: axum::http::HeaderMap,
    verified: Verified,
) -> Outcome {
    let (group, me) = match membership(&app, &path, &verified).await? {
        Ok(found) => found,
        Err(moved) => return Ok(moved),
    };
    let mut names = Vec::new();
    for id in records::members(&app.store, &group.id).await? {
        names.push(format!(
            "@{}",
            records::identity(&app.store, &id).await?.name
        ));
    }
    names.sort();
    if crate::web::wants_html(&headers) {
        return crate::web::pages::members(&me.name, &group.name, names);
    }
    Ok(Json(json!({ "members": names })).into_response())
}

/// The individual a member path names.
async fn member(app: &App, path: &str) -> Result<Identity, Failure> {
    match resolve(app, path).await? {
        Resolved::Current(identity) if identity.kind == Kind::Individual => Ok(identity),
        Resolved::Current(identity) => Err(Failure::new(
            StatusCode::BAD_REQUEST,
            format!(
                "@{} is a group, and a group's members are individuals",
                identity.name
            ),
        )),
        Resolved::Moved(_) => Err(Failure::new(StatusCode::NOT_FOUND, "that name has moved")),
    }
}

pub(super) async fn invite(
    State(app): State<Arc<App>>,
    Path((path, member_path)): Path<(String, String)>,
    verified: Verified,
) -> Outcome {
    let group = match group(&app, &path).await? {
        Ok(group) => group,
        Err(moved) => return Ok(moved),
    };
    let caller = caller(&app, &verified).await?;
    if !records::is_member(&app.store, &group.id, &caller.id).await? {
        // Someone outside the group may only put itself in, to join.
        return match member(&app, &member_path).await {
            Ok(invitee) if invitee.id == caller.id => {
                join_group(&app, &group, &caller).await?;
                Ok(Json(joined(&caller)).into_response())
            }
            _ => Err(members_only(&group)),
        };
    }
    let invitee = member(&app, &member_path).await?;
    if records::is_member(&app.store, &group.id, &invitee.id).await? {
        return Ok(Json(joined(&invitee)).into_response());
    }
    let invitation = crate::exchanges::invite(&app, &group, &invitee, &caller.name).await?;
    let body = json!({ "invited": format!("@{}", invitee.name), "exchange": format!("/exchanges/{invitation}") });
    Ok((StatusCode::ACCEPTED, Json(body)).into_response())
}

pub(super) async fn remove(
    State(app): State<Arc<App>>,
    Path((path, member_path)): Path<(String, String)>,
    verified: Verified,
) -> Outcome {
    let (group, _) = match membership(&app, &path, &verified).await? {
        Ok(found) => found,
        Err(moved) => return Ok(moved),
    };
    let leaving = member(&app, &member_path).await?;
    if !records::is_member(&app.store, &group.id, &leaving.id).await? {
        return Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!("@{} is not a member", leaving.name),
        ));
    }
    if records::remove_member(&app.store, &group.id, &leaving.id).await? == 0 {
        crate::exchanges::bury(&app, &group.id).await?;
        records::delete_group(&app.store, &group).await?;
    }
    // After the burial, so the leaver's feeds send each exchange as gone
    // before they end.
    crate::exchanges::announce_groups(&app, &leaving.id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
