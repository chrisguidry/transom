//! Which notifications the desktop should show, decided from the inbox.
//! A notification is one view of an exchange: it is posted when an
//! exchange this person received is open and unread, and withdrawn when
//! the exchange closes, is read on any device, or leaves the inbox. An
//! ongoing exchange's notification follows its revisions: one that the
//! server says sounded posts it again, and any other only redraws a
//! notification that still shows, as does its end. What this person asked
//! has one once someone answers, until they read the answer.

mod answered;
pub mod freedesktop;
mod posted;

use std::future::Future;

use crate::exchange::describe;
use crate::exchange::{Exchange, Urgency};
use crate::inbox::Entry;

pub use posted::{Posted, Step};

/// The most buttons a notification carries. GNOME Shell shows three and
/// drops the rest.
const BUTTONS: usize = 3;

/// What a button, or a click on the notification itself, asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Read it, and stop an urgent message repeating.
    GotIt,
    /// Reply with the choice of this key.
    Choice(String),
    /// Open the exchange, to choose among more choices than fit.
    Answer,
    /// Open the exchange with its text box ready.
    Reply,
    /// Open this address in the browser.
    Link(String),
    /// Open the exchange: a click on the notification's body.
    Open,
}

impl Action {
    /// The action as the notification server passes it back.
    pub fn key(&self) -> String {
        match self {
            Self::GotIt => "got-it".to_owned(),
            Self::Choice(key) => format!("choice:{key}"),
            Self::Answer => "answer".to_owned(),
            Self::Reply => "reply".to_owned(),
            Self::Link(href) => format!("link:{href}"),
            Self::Open => "default".to_owned(),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "got-it" => Self::GotIt,
            "answer" => Self::Answer,
            "reply" => Self::Reply,
            "default" => Self::Open,
            _ => match key.split_once(':')? {
                ("choice", key) => Self::Choice(key.to_owned()),
                ("link", href) => Self::Link(href.to_owned()),
                _ => return None,
            },
        })
    }
}

/// One notification, as any desktop could show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    /// What the notification is about: an exchange's id, `lost:` and
    /// the id for an answer that was not used, or `SIGNED_OUT`.
    pub tag: String,
    /// The sender, or who replied.
    pub title: String,
    /// The summary, and the start of the body under it.
    pub summary: String,
    pub body: String,
    pub urgency: Urgency,
    /// Whether to sound and show a banner again, or to change what is
    /// already shown without either.
    pub alert: bool,
    /// Whether only to change a notification that still shows. One the
    /// person dismissed, or the desktop closed, stays closed.
    pub redraw: bool,
    pub buttons: Vec<(Action, String)>,
    /// Their picture, as the server gives its URL.
    pub picture: Option<String>,
    /// A file holding that picture, once it has been fetched.
    pub icon: Option<std::path::PathBuf>,
    /// The tag of a notification this one takes the place of.
    pub replaces: Option<String>,
}

/// What a person did with a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// They pressed a button or the notification itself. `token` lets a
    /// window take the focus on their behalf.
    Invoked {
        tag: String,
        action: Action,
        token: Option<String>,
    },
    /// They dismissed it.
    Dismissed { tag: String },
}

/// The desktop's notifications. The app has one implementation, the
/// freedesktop notification service, and this is where a second would
/// fit, such as the desktop portal's.
pub trait Notifier: Send + Sync + 'static {
    /// Shows `notification`, in place of the one with the same tag if
    /// one is showing.
    fn show(&self, notification: Notification) -> impl Future<Output = ()> + Send;

    /// Takes down the notification with `tag`, if one is showing.
    fn withdraw(&self, tag: &str) -> impl Future<Output = ()> + Send;
}

/// A desktop without a notification service shows nothing.
impl<N: Notifier> Notifier for Option<N> {
    async fn show(&self, notification: Notification) {
        if let Some(notifier) = self {
            notifier.show(notification).await;
        }
    }

    async fn withdraw(&self, tag: &str) {
        if let Some(notifier) = self {
            notifier.withdraw(tag).await;
        }
    }
}

/// The buttons of `exchange`'s notification, three at most, by what the
/// message asks. An urgent message leads with Got it. A question with a
/// prompt has Reply…, and its choices beside it when all of them fit;
/// without a prompt, each choice is a button, or Answer… opens the
/// exchange when they do not all fit. Then the links, each by its title.
/// An alert whose choices sit beside links leads with its first link.
pub fn buttons(exchange: &Exchange) -> Vec<(Action, String)> {
    let message = &exchange.message;
    let mut buttons = Vec::new();
    // A revision someone already answered asks nothing until a later
    // one asks again.
    let answered = exchange.replyable == Some(false);
    let (choices, prompt) = if answered {
        (&[][..], None)
    } else {
        (&message.choices[..], message.prompt.as_deref())
    };
    if message.urgency == Urgency::Urgent {
        buttons.push((Action::GotIt, "Got it".to_owned()));
    }
    let mut links: Vec<(Action, String)> = message
        .links
        .iter()
        .map(|link| (Action::Link(link.href.clone()), link.label().to_owned()))
        .collect();
    if !links.is_empty() && !choices.is_empty() && prompt.is_none() {
        buttons.push(links.remove(0));
    }
    let choices: Vec<(Action, String)> = choices
        .iter()
        .map(|choice| {
            (
                Action::Choice(choice.key().to_owned()),
                choice.label.clone(),
            )
        })
        .collect();
    let room = BUTTONS.saturating_sub(buttons.len());
    if prompt.is_some() {
        buttons.push((Action::Reply, "Reply…".to_owned()));
        if choices.len() < room {
            buttons.extend(choices);
        }
    } else if choices.len() <= room {
        buttons.extend(choices);
    } else {
        buttons.push((Action::Answer, "Answer…".to_owned()));
    }
    buttons.extend(links);
    buttons.truncate(BUTTONS);
    buttons
}

fn notification(exchange: &Exchange, alert: bool, replaces: Option<String>) -> Notification {
    Notification {
        tag: exchange.id.clone(),
        title: exchange.sender().to_owned(),
        summary: describe::title(exchange),
        body: describe::excerpt(exchange),
        urgency: exchange.message.urgency,
        alert,
        redraw: false,
        buttons: buttons(exchange),
        picture: exchange.from_picture.clone(),
        icon: None,
        replaces,
    }
}

/// `exchange`'s notification drawn again in place, quietly, for a
/// revision that made no sound.
fn redrawn(exchange: &Exchange) -> Notification {
    Notification {
        redraw: true,
        ..notification(exchange, false, None)
    }
}

/// The notification of an ongoing exchange that ended, drawn in place of
/// the one that still shows: how it ended, and no buttons, since there
/// is nothing left to do.
fn ended(exchange: &Exchange) -> Notification {
    Notification {
        body: describe::ending(exchange).unwrap_or_default(),
        urgency: Urgency::Normal,
        buttons: Vec::new(),
        ..redrawn(exchange)
    }
}

/// The notification that says an answer made outside a window was not
/// used.
pub fn lost(entry: &Entry, said: String) -> Notification {
    Notification {
        tag: format!("lost:{}", entry.exchange.id),
        title: entry.exchange.sender().to_owned(),
        summary: describe::title(&entry.exchange),
        body: said,
        urgency: Urgency::Normal,
        alert: true,
        redraw: false,
        buttons: Vec::new(),
        picture: entry.exchange.from_picture.clone(),
        icon: None,
        replaces: None,
    }
}

/// The tag of the notification that says the server ended the session.
pub const SIGNED_OUT: &str = "signed-out";

/// The notification that says the server ended the session, and how
/// many `replies` and `messages` queued here were dropped with it.
pub fn signed_out(replies: usize, messages: usize) -> Notification {
    let dropped = |count: usize, one: &str, many: &str| match count {
        0 => None,
        1 => Some(format!("1 {one} wasn't sent.")),
        count => Some(format!("{count} {many} weren't sent.")),
    };
    let replies = dropped(replies, "reply", "replies");
    let messages = dropped(messages, "message", "messages");
    let body: Vec<String> = replies.into_iter().chain(messages).collect();
    let body = body.join(" ");
    Notification {
        tag: SIGNED_OUT.to_owned(),
        title: "transom signed you out".to_owned(),
        summary: "Sign in again to get your notifications.".to_owned(),
        body,
        urgency: Urgency::Normal,
        alert: true,
        redraw: false,
        buttons: Vec::new(),
        picture: None,
        icon: None,
        replaces: None,
    }
}

#[cfg(test)]
mod tests;
