//! The message: the sender's leg of an exchange, and the rules a message
//! must follow whichever form it arrived in.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How urgently to deliver a message: the values of the Web Push
/// protocol's `Urgency` header (RFC 8030), and `urgent` above them, for a
/// message that should reach a person who is asleep or in a meeting.
/// The levels order from least to most urgent, as they are declared.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Deserialize,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Urgency {
    VeryLow,
    Low,
    #[default]
    Normal,
    High,
    Urgent,
}

impl Urgency {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "very-low" => Ok(Self::VeryLow),
            "low" => Ok(Self::Low),
            "normal" => Ok(Self::Normal),
            "high" => Ok(Self::High),
            "urgent" => Ok(Self::Urgent),
            _ => Err(format!(
                "urgency must be very-low, low, normal, high, or urgent, not {value:?}"
            )),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::VeryLow => "very-low",
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    /// The value of the Web Push `Urgency` header, which has no level
    /// above `high`.
    pub(crate) fn web_push(self) -> &'static str {
        match self {
            Self::Urgent => "high",
            other => other.as_str(),
        }
    }
}

/// What kind of news a message is, which a client draws as a badge on the
/// sender's picture so a person can scan a list of messages. It is
/// separate from the urgency: a recovery is good news whether it arrives
/// silently or rings.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Disposition {
    Informational,
    Problem,
    Resolved,
    Question,
}

impl Disposition {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "informational" => Ok(Self::Informational),
            "problem" => Ok(Self::Problem),
            "resolved" => Ok(Self::Resolved),
            "question" => Ok(Self::Question),
            _ => Err(format!(
                "disposition must be informational, problem, resolved, or question, not {value:?}"
            )),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Informational => "informational",
            Self::Problem => "problem",
            Self::Resolved => "resolved",
            Self::Question => "question",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub(crate) struct Choice {
    pub(crate) label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) id: Option<String>,
    /// On an ongoing message, how long a reply with this choice holds,
    /// such as 1h, before the question waits again.
    #[serde(
        rename = "for",
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "seconds"
    )]
    #[schemars(with = "Option<super::fields::TtlDocument>")]
    pub(crate) lasts: Option<u64>,
}

/// A number of seconds, or a duration such as `1h`, as `ttl` takes them.
fn seconds<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Seconds(u64),
        Duration(String),
    }
    match Given::deserialize(deserializer)? {
        Given::Seconds(seconds) => Ok(Some(seconds)),
        Given::Duration(duration) => super::fields::ttl(&duration)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

impl Choice {
    /// What a reply names this choice by: its id, or its label without one.
    pub(crate) fn key(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.label)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub(crate) struct Link {
    pub(crate) href: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rel: Option<String>,
    /// The label a client shows for the link, such as "View run".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct Message {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) body: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) choices: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ttl: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) link: Vec<Link>,
    #[serde(default)]
    pub(crate) urgency: Urgency,
    /// The disposition the sender gave. [`Message::disposition`] is the
    /// one a client draws.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) disposition: Option<Disposition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) key: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) metadata: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) attachments: Vec<super::attachments::Attached>,
}

impl Message {
    /// A message with choices or a prompt asks for a reply.
    pub(crate) fn is_question(&self) -> bool {
        !self.choices.is_empty() || self.prompt.is_some()
    }

    /// The message's disposition: the one its sender gave, or else
    /// `question` for a question and `informational` for anything else.
    /// A sender's own disposition wins, so an alert that offers a silence
    /// as a choice is still a problem.
    pub(crate) fn disposition(&self) -> Disposition {
        self.disposition.unwrap_or(if self.is_question() {
            Disposition::Question
        } else {
            Disposition::Informational
        })
    }

    /// Checks the rules every message follows, whatever form it came in.
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.summary.as_deref().is_none_or(str::is_empty)
            && self.body.as_deref().is_none_or(str::is_empty)
        {
            return Err("a message needs a summary or a body".to_owned());
        }
        let mut keys = std::collections::HashSet::new();
        for choice in &self.choices {
            if choice.label.is_empty() {
                return Err("every choice needs a label".to_owned());
            }
            if !keys.insert(choice.key()) {
                return Err(format!("two choices are both {:?}", choice.key()));
            }
            if choice.lasts == Some(0) {
                return Err("a choice's for must be at least one second".to_owned());
            }
        }
        if self.ttl == Some(0) {
            return Err("ttl must be at least one second".to_owned());
        }
        if self.key.as_deref() == Some("") {
            return Err("a key must not be empty".to_owned());
        }
        for link in &self.link {
            let scheme = url::Url::parse(&link.href)
                .map(|url| url.scheme().to_owned())
                .map_err(|error| format!("{:?} is not a URL: {error}", link.href))?;
            if scheme != "https" && scheme != "http" {
                return Err(format!("{:?} is not an http or https URL", link.href));
            }
        }
        Ok(())
    }

    /// The message without the sender's metadata, as anyone but the sender
    /// sees it.
    pub(crate) fn for_recipient(&self) -> Self {
        Self {
            metadata: BTreeMap::new(),
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, Disposition, Link, Message, Urgency};

    fn message() -> Message {
        Message {
            summary: Some("Restart postgres?".to_owned()),
            body: None,
            choices: vec![],
            prompt: None,
            ttl: None,
            link: vec![],
            urgency: Urgency::Normal,
            disposition: None,
            key: None,
            metadata: std::collections::BTreeMap::new(),
            attachments: vec![],
        }
    }

    fn choice(label: &str, id: Option<&str>) -> Choice {
        Choice {
            label: label.to_owned(),
            description: None,
            id: id.map(str::to_owned),
            lasts: None,
        }
    }

    #[test]
    fn a_message_with_choices_or_a_prompt_is_a_question() {
        let notification = message();
        let with_choices = Message {
            choices: vec![choice("Restart", None)],
            ..message()
        };
        let with_prompt = Message {
            prompt: Some(String::new()),
            ..message()
        };
        assert_eq!(
            [&notification, &with_choices, &with_prompt].map(Message::is_question),
            [false, true, true]
        );
    }

    #[test]
    fn parses_dispositions() {
        let names = ["informational", "problem", "resolved", "question"];
        let parsed = names.map(|value| Disposition::parse(value).unwrap());
        assert_eq!(
            parsed,
            [
                Disposition::Informational,
                Disposition::Problem,
                Disposition::Resolved,
                Disposition::Question
            ]
        );
        assert_eq!(parsed.map(Disposition::as_str), names);
        assert!(Disposition::parse("warning").is_err());
    }

    #[test]
    fn a_message_without_a_disposition_is_a_question_or_informational() {
        let question = Message {
            choices: vec![choice("Restart", None)],
            ..message()
        };
        let alert = Message {
            disposition: Some(Disposition::Problem),
            ..question.clone()
        };
        assert_eq!(
            [&message(), &question, &alert].map(Message::disposition),
            [
                Disposition::Informational,
                Disposition::Question,
                Disposition::Problem
            ]
        );
    }

    #[test]
    fn accepts_a_valid_message() {
        let valid = Message {
            choices: vec![choice("Restart", Some("restart")), choice("Leave it", None)],
            ttl: Some(60),
            link: vec![Link {
                href: "https://grafana.example.com/d/disk".to_owned(),
                rel: Some("related".to_owned()),
                title: Some("Disk".to_owned()),
            }],
            key: Some("disk".to_owned()),
            ..message()
        };
        assert_eq!(valid.validate(), Ok(()));
    }

    #[test]
    fn rejects_invalid_messages() {
        let link = |href: &str| Link {
            href: href.to_owned(),
            rel: None,
            title: None,
        };
        let invalid = [
            Message {
                summary: None,
                ..message()
            },
            Message {
                summary: Some(String::new()),
                body: Some(String::new()),
                ..message()
            },
            Message {
                choices: vec![choice("", None)],
                ..message()
            },
            Message {
                choices: vec![choice("Restart", Some("go")), choice("Go", Some("go"))],
                ..message()
            },
            Message {
                ttl: Some(0),
                ..message()
            },
            Message {
                key: Some(String::new()),
                ..message()
            },
            Message {
                link: vec![link("not a url")],
                ..message()
            },
            Message {
                link: vec![link("javascript:alert(1)")],
                ..message()
            },
        ];
        for message in invalid {
            assert!(message.validate().is_err(), "{message:?}");
        }
    }

    #[test]
    fn hides_the_metadata_from_recipients() {
        let mut sent = message();
        sent.metadata.insert("session".to_owned(), "abc".to_owned());
        assert!(sent.for_recipient().metadata.is_empty());
    }

    #[test]
    fn parses_urgencies() {
        assert_eq!(
            ["very-low", "low", "normal", "high", "urgent"]
                .map(|value| Urgency::parse(value).unwrap()),
            [
                Urgency::VeryLow,
                Urgency::Low,
                Urgency::Normal,
                Urgency::High,
                Urgency::Urgent
            ]
        );
        assert!(Urgency::parse("critical").is_err());
    }

    #[test]
    fn web_push_sends_urgent_as_high() {
        assert_eq!(
            [
                Urgency::VeryLow,
                Urgency::Low,
                Urgency::Normal,
                Urgency::High,
                Urgency::Urgent
            ]
            .map(Urgency::web_push),
            ["very-low", "low", "normal", "high", "high"]
        );
    }
}
