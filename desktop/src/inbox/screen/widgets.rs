//! A row of the inbox: an exchange, or the answer that came to it, with
//! what a person can do without opening it.

use std::rc::Rc;

use adw::prelude::*;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::mark_read;
use crate::account::Command;
use crate::exchange::describe;
use crate::inbox::{Entry, Listing};
use crate::pictures::widgets::avatar;
use crate::window::{self, Shell};

/// A row: the picture, then the title with its time, the first line of
/// the body, and who it is from. Its answers sit under it, and Mark read
/// beside it.
pub(super) fn row(
    shell: &Rc<Shell>,
    me: &str,
    listing: &Listing,
    full: bool,
    now: Timestamp,
) -> gtk::ListBoxRow {
    let entry: &Entry = listing.entry();
    let exchange = &entry.exchange;
    let unread = entry.read == Some(false);
    let card = gtk::Box::builder().spacing(12).build();
    card.add_css_class("entry-row");
    card.add_css_class(if full { "full" } else { "read" });
    let news = entry.news(me);
    let (party, picture) = if let Some(answer) = news {
        (answer.replier(), &answer.by_picture)
    } else if exchange.from == me {
        let to = exchange.to_name.as_deref().unwrap_or(&exchange.to);
        (to, &exchange.to_picture)
    } else {
        (exchange.sender(), &exchange.from_picture)
    };
    card.append(&avatar(
        shell,
        party,
        picture.as_deref(),
        if full { 40 } else { 32 },
        news.is_none().then(|| exchange.disposition()),
    ));
    card.append(&words(listing, me, full, now));

    if unread {
        let mark = window::button("Mark read", &["quiet", "mark-read"]);
        mark.set_valign(gtk::Align::Center);
        let (marking, ids) = (shell.clone(), listing.ids());
        mark.connect_clicked(move |_| mark_read(&marking, &ids));
        card.append(&mark);
    }

    let whole = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    whole.append(&card);
    let choices = entry.row_choices(me);
    if full && !choices.is_empty() {
        let answers = gtk::Box::builder().spacing(8).build();
        answers.add_css_class("row-choices");
        for choice in choices {
            let answer = window::button(&choice.label, &[]);
            let (answering, id, key) =
                (shell.clone(), exchange.id.clone(), choice.key().to_owned());
            answer.connect_clicked(move |_| {
                answering.send(Command::Reply {
                    exchange: id.clone(),
                    choice: Some(key.clone()),
                    text: None,
                });
            });
            answers.append(&answer);
        }
        whole.append(&answers);
    }
    gtk::ListBoxRow::builder().child(&whole).build()
}

/// A row's words: the title with its time, the first line of the body
/// when the row is `full`, and who it is from and where it stands. An
/// ongoing situation that rose to urgent has a tag that says so.
fn words(listing: &Listing, me: &str, full: bool, now: Timestamp) -> gtk::Box {
    let entry = listing.entry();
    let exchange = &entry.exchange;
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .hexpand(true)
        .build();
    let line = gtk::Box::builder().spacing(8).build();
    if entry.read == Some(false) {
        let dot = gtk::Box::builder().valign(gtk::Align::Center).build();
        dot.add_css_class("unread-dot");
        dot.set_tooltip_text(Some("Unread"));
        line.append(&dot);
    }
    if exchange.rose_to_urgent().is_some() {
        line.append(&window::tag("URGENT", "urgent-tag"));
    }
    let (title, excerpt) = describe::row_lines(entry, me);
    let summary = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    summary.add_css_class("summary");
    line.append(&summary);
    let zone = TimeZone::system();
    let updated = entry.changed(me);
    let when = gtk::Label::new(Some(&describe::ago(updated, now, &zone)));
    when.add_css_class("when");
    when.set_tooltip_text(Some(&describe::in_full(updated, &zone)));
    line.append(&when);
    text.append(&line);
    if full && !excerpt.is_empty() {
        let excerpt = gtk::Label::builder()
            .label(excerpt)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        excerpt.add_css_class("excerpt");
        text.append(&excerpt);
    }
    let meta = gtk::Label::builder()
        .label(describe::row_meta(entry, me, now, &zone, listing.episodes))
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    meta.add_css_class("meta");
    if entry.sending.is_some() {
        meta.add_css_class("unsent");
    }
    if entry.lost.is_some() {
        meta.add_css_class("lost");
    }
    if describe::unreported(exchange) {
        meta.add_css_class("unreported");
    }
    text.append(&meta);
    text
}
