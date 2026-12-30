//! What an individual does with new exchanges: `initiates` says that it
//! starts them, and `replies` that it listens, so others can start one with
//! it. A script that only sends has `replies: false`, and nobody is offered
//! it as someone to write to. Neither setting touches an exchange that
//! exists: its answer, its updates, and its end go on as before.
//!
//! A group has no settings of its own. It listens, for whoever asks, while
//! a member besides them does, and it starts nothing, since no one signs in
//! as a group.

use axum::http::StatusCode;

use super::records::{self, Identity, Kind};
use crate::app::{App, Failure};

/// Whether a message from `viewer` to `identity` has someone to read it:
/// the individual listens, or a member of the group besides `viewer` does.
pub(crate) async fn listens(app: &App, identity: &Identity, viewer: &str) -> Result<bool, Failure> {
    if identity.kind == Kind::Individual {
        return Ok(identity.replies);
    }
    let mut others = records::members(&app.store, &identity.id).await?;
    others.retain(|member| member != viewer);
    Ok(records::any_replies(&app.store, &others).await?)
}

/// Refuses a new exchange from `sender` to `recipient` when the one starts
/// none, or the other is an individual that does not listen. A note to self
/// needs neither, and a group's messages reach its members whatever they
/// have set. The refusal says no more than a GET of either identity shows.
pub(crate) fn check_start(sender: &Identity, recipient: &Identity) -> Result<(), Failure> {
    let refused = |reason| Err(Failure::new(StatusCode::FORBIDDEN, reason));
    if sender.id == recipient.id {
        return Ok(());
    }
    if !sender.initiates {
        return refused(format!(
            "@{} starts no exchanges, since its initiates is false",
            sender.name
        ));
    }
    if recipient.kind == Kind::Individual && !recipient.replies {
        return refused(format!(
            "@{} only sends; nobody reads messages to it",
            recipient.name
        ));
    }
    Ok(())
}

/// The settings a change gives, each left out when it is to stay as it is.
#[derive(Clone, Copy)]
pub(super) struct Settings {
    pub(super) initiates: Option<bool>,
    pub(super) replies: Option<bool>,
}

impl Settings {
    pub(super) fn is_empty(self) -> bool {
        self.initiates.is_none() && self.replies.is_none()
    }

    /// Refuses to give settings to a group.
    pub(super) fn check(self, identity: &Identity) -> Result<(), Failure> {
        if self.is_empty() || identity.kind == Kind::Individual {
            return Ok(());
        }
        Err(Failure::new(
            StatusCode::BAD_REQUEST,
            format!(
                "@{} is a group, and only its members have initiates and replies",
                identity.name
            ),
        ))
    }
}
