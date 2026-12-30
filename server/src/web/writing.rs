//! The New message page, where a person writes to someone. The page posts
//! to the recipient's own URL, as any client does.

use std::sync::Arc;

use askama::Template;
use axum::extract::{Query, State};
use axum::response::Response;
use serde::Deserialize;

use super::pages::{Party, page};
use crate::app::{App, Failure};
use crate::exchanges::contacts::contacts;
use crate::identities::{caller, describe};
use crate::signin::Verified;

#[derive(Deserialize)]
pub(super) struct Asked {
    /// Whom to write to, with or without the `@`.
    to: Option<String>,
}

#[derive(Template)]
#[template(path = "writing.html")]
struct WritingPage {
    me: Option<String>,
    reader: String,
    to: String,
    contacts: Vec<Party>,
}

/// The name in `typed` with its `@`, or nothing when it holds no name.
fn handle(typed: &str) -> String {
    let name = typed.trim().trim_start_matches('@');
    if name.is_empty() {
        String::new()
    } else {
        format!("@{name}")
    }
}

pub(super) async fn new(
    State(app): State<Arc<App>>,
    Query(asked): Query<Asked>,
    verified: Verified,
) -> Result<Response, Failure> {
    let me = caller(&app, &verified).await?;
    let parties = contacts(&app, &me)
        .await?
        .iter()
        .map(|contact| Party::described(&describe(&app, contact, true)))
        .collect();
    page(&WritingPage {
        me: Some(me.name.clone()),
        to: handle(asked.to.as_deref().unwrap_or_default()),
        contacts: parties,
        reader: me.name,
    })
}
