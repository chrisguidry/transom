//! Images sent with a message. The body places one inline by naming it,
//! as `![the graph](graph.png)`, and transom serves each one at
//! `/exchanges/{id}/attachments/{name}`, to whoever may see the exchange.
//!
//! - `attachments:{id}`, a hash of an exchange's attachments, by name, to
//!   their bytes. The message lists each one's name, type, and size. An
//!   ongoing exchange keeps only its current revision's, and their URLs
//!   name that revision as `?revision={n}`, since each is served as
//!   immutable: a URL of an earlier revision answers `404`. A URL that
//!   names no revision is served as it stands now, and not kept.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use serde::{Deserialize, Serialize};

use super::records;
use crate::app::{App, Failure};
use crate::identities::caller;
use crate::signin::Verified;

/// The most one image may be.
pub(crate) const MOST_EACH: usize = 5 * 1024 * 1024;

/// The most images one message may carry, and their most in all.
const MOST_IMAGES: usize = 10;
const MOST_IN_ALL: usize = 20 * 1024 * 1024;

/// An image as it arrives: the name the sender gave it, and its bytes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Attachment {
    pub(crate) name: String,
    pub(crate) bytes: Bytes,
}

/// What the message records of an attachment.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct Attached {
    pub(crate) name: String,
    #[serde(rename = "type")]
    pub(crate) content_type: String,
    pub(crate) size: usize,
}

pub(crate) fn key(id: &str) -> String {
    format!("attachments:{id}")
}

/// The type of an image, from its first bytes rather than what the
/// sender said: PNG, JPEG, GIF, or WebP. SVG is not an image here, since
/// it can carry script.
pub(crate) fn sniff(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

/// A name that is safe in a URL and a header: letters, digits, `.`, `-`,
/// and `_`, with anything else made a `-`.
fn plain(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let plain: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .take(100)
        .collect();
    let plain = plain.trim_start_matches('.');
    if plain.is_empty() {
        "image".to_owned()
    } else {
        plain.to_owned()
    }
}

/// Checks a message's attachments: images, within the limits, each with
/// a name of its own. Returns them with their names made plain, and what
/// the message records of each.
pub(crate) fn check(
    attachments: Vec<Attachment>,
) -> Result<(Vec<Attachment>, Vec<Attached>), Failure> {
    let too_large = |reason: String| Failure::new(StatusCode::PAYLOAD_TOO_LARGE, reason);
    let refused = |reason: String| Failure::new(StatusCode::BAD_REQUEST, reason);
    if attachments.len() > MOST_IMAGES {
        return Err(refused(format!(
            "a message carries at most {MOST_IMAGES} images"
        )));
    }
    if attachments.iter().map(|a| a.bytes.len()).sum::<usize>() > MOST_IN_ALL {
        return Err(too_large(format!(
            "a message's images come to at most {MOST_IN_ALL} bytes"
        )));
    }
    let mut checked = Vec::new();
    let mut attached: Vec<Attached> = Vec::new();
    for attachment in attachments {
        let name = plain(&attachment.name);
        if attachment.bytes.len() > MOST_EACH {
            return Err(too_large(format!(
                "{name} is larger than {MOST_EACH} bytes"
            )));
        }
        let content_type = sniff(&attachment.bytes)
            .ok_or_else(|| refused(format!("{name} is not a PNG, JPEG, GIF, or WebP image")))?;
        if attached.iter().any(|other| other.name == name) {
            return Err(refused(format!("two attachments are named {name}")));
        }
        attached.push(Attached {
            name: name.clone(),
            content_type: content_type.to_owned(),
            size: attachment.bytes.len(),
        });
        checked.push(Attachment {
            name,
            bytes: attachment.bytes,
        });
    }
    Ok((checked, attached))
}

/// Keeps an exchange's attachments, in `pipe`.
pub(crate) fn store(pipe: &mut redis::Pipeline, app: &App, id: &str, attachments: &[Attachment]) {
    if attachments.is_empty() {
        return;
    }
    let items: Vec<(&str, &[u8])> = attachments
        .iter()
        .map(|attachment| (attachment.name.as_str(), attachment.bytes.as_ref()))
        .collect();
    pipe.hset_multiple(app.store.key(&key(id)), &items);
}

/// The revision an attachment's URL names.
#[derive(Deserialize)]
pub(crate) struct Revision {
    revision: Option<u64>,
}

/// Serves one attachment, to whoever may see its exchange. The image is
/// sandboxed, so opening it alone can run nothing.
pub(crate) async fn serve(
    State(app): State<Arc<App>>,
    Path((id, name)): Path<(String, String)>,
    Query(Revision { revision }): Query<Revision>,
    verified: Verified,
) -> Result<Response, Failure> {
    let viewer = caller(&app, &verified).await?;
    let exchange = super::visible(&app, &id, &viewer.id).await?;
    let missing = || {
        Failure::new(
            StatusCode::NOT_FOUND,
            format!("exchange {id} has no {name}"),
        )
    };
    // Only a URL that names its revision never changes what it serves.
    let caching = if revision.is_none() && exchange.lasting.is_some() {
        "private, no-cache"
    } else {
        "private, max-age=31536000, immutable"
    };
    let attached = exchange
        .message
        .attachments
        .iter()
        .find(|attached| attached.name == name)
        .ok_or_else(missing)?;
    // The bytes and the revision they belong to are read in one step, so
    // a change that lands after the exchange was read is noticed rather
    // than serving the next revision's bytes as this one's for good.
    let mut connection = app.store.connection().await?;
    let (bytes, stored): (Option<Vec<u8>>, Option<u64>) = redis::pipe()
        .atomic()
        .hget(app.store.key(&key(&id)), &name)
        .hget(app.store.key(&records::key(&id)), "revision")
        .query_async(&mut connection)
        .await?;
    let current = stored.unwrap_or_else(|| exchange.revision());
    if revision.is_some_and(|revision| revision != current || revision != exchange.revision()) {
        return Err(missing());
    }
    let bytes = bytes.ok_or_else(missing)?;
    Ok((
        [
            (CONTENT_TYPE, attached.content_type.clone()),
            (CACHE_CONTROL, caching.to_owned()),
            (CONTENT_DISPOSITION, format!("inline; filename=\"{name}\"")),
            (
                HeaderName::from_static("content-security-policy"),
                "default-src 'none'; sandbox".to_owned(),
            ),
            (
                HeaderName::from_static("x-content-type-options"),
                "nosniff".to_owned(),
            ),
        ],
        bytes,
    )
        .into_response())
}
