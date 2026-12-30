//! The inbox, the window's first page: what waits on this person, then
//! what they have not read, then everything else, as the web's inbox
//! lists them.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use jiff::Timestamp;

use super::{Drawn, Listing, Row};
use crate::account::Command;
use crate::window::{self, Shell};
use crate::writing;
use widgets::row;

mod widgets;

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
    let write = gtk::Button::builder()
        .icon_name("document-edit-symbolic")
        .tooltip_text("New message")
        .build();
    write.connect_clicked({
        let shell = shell.clone();
        move |_| shell.open_writing(writing::screen::Start::Blank)
    });
    header.pack_end(&more);
    header.pack_end(&bell);
    header.pack_end(&write);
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
    if !drawn.unsent.is_empty() {
        content.append(&heading(&format!("NOT SENT · {}", drawn.unsent.len())));
        content.append(&writing::widgets::unsent(shell, &drawn.unsent));
    }
    if !drawn.loaded {
        return;
    }
    if inbox.is_empty() && drawn.unsent.is_empty() {
        content.append(&window::text(
            &format!("Nothing here yet. Messages sent to {me} show up here."),
            &["muted"],
        ));
    } else if let Some(caught_up) = inbox.caught_up().filter(|_| drawn.unsent.is_empty()) {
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
