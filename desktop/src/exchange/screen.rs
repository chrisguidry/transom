//! One exchange's page: who sent it to whom, the whole message, and its
//! reply, or the choices and text box to reply with.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::{Exchange, Reply, State, TRANSOM, describe, markdown};
use crate::account::Command;
use crate::inbox::Entry;
use crate::pictures::widgets::avatar;
use crate::window::{self, Shell};
use crate::writing::screen::Start;
use widgets::{busy, end, focus_text, watch};

mod widgets;

/// Pushes the page of exchange `id`, and reads the exchange. `reply`
/// puts the cursor in the text box.
pub fn open(shell: &Rc<Shell>, id: &str, reply: bool) {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    let page = window::page("Exchange", &window::header(), &content);
    // The text being typed outlives each redraw of the page, which comes
    // whenever anything about the exchange changes.
    let typed = gtk::TextBuffer::new(None);
    let drawn: Rc<RefCell<Option<Entry>>> = Rc::new(RefCell::new(None));
    let id = id.to_owned();
    // The page itself, for what asks it to draw again once a person is
    // done with it. The shell's refresher holds it, and the page's own
    // widgets refer to it only weakly.
    let slot: Rc<RefCell<Option<Refresh>>> = Rc::default();
    let later = {
        let (slot, shell) = (Rc::downgrade(&slot), Rc::downgrade(shell));
        Rc::new(move || {
            let (slot, shell) = (slot.clone(), shell.clone());
            // Focus has moved on only once the event that moves it ends.
            glib::idle_add_local_once(move || {
                let (Some(slot), Some(shell)) = (slot.upgrade(), shell.upgrade()) else {
                    return;
                };
                let refresh = slot.borrow().clone();
                if let Some(refresh) = refresh {
                    refresh(&shell);
                }
            });
        })
    };
    typed.connect_changed({
        let later = later.clone();
        move |_| later()
    });
    let reachable = Rc::new(Cell::new(false));
    // When the answer this page last marked read was made.
    let marked = Rc::new(Cell::new(None));
    let refresh = {
        let (id, content, typed, drawn) =
            (id.clone(), content.clone(), typed.clone(), drawn.clone());
        let later = later.clone();
        let (page, reachable, marked) = (page.downgrade(), reachable.clone(), marked.clone());
        // What the page last drew of whether the other party can be
        // written to.
        let offered = Cell::new(false);
        move |shell: &Rc<Shell>| {
            let snapshot = shell.snapshot();
            let (Some(me), entry) = (snapshot.me(), snapshot.entry(&id)) else {
                return;
            };
            // The server may refuse the mark, which leaves the answer unread,
            // so each answer is marked once.
            let answer = entry.and_then(|entry| entry.unread_answer(me));
            let answered = answer.map(|answer| answer.at);
            if answered.is_some()
                && marked.get() != answered
                && page.upgrade().is_some_and(|page| shell.in_sight(&page))
            {
                marked.set(answered);
                read(shell, &id);
            }
            let same = drawn.borrow().as_ref() == entry && offered.get() == reachable.get();
            if same && entry.is_some() {
                return;
            }
            // A redraw would throw away a reply being written or End's
            // question, so the page draws the latest once they are done.
            if entry.is_some() && drawn.borrow().is_some() && busy(&content, &typed) {
                return;
            }
            window::empty(&content);
            match entry {
                Some(entry) => {
                    draw(shell, &content, me, entry, &typed, reachable.get());
                    offered.set(reachable.get());
                    watch(&content, &later);
                }
                None => content.append(&window::text(
                    if snapshot.loaded {
                        "This exchange is no longer kept."
                    } else {
                        "Loading…"
                    },
                    &["muted"],
                )),
            }
            *drawn.borrow_mut() = entry.cloned();
        }
    };
    let refresh: Refresh = Rc::new(refresh);
    *slot.borrow_mut() = Some(refresh.clone());
    let refresh = move |shell: &Rc<Shell>| {
        let current = slot.borrow().clone();
        if let Some(current) = current {
            current(shell);
        }
    };
    refresh(shell);
    let snapshot = shell.snapshot();
    let unread = snapshot
        .entry(&id)
        .filter(|entry| entry.read == Some(false));
    if let Some(entry) = unread {
        marked.set(entry.exchange.reply.as_ref().map(|reply| reply.at));
        read(shell, &id);
    }
    offer(shell, &id, &reachable, &later);
    seen_once_left(shell, &page, &id);
    shell.push(&page, refresh);
    if reply {
        let content = content.clone();
        glib::idle_add_local_once(move || focus_text(&content));
    }
}

type Refresh = Rc<dyn Fn(&Rc<Shell>)>;

/// Has leaving `page` count as having seen that an answer to exchange
/// `id` was not used.
fn seen_once_left(shell: &Rc<Shell>, page: &adw::NavigationPage, id: &str) {
    let (shell, id) = (Rc::downgrade(shell), id.to_owned());
    page.connect_hidden(move |_| {
        if let Some(shell) = shell.upgrade()
            && shell
                .snapshot()
                .entry(&id)
                .is_some_and(|entry| entry.lost.is_some())
        {
            shell.send(Command::Seen(id.clone()));
        }
    });
}

/// Marks exchange `id` read.
fn read(shell: &Rc<Shell>, id: &str) {
    shell.send(Command::Mark {
        exchanges: vec![id.to_owned()],
        read: true,
    });
}

/// Asks the server whether this person can write to the other party of
/// exchange `id`, and has the page draw again through `later` when they
/// can. Each page that opens starts without the button and asks anew, so
/// one opened after the other party stopped listening never offers it.
fn offer(shell: &Rc<Shell>, id: &str, reachable: &Rc<Cell<bool>>, later: &Rc<impl Fn() + 'static>) {
    let snapshot = shell.snapshot();
    let (Some(client), Some(me), Some(entry)) =
        (snapshot.client.clone(), snapshot.me(), snapshot.entry(id))
    else {
        return;
    };
    let other = entry.exchange.other(me).to_owned();
    if other == TRANSOM {
        return;
    }
    let (me, reachable, later) = (me.to_owned(), reachable.clone(), later.clone());
    shell.run(async move { client.contacts(&me).await }, move |listed| {
        let contacts = listed.unwrap_or_default();
        if contacts.iter().any(|contact| contact.name == other[1..]) {
            reachable.set(true);
            later();
        }
    });
}

fn draw(
    shell: &Rc<Shell>,
    content: &gtk::Box,
    me: &str,
    entry: &Entry,
    typed: &gtk::TextBuffer,
    reachable: bool,
) {
    let exchange = &entry.exchange;
    let zone = TimeZone::system();
    content.append(&parties(shell, me, entry, &zone));

    let title = window::text(&describe::title(exchange), &["h1"]);
    title.set_selectable(true);
    content.append(&title);
    if let Some(going_on) = describe::going_on(exchange, Timestamp::now(), &zone) {
        let tagged = gtk::Box::builder().spacing(8).build();
        if exchange.rose_to_urgent().is_some() {
            tagged.append(&window::tag("URGENT", "urgent-tag"));
        }
        tagged.append(&window::text(&going_on, &["meta"]));
        content.append(&tagged);
    }
    message(shell, content, exchange);

    if let Some(sending) = &entry.sending {
        let said = describe::said(exchange, sending.choice.as_deref(), sending.text.as_deref());
        content.append(&reply_section(
            "unsent",
            "NOT SENT YET",
            &said,
            Some("Your answer is sent when the server can be reached."),
        ));
    }
    if let (Some(mine), Some(winner)) = (&entry.lost, &exchange.reply) {
        content.append(&reply_section(
            "lost",
            "NOT USED",
            &describe::said(exchange, mine.choice.as_deref(), mine.text.as_deref()),
            Some(&describe::lost(exchange, mine, winner)),
        ));
    }
    if let Some(reply) = &exchange.reply {
        content.append(&replied(shell, exchange, reply, me, &zone));
    }
    if entry.can_reply(me) {
        content.append(&answer(shell, entry, typed));
    }
    if entry.ending {
        content.append(&window::text(
            "Ending: the end is sent when the server can be reached.",
            &["meta", "unsent"],
        ));
    }
    if let Some(held) = describe::held(exchange, me) {
        content.append(&window::text(&held, &["meta"]));
    }
    let actions = gtk::Box::builder().spacing(8).margin_top(12).build();
    if reachable {
        let write = window::button("New message", &["quiet"]);
        let (writing, to) = (shell.clone(), exchange.other(me).to_owned());
        write.set_tooltip_text(Some(&format!("New message to {to}")));
        write.connect_clicked(move |_| writing.open_writing(Start::To(to.clone())));
        actions.append(&write);
    }
    if entry.can_end(me) {
        actions.append(&end(shell, entry));
    }
    if entry.can_withdraw(me) && exchange.state != State::Replied {
        let withdraw = window::button("Withdraw", &["quiet"]);
        withdraw.set_tooltip_text(Some("Take back a message sent in error"));
        let (withdrawing, id) = (shell.clone(), exchange.id.clone());
        withdraw.connect_clicked(move |_| withdrawing.send(Command::Withdraw(id.clone())));
        actions.append(&withdraw);
    }
    if actions.first_child().is_some() {
        content.append(&actions);
    }
}

/// The sender's picture beside who sent the exchange to whom, and when.
fn parties(shell: &Rc<Shell>, me: &str, entry: &Entry, zone: &TimeZone) -> gtk::Box {
    let exchange = &entry.exchange;
    let parties = gtk::Box::builder().spacing(12).build();
    parties.append(&avatar(
        shell,
        exchange.sender(),
        exchange.from_picture.as_deref(),
        40,
        Some(exchange.disposition()),
    ));
    let meta = window::text(&describe::page_meta(entry, zone), &["meta"]);
    meta.set_hexpand(true);
    meta.set_valign(gtk::Align::Center);
    parties.append(&meta);
    // A recipient that is neither party to a two-person exchange is a
    // group this person belongs to, and its members are a page away.
    if exchange.to != me && exchange.from != me {
        let members = window::button("Members", &["plain"]);
        members.set_valign(gtk::Align::Center);
        let (opening, group) = (shell.clone(), exchange.to.clone());
        members.connect_clicked(move |_| opening.open_members(&group));
        parties.append(&members);
    }
    parties
}

/// Appends the message to `content`: its body, the attachments the body
/// does not place, and its links.
fn message(shell: &Rc<Shell>, content: &gtk::Box, exchange: &Exchange) {
    let attachments = &exchange.message.attachments;
    let body = exchange.message.body.as_deref().unwrap_or("");
    let (rendered, placed) = markdown::widgets::render(shell, body, attachments);
    if !body.trim().is_empty() {
        content.append(&rendered);
    }
    for image in attachments
        .iter()
        .filter(|image| !placed.contains(&image.name))
    {
        content.append(&markdown::widgets::attachment(shell, image, &image.name));
    }
    for link in &exchange.message.links {
        let line = gtk::Label::builder()
            .use_markup(true)
            .label(format!(
                "<a href=\"{}\">{}</a>",
                glib::markup_escape_text(&link.href),
                glib::markup_escape_text(link.label())
            ))
            .xalign(0.0)
            .wrap(true)
            .build();
        content.append(&line);
    }
}

/// The exchange's reply: who replied and when, the choice, and the text.
fn replied(
    shell: &Rc<Shell>,
    exchange: &Exchange,
    reply: &Reply,
    me: &str,
    zone: &TimeZone,
) -> gtk::Box {
    let section = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    section.add_css_class("reply");
    let who = if reply.by == me {
        "You".to_owned()
    } else {
        describe::party(&reply.by, reply.by_name.as_deref())
    };
    section.append(&window::text(
        &format!("{who} replied · {}", describe::in_full(reply.at, zone)),
        &["meta"],
    ));
    if let Some(choice) = &reply.choice {
        section.append(&window::text(
            &describe::said(exchange, Some(choice), None),
            &["chosen"],
        ));
    }
    if let Some(text) = &reply.text {
        section.append(&markdown::widgets::render_reply(shell, text));
    }
    section
}

/// A reply of this person's that is not the exchange's reply: its
/// `state` in small capitals, what it `said`, and a `note` on why.
fn reply_section(class: &str, state: &str, said: &str, note: Option<&str>) -> gtk::Box {
    let section = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    section.add_css_class("reply");
    section.add_css_class(class);
    section.append(&window::text(state, &["state", class]));
    section.append(&window::text(said, &["chosen"]));
    if let Some(note) = note {
        section.append(&window::text(note, &["meta"]));
    }
    section
}

/// The choices and the text box of a question this person may answer
/// now. A choice sends itself, with whatever text is typed; Reply sends
/// the text with no choice.
fn answer(shell: &Rc<Shell>, entry: &Entry, typed: &gtk::TextBuffer) -> gtk::Box {
    let exchange = &entry.exchange;
    let form = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(18)
        .build();
    form.add_css_class("answer");
    let send = {
        let (shell, id, typed) = (shell.clone(), exchange.id.clone(), typed.clone());
        move |choice: Option<String>| {
            let text = typed
                .text(&typed.start_iter(), &typed.end_iter(), false)
                .trim()
                .to_owned();
            shell.send(Command::Reply {
                exchange: id.clone(),
                choice,
                text: (!text.is_empty()).then_some(text),
            });
            typed.set_text("");
        }
    };
    let choices = &exchange.message.choices;
    if !choices.is_empty() {
        let buttons = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(8)
            .row_spacing(8)
            .max_children_per_line(12)
            .homogeneous(false)
            .halign(gtk::Align::Start)
            .build();
        for choice in choices {
            let button = window::button(&choice.label, &[]);
            let (send, key) = (send.clone(), choice.key().to_owned());
            button.connect_clicked(move |_| send(Some(key.clone())));
            let child = gtk::FlowBoxChild::builder()
                .child(&button)
                .focusable(false)
                .build();
            buttons.append(&child);
        }
        form.append(&buttons);
        for choice in choices {
            let Some(description) = choice
                .description
                .as_deref()
                .filter(|text| !text.is_empty())
            else {
                continue;
            };
            let line = gtk::Label::builder()
                .use_markup(true)
                .label(format!(
                    "<b>{}</b> {}",
                    glib::markup_escape_text(&choice.label),
                    markdown::inline(description)
                ))
                .xalign(0.0)
                .wrap(true)
                .build();
            line.add_css_class("description");
            form.append(&line);
        }
    }
    let prompt = exchange.message.prompt.as_deref().unwrap_or("");
    if !prompt.is_empty() {
        form.append(&window::text(prompt, &["muted"]));
    }
    let text = gtk::TextView::builder()
        .buffer(typed)
        .wrap_mode(gtk::WrapMode::WordChar)
        .height_request(84)
        .accepts_tab(false)
        .build();
    form.append(&text);
    let reply = window::button(
        "Reply",
        &[if choices.is_empty() {
            "primary"
        } else {
            "quiet"
        }],
    );
    reply.set_halign(gtk::Align::Start);
    reply.set_sensitive(typed.char_count() > 0);
    typed.connect_changed({
        let reply = reply.downgrade();
        move |typed| {
            if let Some(reply) = reply.upgrade() {
                let text = typed.text(&typed.start_iter(), &typed.end_iter(), false);
                reply.set_sensitive(!text.trim().is_empty());
            }
        }
    });
    reply.connect_clicked(move |_| send(None));
    form.append(&reply);
    form
}
