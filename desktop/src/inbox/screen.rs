//! The inbox, the window's first page: what waits on this person, then
//! what they have not read, then everything else, as the web's inbox
//! lists them.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::{Drawn, Entry, Listing, Row};
use crate::account::Command;
use crate::exchange::describe;
use crate::pictures::widgets::avatar;
use crate::window::{self, Shell};

/// Builds the page, and returns it with the way to draw it again from
/// the account's snapshot.
pub fn build(shell: &Rc<Shell>) -> (adw::NavigationPage, impl Fn(&Rc<Shell>) + 'static) {
    let (page, refresh) = build_page(shell);
    let refresh = Rc::new(refresh);
    // The rows say how long ago each arrived, so the page draws again as
    // the minutes pass, while the window is on screen.
    glib::timeout_add_seconds_local(30, {
        let (shell, refresh) = (Rc::downgrade(shell), refresh.clone());
        move || {
            let Some(shell) = shell.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if shell.window.is_visible() {
                refresh(&shell);
            }
            glib::ControlFlow::Continue
        }
    });
    (page, move |shell: &Rc<Shell>| refresh(shell))
}

fn build_page(shell: &Rc<Shell>) -> (adw::NavigationPage, impl Fn(&Rc<Shell>) + 'static) {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    let header = window::header();
    let bell = gtk::ToggleButton::builder()
        .tooltip_text("Notifications on this computer")
        .build();
    bell.add_css_class("flat");
    let menu = gio::Menu::new();
    menu.append(Some("Devices"), Some("win.devices"));
    menu.append(Some("Settings"), Some("win.settings"));
    menu.append(Some("Sign out"), Some("win.sign-out"));
    let more = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .tooltip_text("Menu")
        .build();
    header.pack_end(&more);
    header.pack_end(&bell);
    actions(shell);
    bell.connect_clicked({
        let shell = shell.clone();
        move |bell| shell.send(Command::Notifications(bell.is_active()))
    });

    let page = window::page("Inbox", &header, &content);
    let drawn: RefCell<Option<Drawn>> = RefCell::new(None);
    let expanded = Expanded::default();
    let refresh = move |shell: &Rc<Shell>| {
        let snapshot = shell.snapshot();
        let Some(me) = snapshot.me() else {
            *drawn.borrow_mut() = None;
            return;
        };
        let on = snapshot.preferences.notifications;
        bell.set_active(on);
        bell.set_icon_name(if on {
            "preferences-system-notifications-symbolic"
        } else {
            "notifications-disabled-symbolic"
        });
        let now = Timestamp::now();
        let next = Drawn::of(me, &snapshot, now);
        if drawn.borrow().as_ref() == Some(&next) {
            return;
        }
        draw(shell, &content, &next, &expanded, now);
        *drawn.borrow_mut() = Some(next);
    };
    (page, refresh)
}

/// The window's menu: the pages it opens, and signing out.
fn actions(shell: &Rc<Shell>) {
    action(shell, "devices", Shell::open_devices);
    action(shell, "settings", Shell::open_settings);
    action(shell, "sign-out", |shell| shell.send(Command::SignOut));
}

/// Adds the action `name` to the window, which does `run`.
fn action(shell: &Rc<Shell>, name: &str, run: impl Fn(&Rc<Shell>) + 'static) {
    let action = gio::SimpleAction::new(name, None);
    let acting = Rc::downgrade(shell);
    action.connect_activate(move |_, _| {
        if let Some(shell) = acting.upgrade() {
            run(&shell);
        }
    });
    shell.window.add_action(&action);
}

/// The expanders a person opened, by name, which a page drawn again
/// opens again: each draw makes new widgets, and a list that closed on
/// every update could not be read.
#[derive(Clone, Default)]
struct Expanded(Rc<RefCell<HashSet<String>>>);

impl Expanded {
    /// An expander labeled `label` around `child`, open when the one
    /// named `name` was.
    fn expander(&self, name: String, label: &str, child: &impl IsA<gtk::Widget>) -> gtk::Expander {
        let expander = gtk::Expander::builder()
            .label(label)
            .child(child)
            .expanded(self.0.borrow().contains(&name))
            .build();
        let opened = self.0.clone();
        expander.connect_expanded_notify(move |expander| {
            let mut opened = opened.borrow_mut();
            if expander.is_expanded() {
                opened.insert(name.clone());
            } else {
                opened.remove(&name);
            }
        });
        expander
    }
}

fn draw(shell: &Rc<Shell>, content: &gtk::Box, drawn: &Drawn, expanded: &Expanded, now: Timestamp) {
    window::empty(content);
    let Drawn { me, inbox, .. } = drawn;
    if !drawn.connected {
        let offline = window::text(
            if drawn.loaded {
                "Not connected to the server. What you do here is sent when it is back."
            } else {
                "Connecting to the server…"
            },
            &["banner-quiet"],
        );
        content.append(&offline);
    }
    content.append(&window::text(me, &["h1"]));
    if !drawn.loaded {
        return;
    }
    if inbox.is_empty() {
        content.append(&window::text(
            &format!("Nothing here yet. Messages sent to {me} show up here."),
            &["muted"],
        ));
    } else if let Some(caught_up) = inbox.caught_up() {
        content.append(&window::text(&caught_up, &["muted"]));
    }
    if !inbox.waiting.is_empty() {
        content.append(&heading(&format!(
            "WAITING ON YOU · {}",
            inbox.waiting.len()
        )));
        let rows: Vec<Listing> = inbox.waiting.iter().cloned().map(Listing::of).collect();
        content.append(&list(shell, me, &rows, true, now));
    }
    if inbox.ongoing.count > 0 {
        let ongoing = &inbox.ongoing;
        content.append(&marking_heading(
            shell,
            &format!("ONGOING · {}", ongoing.count),
            &ongoing.markable,
        ));
        content.append(&situations(shell, me, &ongoing.rows, expanded, now));
        if !ongoing.more.is_empty() {
            let more = expanded.expander(
                "more".to_owned(),
                &format!("Show {} more ongoing", ongoing.more.len()),
                &situations(shell, me, &ongoing.more, expanded, now),
            );
            more.set_margin_top(6);
            more.add_css_class("muted");
            content.append(&more);
        }
    }
    if !inbox.unread.is_empty() {
        content.append(&marking_heading(
            shell,
            &format!("UNREAD · {}", inbox.unread.len()),
            &inbox.markable,
        ));
        content.append(&list(shell, me, &inbox.unread, true, now));
    }
    if !inbox.earlier.is_empty() {
        content.append(&heading("EARLIER"));
        content.append(&list(shell, me, &inbox.earlier, false, now));
    }
    if !inbox.older.is_empty() {
        let older = expanded.expander(
            "older".to_owned(),
            &format!("Show {} older", inbox.older.len()),
            &list(shell, me, &inbox.older, false, now),
        );
        older.set_margin_top(12);
        older.add_css_class("muted");
        content.append(&older);
    }
}

/// A section's heading, with the section's own Mark all read when it has
/// anything unread.
fn marking_heading(shell: &Rc<Shell>, text: &str, markable: &[String]) -> gtk::Box {
    let head = gtk::Box::builder().spacing(12).build();
    let title = heading(text);
    title.set_hexpand(true);
    head.append(&title);
    if !markable.is_empty() {
        let mark_all = window::button("Mark all read", &["plain"]);
        mark_all.set_valign(gtk::Align::End);
        let (marking, ids) = (shell.clone(), markable.to_vec());
        mark_all.connect_clicked(move |_| mark_read(&marking, &ids));
        head.append(&mark_all);
    }
    head
}

/// The Ongoing section's rows: each situation, full or on one line, and
/// each merged title as `Title × N`, which opens to list its members.
fn situations(
    shell: &Rc<Shell>,
    me: &str,
    rows: &[Row],
    expanded: &Expanded,
    now: Timestamp,
) -> gtk::Box {
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    let mut run: Vec<(Listing, bool)> = Vec::new();
    let flush = |run: &mut Vec<(Listing, bool)>, column: &gtk::Box| {
        if !run.is_empty() {
            column.append(&ongoing_list(shell, me, run, now));
            run.clear();
        }
    };
    for row in rows {
        match row {
            Row::One { listing, short } => run.push((listing.clone(), !short)),
            Row::Merged { title, entries } => {
                flush(&mut run, &column);
                let members: Vec<(Listing, bool)> = entries
                    .iter()
                    .cloned()
                    .map(|entry| (Listing::of(entry), false))
                    .collect();
                let merged = expanded.expander(
                    format!("merged {title}"),
                    &format!("{title} × {}", entries.len()),
                    &ongoing_list(shell, me, &members, now),
                );
                merged.set_margin_top(6);
                merged.set_margin_bottom(6);
                merged.add_css_class("merged");
                column.append(&merged);
            }
        }
    }
    flush(&mut run, &column);
    column
}

/// A list of situations, each full or on one line.
fn ongoing_list(
    shell: &Rc<Shell>,
    me: &str,
    rows: &[(Listing, bool)],
    now: Timestamp,
) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("exchanges");
    for (listing, full) in rows {
        list.append(&row(shell, me, listing, *full, now));
    }
    open_on_activate(shell, &list, rows.iter().map(|(listing, _)| listing));
    list
}

fn heading(text: &str) -> gtk::Label {
    window::text(text, &["h2"])
}

/// Marks `ids` read, and offers to undo it for a few seconds.
fn mark_read(shell: &Rc<Shell>, ids: &[String]) {
    shell.send(Command::Mark {
        exchanges: ids.to_vec(),
        read: true,
    });
    let said = if ids.len() == 1 {
        "Marked read".to_owned()
    } else {
        format!("Marked {} read", ids.len())
    };
    let (undoing, ids) = (shell.clone(), ids.to_vec());
    shell.toast_with_undo(&said, move || {
        undoing.send(Command::Mark {
            exchanges: ids.clone(),
            read: false,
        });
    });
}

fn list(shell: &Rc<Shell>, me: &str, rows: &[Listing], full: bool, now: Timestamp) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("exchanges");
    for listing in rows {
        list.append(&row(shell, me, listing, full, now));
    }
    open_on_activate(shell, &list, rows.iter());
    list
}

/// Opens the exchange of the row a person activates in `list`.
fn open_on_activate<'a>(
    shell: &Rc<Shell>,
    list: &gtk::ListBox,
    rows: impl Iterator<Item = &'a Listing>,
) {
    let (opening, ids): (Rc<Shell>, Vec<String>) = (
        shell.clone(),
        rows.map(|listing| listing.entry().exchange.id.clone())
            .collect(),
    );
    list.connect_row_activated(move |_, row| {
        if let Some(id) = usize::try_from(row.index())
            .ok()
            .and_then(|index| ids.get(index))
        {
            opening.open_exchange(id, false);
        }
    });
}

/// A row: the picture, then the title with its time, the first line of
/// the body, and who it is from. Its answers sit under it, and Mark read
/// beside it.
fn row(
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
    let sender = if exchange.from == me {
        exchange.to_name.as_deref().unwrap_or(&exchange.to)
    } else {
        exchange.sender()
    };
    let picture = if exchange.from == me {
        exchange.to_picture.as_deref()
    } else {
        exchange.from_picture.as_deref()
    };
    card.append(&avatar(
        shell,
        sender,
        picture,
        if full { 40 } else { 32 },
        Some(exchange.disposition()),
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
    let summary = gtk::Label::builder()
        .label(describe::title(exchange))
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    summary.add_css_class("summary");
    line.append(&summary);
    let zone = TimeZone::system();
    let updated = exchange.updated();
    let when = gtk::Label::new(Some(&describe::ago(updated, now, &zone)));
    when.add_css_class("when");
    when.set_tooltip_text(Some(&describe::in_full(updated, &zone)));
    line.append(&when);
    text.append(&line);
    let excerpt = describe::excerpt(exchange);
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
