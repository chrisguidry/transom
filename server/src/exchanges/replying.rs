//! Whether an exchange waits on its viewer, and whether the viewer may
//! reply to it. The view carries both, so the web UI and the apps draw the
//! same inbox and the same reply box from one rule.

use super::records::{Exchange, State};

/// Whether `exchange` waits on `viewer`: an open question someone else
/// asked, which asks for an answer rather than offering actions, and whose
/// current revision has no reply. A question with a prompt asks for one.
/// One that is not ongoing and has only choices asks for one too, but one
/// with choices and links, and no prompt, is an alert whose choices are
/// actions, such as Silence beside a dashboard: nothing breaks if no one
/// takes them. An ongoing exchange offers its choices as actions on a
/// situation that goes on without them, so only a prompt makes it wait.
pub(crate) fn waits_on(exchange: &Exchange, viewer: &str) -> bool {
    let message = &exchange.message;
    let asks = if exchange.lasting.is_some() {
        message.prompt.is_some()
    } else {
        message.prompt.is_some() || message.link.is_empty()
    };
    message.is_question()
        && exchange.state == State::Open
        && !exchange.answered()
        && exchange.sender != viewer
        && asks
}

/// Whether a viewer may reply to `exchange`: it is an open question, the
/// viewer is one of its `recipient`s, and its current revision has no
/// reply.
pub(crate) fn replyable(exchange: &Exchange, recipient: bool) -> bool {
    recipient
        && exchange.state == State::Open
        && exchange.message.is_question()
        && !exchange.answered()
}
