//! The messages that are not sent, as the inbox lists them, and parts of
//! the New message page.

use std::rc::Rc;

use adw::prelude::*;

use super::Message;
use super::screen::Start;
use crate::account::Command;
use crate::pictures::widgets::avatar;
use crate::sync::client::Identity;
use crate::window::{self, Shell};

/// What a person reads before they drop a message that a try to send
/// failed.
const TRIED: &str = "A try to send it failed, and the server may have taken it all the same. If you drop it, this computer stops trying.";

/// A list of `messages`, each of which opens on the page it was written
/// on. One the server refused offers to change it or drop it.
pub fn unsent(shell: &Rc<Shell>, messages: &[Message]) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("exchanges");
    for message in messages {
        list.append(&row(shell, message));
    }
    let (opening, messages) = (shell.clone(), messages.to_vec());
    list.connect_row_activated(move |_, row| {
        let place = usize::try_from(row.index()).unwrap_or(usize::MAX);
        if let Some(message) = messages.get(place) {
            opening.open_writing(Start::Kept(message.clone()));
        }
    });
    list
}

fn row(shell: &Rc<Shell>, message: &Message) -> gtk::Box {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    row.add_css_class("entry-row");
    row.add_css_class("full");
    let title = gtk::Label::builder()
        .label(message.title())
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    title.add_css_class("summary");
    row.append(&title);
    let standing = window::text(&message.standing(), &["meta", "unsent"]);
    row.append(&standing);
    if message.refused.is_some() {
        standing.add_css_class("refused");
        let actions = gtk::Box::builder().spacing(8).margin_top(8).build();
        let change = window::button("Change", &[]);
        let (changing, kept) = (shell.clone(), message.clone());
        change.connect_clicked(move |_| changing.open_writing(Start::Kept(kept.clone())));
        let drop = window::button("Drop", &["quiet"]);
        let (dropping, key) = (shell.clone(), message.key.clone());
        drop.connect_clicked(move |_| dropping.send(Command::Drop(key.clone())));
        actions.append(&change);
        actions.append(&drop);
        row.append(&actions);
    }
    row
}

/// A contact's row, whose widget name is the contact's handle.
pub fn contact(shell: &Rc<Shell>, contact: &Identity) -> gtk::ListBoxRow {
    let line = gtk::Box::builder().spacing(6).build();
    let picture = portrait(shell, contact);
    picture.set_margin_end(6);
    line.append(&picture);
    let handle = format!("@{}", contact.name);
    let name = contact.display_name.as_deref().unwrap_or(&handle);
    line.append(&gtk::Label::new(Some(name)));
    if contact.display_name.is_some() {
        let handle = gtk::Label::new(Some(&format!("({handle})")));
        handle.add_css_class("meta");
        line.append(&handle);
    }
    gtk::ListBoxRow::builder().name(handle).child(&line).build()
}

pub fn portrait(shell: &Rc<Shell>, contact: &Identity) -> gtk::Overlay {
    let name = contact.display_name.as_deref().unwrap_or(&contact.name);
    avatar(shell, name, contact.picture.as_deref(), 32, None)
}

/// What the page of a message that a try to send failed offers, hidden:
/// a button that drops it, under what that does.
pub fn droppable() -> (gtk::Box, gtk::Button) {
    let tried = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_top(8)
        .visible(false)
        .build();
    tried.append(&window::text(TRIED, &["meta"]));
    let drop = window::button("Drop", &["quiet"]);
    drop.set_halign(gtk::Align::Start);
    tried.append(&drop);
    (tried, drop)
}
