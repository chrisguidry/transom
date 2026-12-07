//! Whether an exchange waits on its viewer, and whether the viewer may
//! reply to it. The view carries both, so the web UI and the apps draw the
//! same inbox and the same reply box from one rule.

use super::records::{Exchange, State};

/// Whether `exchange` waits on `viewer`: an open question someone else
/// asked, which asks for an answer rather than offering actions. A
/// question with a prompt asks for one, and so does one with only
/// choices. One with choices and links, and no prompt, is an alert whose
/// choices are actions, such as Silence beside a dashboard: nothing breaks
/// if no one takes them.
pub(crate) fn waits_on(exchange: &Exchange, viewer: &str) -> bool {
    let message = &exchange.message;
    message.is_question()
        && exchange.state == State::Open
        && exchange.sender != viewer
        && (message.prompt.is_some() || message.link.is_empty())
}

/// Whether a viewer may reply to `exchange`: it is open, and the viewer
/// is one of its `recipient`s.
pub(crate) fn replyable(exchange: &Exchange, recipient: bool) -> bool {
    recipient && exchange.state == State::Open
}
