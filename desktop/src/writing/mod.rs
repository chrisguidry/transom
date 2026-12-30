//! A message this person writes: whom it is to, what it says, and
//! whether it asks for an answer. The outbox keeps it until the server
//! has it.

pub mod drafts;
pub mod screen;
mod sending;
pub mod widgets;

use aws_lc_rs::rand;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::exchange::describe;
use crate::groups;
use crate::sync::client::Identity;

/// A message written here that the server does not have yet, as far as
/// this device knows.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Message {
    /// Drawn once, and sent with every try, so the server makes one
    /// exchange of them however many reach it.
    pub key: String,
    /// The recipient's handle, with its `@`.
    pub to: String,
    pub body: String,
    /// Whether it asks for an answer, or only tells.
    pub ask: bool,
    /// Why the server refused it. A refused message is not sent again; it
    /// stays for the person to change or drop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// Whether a try to send it failed. The server may have taken it all
    /// the same, since only the answer may have been lost.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tried: bool,
}

impl Message {
    /// A message of its own to the name `typed`, or `None` while it lacks
    /// a name or anything to say.
    pub fn new(typed: &str, body: &str, ask: bool) -> Option<Self> {
        let mut key = [0u8; 16];
        rand::fill(&mut key).expect("the system gives random bytes");
        let body = body.trim();
        Some(Self {
            key: URL_SAFE_NO_PAD.encode(key),
            to: handle(typed)?,
            body: (!body.is_empty()).then(|| body.to_owned())?,
            ask,
            refused: None,
            tried: false,
        })
    }

    /// This message as the person changed it, or `None` when they changed
    /// nothing. It keeps what it had of a part they emptied.
    pub fn changed(&self, typed: &str, body: &str, ask: bool) -> Option<Self> {
        let body = body.trim();
        let mut changed = self.clone();
        changed.to = handle(typed).unwrap_or(changed.to);
        if !body.is_empty() {
            body.clone_into(&mut changed.body);
        }
        changed.ask = ask;
        (changed != *self).then_some(changed)
    }

    /// What a list calls it, which is its first line.
    pub fn title(&self) -> String {
        describe::called(&self.body)
    }

    /// Whom it is to and where it stands, as its row says it: `To @claude
    /// · Not sent yet`.
    pub fn standing(&self) -> String {
        match &self.refused {
            Some(reason) => format!("To {} · {}", self.to, not_sent(reason)),
            None => format!("To {} · Not sent yet", self.to),
        }
    }
}

/// That the server refused a message, and why.
pub fn not_sent(reason: &str) -> String {
    format!("Not sent: {reason}")
}

/// The handle in what a person typed. Every name is in lowercase.
fn handle(typed: &str) -> Option<String> {
    groups::handle(&typed.to_lowercase())
}

/// What the page shows under a name as it is typed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Narrowed {
    /// The contacts that what is typed could mean, by their places. Once
    /// it is one of them, none.
    pub shown: Vec<usize>,
    /// The contact that is typed in full.
    pub chosen: Option<usize>,
    /// What to say of a name that is no contact's.
    pub note: Option<String>,
}

/// How many contacts show before anything is typed: those last written to,
/// so the message is not a long way down.
const FIRST_CONTACTS: usize = 8;

/// What `typed` could mean among `contacts`. `named` says the person has
/// gone on from the name, so a name that is no contact's is what they
/// meant.
pub fn narrow(contacts: &[Identity], typed: &str, named: bool) -> Narrowed {
    let handle = handle(typed);
    let name = handle.as_deref().map_or("", |handle| &handle[1..]);
    let chosen = contacts.iter().position(|contact| contact.name == name);
    if chosen.is_some() {
        return Narrowed {
            chosen,
            ..Narrowed::default()
        };
    }
    let means = |contact: &Identity| {
        let called = contact.display_name.as_deref().unwrap_or_default();
        contact.name.contains(name) || called.to_lowercase().contains(name)
    };
    let shown: Vec<usize> = (0..contacts.len())
        .filter(|&place| means(&contacts[place]))
        .take(if name.is_empty() {
            FIRST_CONTACTS
        } else {
            contacts.len()
        })
        .collect();
    // transom asks a stranger first, and holds the message until then.
    let note = handle
        .filter(|_| named || shown.is_empty())
        .map(|to| format!("If {to} has not allowed you, your message waits until they do."));
    Narrowed {
        shown,
        chosen,
        note,
    }
}

#[cfg(test)]
mod tests;
