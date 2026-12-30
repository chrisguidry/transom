//! What the inbox says of an exchange's answer: who answered, and what,
//! and whether that is news to the viewer, who asked.

use serde_json::Value;

use super::markdown;
use super::pages::{Party, text};

/// The longest answer a row shows, in characters.
const SAID: usize = 120;

/// Whether someone else's answer to what `me` asked is still unread.
pub(crate) fn unread(exchange: &Value, me: &str) -> bool {
    exchange["from"] == me
        && exchange["read"] == false
        && exchange["reply"].is_object()
        && exchange["reply"]["by"] != me
}

/// When the answer came.
pub(crate) fn at(exchange: &Value) -> String {
    text(&exchange["reply"]["at"])
}

/// Who answered.
pub(crate) fn by(exchange: &Value) -> Party {
    Party::of(&exchange["reply"], "by")
}

/// Who answered and what: `You answered: Restart`, or `Anna answered:
/// Leave it`, by the choice's label, or the first line of the text when
/// there is no choice.
pub(crate) fn answered(exchange: &Value, me: &str) -> String {
    let reply = &exchange["reply"];
    let who = if reply["by"] == me {
        "You".to_owned()
    } else {
        by(exchange).name
    };
    let said = reply["choice"].as_str().map_or_else(
        || {
            let line = markdown::first_line(reply["text"].as_str().unwrap_or_default());
            clip(line.trim(), SAID)
        },
        |key| {
            exchange["message"]["choices"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|choice| {
                    choice["id"] == key || (choice["id"].is_null() && choice["label"] == key)
                })
                .map_or_else(|| key.to_owned(), |choice| text(&choice["label"]))
        },
    );
    format!("{who} answered: {said}")
}

/// `line` cut to `most` characters, with an ellipsis after what is left.
pub(crate) fn clip(line: &str, most: usize) -> String {
    let mut clipped: String = line.chars().take(most).collect();
    if line.chars().count() > most {
        clipped.push('…');
    }
    clipped
}
