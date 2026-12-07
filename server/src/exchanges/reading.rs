//! Reading a message from a send request: its body in any of the forms
//! transom accepts, its query string, and its headers.

use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use bytes::Bytes;

use super::attachments::Attachment;
use super::fields::{Document, Fields, is_field};

/// A send as it arrived: its fields from every source, merged but not yet
/// made a message, since an end gives only the fields it changes.
#[derive(Debug, PartialEq)]
pub(crate) struct Incoming {
    pub(crate) fields: Fields,
    pub(crate) attachments: Vec<Attachment>,
}

/// Whether every name in a form is a field of a message. `curl -d text`
/// sends a form content type with any text, so a form whose names are not
/// all fields is read as the message's body instead.
fn is_form(pairs: &[(String, String)]) -> bool {
    !pairs.is_empty() && pairs.iter().all(|(name, _)| is_field(name))
}

fn utf8(body: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(body).map_err(|_| "the body is not UTF-8".to_owned())
}

/// What is wrong with a multipart body that multer could not read.
#[allow(clippy::needless_pass_by_value)]
fn malformed(error: multer::Error) -> String {
    format!("the multipart body is malformed: {error}")
}

fn text_body(body: &Bytes) -> Result<Fields, String> {
    let text = utf8(body)?;
    Ok(Fields {
        body: Some(text.to_owned()),
        ..Fields::default()
    })
}

async fn multipart(content_type: &str, body: Bytes) -> Result<(Fields, Vec<Attachment>), String> {
    let boundary = multer::parse_boundary(content_type).map_err(malformed)?;
    let stream = futures_util::stream::once(async move { Ok::<_, std::convert::Infallible>(body) });
    let mut parts = multer::Multipart::new(stream, boundary);
    let mut pairs = Vec::new();
    let mut attachments = Vec::new();
    while let Some(part) = parts.next_field().await.map_err(malformed)? {
        let name = part.name().unwrap_or_default().to_owned();
        if let Some(file_name) = part.file_name().map(str::to_owned) {
            let bytes = part.bytes().await.map_err(malformed)?;
            attachments.push(Attachment {
                name: file_name,
                bytes,
            });
        } else {
            pairs.push((name, part.text().await.map_err(malformed)?));
        }
    }
    let fields = Fields::from_pairs(&pairs)?;
    Ok((fields, attachments))
}

/// Reads the message a send request carries.
pub(crate) async fn read(
    headers: &HeaderMap,
    query: Option<&str>,
    body: Bytes,
) -> Result<Incoming, String> {
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut attachments = Vec::new();
    let from_body = match essence.as_str() {
        "application/json" => {
            let mut document = serde_json::from_slice::<Document>(&body)
                .map_err(|error| format!("the JSON body is not a message: {error}"))?;
            attachments = document.take_attachments()?;
            document.try_into()?
        }
        "application/yaml" | "application/x-yaml" | "text/yaml" => {
            let text = utf8(&body)?;
            let mut document = serde_saphyr::from_str::<Document>(text)
                .map_err(|error| format!("the YAML body is not a message: {error}"))?;
            attachments = document.take_attachments()?;
            document.try_into()?
        }
        "multipart/form-data" => {
            let (fields, parts) = multipart(&content_type, body).await?;
            attachments = parts;
            fields
        }
        "application/x-www-form-urlencoded" => {
            let pairs: Vec<(String, String)> =
                url::form_urlencoded::parse(&body).into_owned().collect();
            if is_form(&pairs) {
                Fields::from_pairs(&pairs)?
            } else {
                text_body(&body)?
            }
        }
        _ if body.is_empty() => Fields::default(),
        _ => text_body(&body)?,
    };
    let query_pairs: Vec<(String, String)> = query
        .map(|query| {
            url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default();
    let from_query = Fields::from_pairs(&query_pairs)?;
    let fields = from_body
        .merge(from_query)?
        .merge(Fields::from_headers(headers)?)?;
    Ok(Incoming {
        fields,
        attachments,
    })
}

/// A reply as a JSON or YAML body carries it, and as a reply is read
/// from any form: a choice, text, or both, and for an ongoing exchange,
/// the revision it answers.
#[derive(Debug, Default, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Replied {
    pub(crate) choice: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) revision: Option<u64>,
}

/// Reads a reply's `choice`, `text`, and `revision` from its request body:
/// JSON, YAML, a form, or plain text or Markdown, which is the text.
pub(crate) fn read_reply(headers: &HeaderMap, body: &Bytes) -> Result<Replied, String> {
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let document = match essence.as_str() {
        "application/json" => serde_json::from_slice::<Replied>(body)
            .map_err(|error| format!("the JSON body is not a reply: {error}"))?,
        "application/yaml" | "application/x-yaml" | "text/yaml" => {
            let text = utf8(body)?;
            serde_saphyr::from_str::<Replied>(text)
                .map_err(|error| format!("the YAML body is not a reply: {error}"))?
        }
        "application/x-www-form-urlencoded"
            if url::form_urlencoded::parse(body)
                .all(|(name, _)| matches!(&*name, "choice" | "text" | "revision")) =>
        {
            let mut document = Replied::default();
            for (name, value) in url::form_urlencoded::parse(body) {
                match &*name {
                    "choice" => document.choice = Some(value.into_owned()),
                    "text" => document.text = Some(value.into_owned()),
                    _ => {
                        document.revision = Some(value.parse().map_err(|_| {
                            format!("revision must be a whole number, not {value:?}")
                        })?);
                    }
                }
            }
            document
        }
        _ => Replied {
            text: Some(utf8(body)?.to_owned()).filter(|text| !text.is_empty()),
            ..Replied::default()
        },
    };
    Ok(document)
}
