use super::*;
use crate::sync::client::Kind;

fn contact(name: &str, display_name: Option<&str>) -> Identity {
    Identity {
        name: name.to_owned(),
        kind: Kind::Individual,
        display_name: display_name.map(str::to_owned),
        picture: None,
    }
}

fn contacts() -> Vec<Identity> {
    vec![
        contact("review-bot", Some("Review bot")),
        contact("release-bot", Some("Shipping")),
        contact("scout", None),
    ]
}

#[test]
fn a_message_needs_a_name_and_something_to_say() {
    assert_eq!(Message::new("", "Hello", true), None);
    assert_eq!(Message::new(" @ ", "Hello", true), None);
    assert_eq!(Message::new("scout", " \n", true), None);
    let message = Message::new(" Scout ", "Hello\n", false).unwrap();
    assert_eq!(
        (message.to.as_str(), message.body.as_str(), message.ask),
        ("@scout", "Hello", false)
    );
}

#[test]
fn each_message_draws_a_key_the_server_takes() {
    let keys = [(); 2].map(|()| Message::new("scout", "Hello", true).unwrap().key);
    assert_ne!(keys[0], keys[1]);
    assert_eq!(keys[0].len(), 22);
    assert!(keys[0].is_ascii());
}

#[test]
fn a_message_is_called_by_its_first_line_and_says_where_it_stands() {
    let mut message = Message::new("scout", "**Lunch** on Friday?\n\nAt noon.", true).unwrap();
    assert_eq!(message.title(), "Lunch on Friday?");
    assert_eq!(message.standing(), "To @scout · Not sent yet");
    message.refused = Some("no one is named scout".to_owned());
    assert_eq!(
        message.standing(),
        "To @scout · Not sent: no one is named scout"
    );
}

#[test]
fn a_name_narrows_the_contacts_as_it_is_typed() {
    let cases = [
        ("", vec![0, 1, 2]),
        ("re", vec![0, 1]),
        ("@REV", vec![0]),
        ("ship", vec![1]),
    ];
    for (typed, shown) in cases {
        let narrowed = narrow(&contacts(), typed, false);
        assert_eq!(
            (narrowed.shown, narrowed.chosen, narrowed.note),
            (shown, None, None),
            "{typed}"
        );
    }
}

#[test]
fn a_contacts_whole_name_chooses_it() {
    let chosen = Narrowed {
        chosen: Some(2),
        ..Narrowed::default()
    };
    assert_eq!(narrow(&contacts(), "@Scout", true), chosen);
}

#[test]
fn a_name_that_is_no_contacts_says_what_happens_to_the_message() {
    let note = Some("If @sam has not allowed you, your message waits until they do.".to_owned());
    assert_eq!(narrow(&contacts(), "sam", false).note, note);
    let begun = narrow(&contacts(), "re", true);
    assert_eq!(
        begun.note.as_deref(),
        Some("If @re has not allowed you, your message waits until they do.")
    );
    assert_eq!(narrow(&[], "", true), Narrowed::default());
}

#[test]
fn a_few_contacts_show_until_something_is_typed() {
    let many: Vec<Identity> = (0..12)
        .map(|n| contact(&format!("bot-{n}"), None))
        .collect();
    assert_eq!(narrow(&many, "", false).shown, (0..8).collect::<Vec<_>>());
    assert_eq!(narrow(&many, " @", false).shown.len(), 8);
    assert_eq!(narrow(&many, "bot", false).shown.len(), 12);
}

#[test]
fn a_changed_message_keeps_what_was_emptied() {
    let message = Message::new("scout", "Hello", true).unwrap();
    let changed = |to: &str, body: &str| Message {
        to: to.to_owned(),
        body: body.to_owned(),
        ..message.clone()
    };
    assert_eq!(message.changed("Scout", "Hello\n", true), None);
    assert_eq!(message.changed(" ", "", true), None);
    assert_eq!(
        message.changed("dana", " ", true),
        Some(changed("@dana", "Hello"))
    );
    assert_eq!(
        message.changed("", "Hello again", true),
        Some(changed("@scout", "Hello again"))
    );
    assert!(!message.changed("scout", "Hello", false).unwrap().ask);
}
