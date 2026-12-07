//! The fields of a message as they arrive from one source: a structured
//! body, a form, the query string, or the headers. Each source fills in
//! what it has, and merging the sources refuses a field given two ways.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;

use super::attachments::Attachment;
use super::links;
use super::message::{Choice, Disposition, Link, Message, Urgency};
use super::ongoing::situation::{self, Situation};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Fields {
    pub(crate) summary: Option<String>,
    pub(crate) body: Option<String>,
    pub(crate) choices: Option<Vec<Choice>>,
    pub(crate) prompt: Option<String>,
    pub(crate) ttl: Option<u64>,
    pub(crate) link: Option<Vec<Link>>,
    pub(crate) urgency: Option<Urgency>,
    pub(crate) disposition: Option<Disposition>,
    pub(crate) key: Option<String>,
    pub(crate) metadata: Option<BTreeMap<String, String>>,
    /// What the send says about a situation that lasts, which is not part
    /// of the message.
    pub(crate) situation: Situation,
}

/// Whether `name` is a field of a message in a form or a query string.
/// `wait` belongs to the request rather than the message, but may share
/// a query string with them.
pub(crate) fn is_field(name: &str) -> bool {
    matches!(
        name,
        "summary"
            | "body"
            | "choices"
            | "prompt"
            | "ttl"
            | "link"
            | "urgency"
            | "disposition"
            | "key"
            | "wait"
    ) || situation::NAMES.contains(&name)
        || name.starts_with("metadata.")
}

/// Takes `ours` or `theirs`, whichever is given, and refuses both given
/// with different values.
pub(crate) fn either<T: PartialEq>(
    name: &str,
    ours: Option<T>,
    theirs: Option<T>,
) -> Result<Option<T>, String> {
    match (ours, theirs) {
        (Some(ours), Some(theirs)) if ours != theirs => {
            Err(format!("{name} is given twice with different values"))
        }
        (Some(value), _) | (None, Some(value)) => Ok(Some(value)),
        (None, None) => Ok(None),
    }
}

impl Fields {
    pub(crate) fn merge(self, other: Self) -> Result<Self, String> {
        Ok(Self {
            summary: either("summary", self.summary, other.summary)?,
            body: either("body", self.body, other.body)?,
            choices: either("choices", self.choices, other.choices)?,
            prompt: either("prompt", self.prompt, other.prompt)?,
            ttl: either("ttl", self.ttl, other.ttl)?,
            link: either("link", self.link, other.link)?,
            urgency: either("urgency", self.urgency, other.urgency)?,
            disposition: either("disposition", self.disposition, other.disposition)?,
            key: either("key", self.key, other.key)?,
            metadata: either("metadata", self.metadata, other.metadata)?,
            situation: self.situation.merge(other.situation)?,
        })
    }

    pub(crate) fn into_message(self) -> Result<Message, String> {
        let message = Message {
            summary: self.summary,
            body: self.body,
            choices: self.choices.unwrap_or_default(),
            prompt: self.prompt,
            ttl: self.ttl,
            link: self.link.unwrap_or_default(),
            urgency: self.urgency.unwrap_or_default(),
            disposition: self.disposition,
            key: self.key,
            metadata: self.metadata.unwrap_or_default(),
            attachments: Vec::new(),
        };
        message.validate()?;
        Ok(message)
    }

    /// Fields from name and value pairs, as a form or a query string
    /// carries them. A repeated `choices` or `link` adds one more, and
    /// `metadata.{key}` sets one entry of the metadata.
    pub(crate) fn from_pairs(pairs: &[(String, String)]) -> Result<Self, String> {
        let mut fields = Self::default();
        for (name, value) in pairs {
            let value = value.as_str();
            match name.as_str() {
                "summary" => fields.summary = Some(value.to_owned()),
                "body" => fields.body = Some(value.to_owned()),
                "prompt" => fields.prompt = Some(value.to_owned()),
                "ttl" => fields.ttl = Some(ttl(value)?),
                "urgency" => fields.urgency = Some(Urgency::parse(value)?),
                "disposition" => fields.disposition = Some(Disposition::parse(value)?),
                "key" => fields.key = Some(value.to_owned()),
                "choices" => fields.choices.get_or_insert_default().push(Choice {
                    label: value.to_owned(),
                    description: None,
                    id: None,
                    lasts: None,
                }),
                "link" => fields.link.get_or_insert_default().push(Link {
                    href: value.to_owned(),
                    rel: None,
                    title: None,
                }),
                "wait" => {}
                name if situation::NAMES.contains(&name) => fields.situation.set(name, value)?,
                name => match name.strip_prefix("metadata.") {
                    Some(key) => {
                        fields
                            .metadata
                            .get_or_insert_default()
                            .insert(key.to_owned(), value.to_owned());
                    }
                    None => return Err(format!("{name} is not a field of a message")),
                },
            }
        }
        Ok(fields)
    }

    /// Fields from the headers of the same names. `Choices` is a
    /// Structured Fields list, `Metadata` a Structured Fields dictionary,
    /// and `Link` the header of RFC 8288.
    pub(crate) fn from_headers(headers: &axum::http::HeaderMap) -> Result<Self, String> {
        // A header that is not valid UTF-8 keeps what can be read of it,
        // rather than failing the whole send over one character.
        let text = |name: &str| -> Result<Option<String>, String> {
            Ok(headers
                .get(name)
                .map(|value| String::from_utf8_lossy(value.as_bytes()).trim().to_owned()))
        };
        Ok(Self {
            summary: text("summary")?,
            body: None,
            choices: text("choices")?.map(|value| choices(&value)).transpose()?,
            prompt: text("prompt")?,
            ttl: text("ttl")?.map(|value| ttl(&value)).transpose()?,
            link: text("link")?
                .map(|value| links::parse(&value))
                .transpose()?,
            urgency: text("urgency")?
                .map(|value| Urgency::parse(&value))
                .transpose()?,
            disposition: text("disposition")?
                .map(|value| Disposition::parse(&value))
                .transpose()?,
            key: text("key")?,
            metadata: text("metadata")?
                .map(|value| metadata(&value))
                .transpose()?,
            situation: Situation::from_headers(headers)?,
        })
    }
}

/// A time to live: whole seconds, as RFC 8030 writes it, or a duration
/// such as `1h`, `90m`, or `2d`. A day is 24 hours and a week is 7 days; a
/// month or a year has no fixed length, so neither is one.
pub(crate) fn ttl(value: &str) -> Result<u64, String> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Ok(seconds);
    }
    let span: jiff::Span = value
        .parse()
        .map_err(|_| format!("ttl must be seconds or a duration such as 1h, not {value:?}"))?;
    let seconds = span
        .total(jiff::SpanTotal::from(jiff::Unit::Second).days_are_24_hours())
        .map_err(|_| format!("ttl {value:?} is not a fixed length of time"))?;
    // A duration's seconds are whole numbers, well within u64.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(seconds.max(0.0) as u64)
}

/// A Structured Fields list of labels, strings or tokens.
fn choices(value: &str) -> Result<Vec<Choice>, String> {
    let list: sfv::List = sfv::Parser::new(value)
        .parse()
        .map_err(|error| format!("Choices is not a Structured Fields list: {error}"))?;
    list.into_iter()
        .map(|entry| match entry {
            sfv::ListEntry::Item(item) => text_of(&item.bare_item).ok_or(()),
            sfv::ListEntry::InnerList(_) => Err(()),
        })
        .map(|label| {
            label
                .map(|label| Choice {
                    label,
                    description: None,
                    id: None,
                    lasts: None,
                })
                .map_err(|()| "each choice in Choices must be a string or a token".to_owned())
        })
        .collect()
}

/// A Structured Fields dictionary of strings, tokens, or integers.
fn metadata(value: &str) -> Result<BTreeMap<String, String>, String> {
    let dictionary: sfv::Dictionary = sfv::Parser::new(value)
        .parse()
        .map_err(|error| format!("Metadata is not a Structured Fields dictionary: {error}"))?;
    dictionary
        .into_iter()
        .map(|(key, entry)| {
            let value = match entry {
                sfv::ListEntry::Item(item) => text_of(&item.bare_item),
                sfv::ListEntry::InnerList(_) => None,
            };
            value
                .map(|value| (key.as_str().to_owned(), value))
                .ok_or_else(|| {
                    format!(
                        "Metadata {} must be a string, token, or integer",
                        key.as_str()
                    )
                })
        })
        .collect()
}

fn text_of(item: &sfv::BareItem) -> Option<String> {
    match item {
        sfv::BareItem::String(value) => Some(value.as_str().to_owned()),
        sfv::BareItem::Token(value) => Some(value.as_str().to_owned()),
        sfv::BareItem::Integer(value) => Some(i64::from(*value).to_string()),
        sfv::BareItem::DisplayString(value) => Some(value.clone()),
        _ => None,
    }
}

/// A message as a JSON or YAML body carries it, and as the MCP tools take
/// it. The comments on its fields are the descriptions a model reads.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    /// One short line the notification shows. Say what you need, plainly.
    summary: Option<String>,
    /// Markdown with the context the recipient needs to decide: what you
    /// found, what you plan to do, and what each choice would lead to.
    body: Option<String>,
    /// The answers to choose from: each a short label, or an object with a
    /// label, a Markdown description, and an id the reply names.
    choices: Option<Vec<ChoiceDocument>>,
    /// Asks for a typed answer; its value is the text box's prompt, and it
    /// may be empty.
    prompt: Option<String>,
    /// How long the message stays open: seconds, or a duration such as 1h.
    /// For an ongoing message it is the lease, renewed by each send. A
    /// send without ttl or until keeps the one before; a start without
    /// either gets the server's default, 7 days.
    ttl: Option<TtlDocument>,
    /// Links that go with the message: each a URL, or an object with an
    /// href, a rel, and a title the recipient sees as the link's label.
    link: Option<Vec<LinkDocument>>,
    /// How urgently to deliver it: very-low, low, normal, high, or urgent.
    /// An urgent message is for a person who may be asleep: it is shown
    /// again 5, 15, and 30 minutes after it arrives while nobody has read
    /// or answered it.
    urgency: Option<Urgency>,
    /// What kind of news it is, which the recipient sees as a badge on your
    /// picture: problem for something that is wrong, resolved for a
    /// problem that has ended, question for something that needs an
    /// answer, or informational for anything else. Without one, a message
    /// with choices or a prompt is a question and any other is
    /// informational.
    disposition: Option<Disposition>,
    /// Names what the message is about, such as an alert's fingerprint. A
    /// later send with the same key, from you to the same recipient,
    /// replaces an open message, or updates an open ongoing one.
    key: Option<String>,
    /// Your own data, returned with the outcome and never shown to the
    /// recipient, such as the id of the session that asked.
    metadata: Option<BTreeMap<String, String>>,
    /// Images to show with the message: PNG, JPEG, GIF, or WebP, each with
    /// a name and its bytes in base64. The body shows one inline by naming
    /// it, as ![the graph](graph.png).
    attachments: Option<Vec<AttachmentDocument>>,
    /// true for a situation that lasts, such as an outage. Each later send
    /// with its key replaces the message and renews the lease, and rings
    /// only if its urgency rises. It ends by end, or when the lease runs
    /// out.
    ongoing: Option<bool>,
    /// true ends the ongoing message under key, keeping each field this
    /// send leaves out. A problem ends as resolved.
    end: Option<bool>,
    /// When the situation began, such as 2026-12-04T14:02:00Z. A send
    /// with an older started than the open one's is ignored.
    started: Option<String>,
    /// A known end, such as 2026-12-04T15:00:00Z, which is the lease; a
    /// later until extends it. Give ttl or until, not both.
    until: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct AttachmentDocument {
    name: String,
    /// The image's bytes, in base64.
    data: String,
}

impl Document {
    /// Takes the document's attachments out, decoded, leaving its fields.
    pub(crate) fn take_attachments(&mut self) -> Result<Vec<Attachment>, String> {
        self.attachments
            .take()
            .unwrap_or_default()
            .into_iter()
            .map(|attachment| {
                let bytes = STANDARD
                    .decode(attachment.data.trim())
                    .map_err(|_| format!("the data of {} is not base64", attachment.name))?;
                Ok(Attachment {
                    name: attachment.name,
                    bytes: bytes.into(),
                })
            })
            .collect()
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum ChoiceDocument {
    Label(String),
    Choice(Choice),
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum TtlDocument {
    Seconds(u64),
    Duration(String),
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum LinkDocument {
    Href(String),
    Link(Link),
}

impl TryFrom<Document> for Fields {
    type Error = String;

    fn try_from(document: Document) -> Result<Self, String> {
        Ok(Self {
            summary: document.summary,
            body: document.body,
            choices: document.choices.map(|choices| {
                choices
                    .into_iter()
                    .map(|choice| match choice {
                        ChoiceDocument::Label(label) => Choice {
                            label,
                            description: None,
                            id: None,
                            lasts: None,
                        },
                        ChoiceDocument::Choice(choice) => choice,
                    })
                    .collect()
            }),
            prompt: document.prompt,
            ttl: document
                .ttl
                .map(|ttl_document| match ttl_document {
                    TtlDocument::Seconds(seconds) => Ok(seconds),
                    TtlDocument::Duration(duration) => ttl(&duration),
                })
                .transpose()?,
            link: document.link.map(|links| {
                links
                    .into_iter()
                    .map(|link| match link {
                        LinkDocument::Href(href) => Link {
                            href,
                            rel: None,
                            title: None,
                        },
                        LinkDocument::Link(link) => link,
                    })
                    .collect()
            }),
            urgency: document.urgency,
            disposition: document.disposition,
            key: document.key,
            metadata: document.metadata,
            situation: Situation {
                ongoing: document.ongoing,
                end: document.end,
                started: document
                    .started
                    .map(|started| situation::time("started", &started))
                    .transpose()?,
                until: document
                    .until
                    .map(|until| situation::time("until", &until))
                    .transpose()?,
            },
        })
    }
}
