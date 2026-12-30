//! The New message page: whom it is to, what it says, and whether it
//! asks. Once the server has the message, the page gives its place to
//! the exchange that the message made.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::drafts::Draft;
use super::widgets::{contact, droppable, portrait};
use super::{Message, Narrowed, narrow, not_sent};
use crate::account::Command;
use crate::sync::client::Identity;
use crate::window::{self, Shell};

/// How many contacts show before the rest scroll.
const CONTACTS: usize = 6;

/// What the page starts with.
pub enum Start {
    /// What this person left unfinished last, or nothing.
    Blank,
    /// This handle in To.
    To(String),
    /// A message that is not sent.
    Kept(Message),
}

/// The page's parts, and the message it sent.
struct Writing {
    to: gtk::Entry,
    picture: gtk::Box,
    contacts: gtk::ListBox,
    /// The contacts, scrolling once there are many.
    listed: gtk::ScrolledWindow,
    note: gtk::Label,
    refusal: gtk::Label,
    body: gtk::TextView,
    ask: gtk::CheckButton,
    tell: gtk::CheckButton,
    send: gtk::Button,
    standing: gtk::Label,
    /// For a message that a try to send failed: what dropping it does,
    /// and the button.
    tried: gtk::Box,
    drop: gtk::Button,
    /// Whom this person can write to, once the server has said.
    known: RefCell<Vec<Identity>>,
    /// What the page shows of them.
    narrowed: RefCell<Option<Narrowed>>,
    /// The key of the message this page sent, or was opened with.
    key: RefCell<Option<String>>,
    /// Whether the message is on its way, when nothing can be changed.
    sending: Cell<bool>,
}

/// Pushes the page.
pub fn open(shell: &Rc<Shell>, start: Start) {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    let writing = Rc::new(Writing::build(&content));
    let number = shell.drafts.borrow_mut().page();
    match start {
        Start::Blank => {
            let left = shell.drafts.borrow_mut().last();
            writing.fill(&left.unwrap_or_default());
        }
        Start::To(to) => {
            // What they left unfinished to someone else stays for later.
            let left = shell.drafts.borrow_mut().to(&to);
            writing.fill(&left.unwrap_or(Draft {
                to,
                ..Draft::default()
            }));
        }
        Start::Kept(message) => {
            writing.fill(&Draft {
                to: message.to,
                body: message.body,
                tell: !message.ask,
            });
            writing.key.replace(Some(message.key));
        }
    }
    writing.act(shell);
    writing.droppable(shell);

    let page = window::page("New message", &window::header(), &content);
    page.connect_hidden({
        let (shell, writing) = (Rc::downgrade(shell), Rc::downgrade(&writing));
        move |_| {
            let (Some(shell), Some(writing)) = (shell.upgrade(), writing.upgrade()) else {
                return;
            };
            shell.drafts.borrow_mut().leave(number, writing.left());
            if let Some(changed) = writing.changed(&shell) {
                shell.send(Command::Rewrite(changed));
            }
        }
    });
    let (refreshing, closing) = (writing.clone(), page.downgrade());
    shell.push(&page, move |shell| {
        if let (Some(id), Some(page)) = (refreshing.refresh(shell), closing.upgrade()) {
            shell.replace_with_exchange(&page, &id);
        }
    });
    let _ = writing.refresh(shell);
    writing.narrow(shell);
    writing.ready();
    writing.load(shell);
    if writing.to.text().is_empty() {
        writing.to.grab_focus();
    } else {
        writing.body.grab_focus();
    }
}

impl Writing {
    fn build(content: &gtk::Box) -> Self {
        content.append(&window::text("New message", &["h1"]));
        let label = |text: &str, names: &gtk::Widget| {
            let label = gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .mnemonic_widget(names)
                .build();
            label.add_css_class("field-label");
            label
        };
        let to = gtk::Entry::builder()
            .placeholder_text("name")
            .hexpand(true)
            .build();
        let picture = gtk::Box::builder()
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        let named = gtk::Box::builder().spacing(12).build();
        named.append(&picture);
        named.append(&to);
        content.append(&label("To", to.upcast_ref()));
        content.append(&named);
        let contacts = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        contacts.add_css_class("contacts");
        contacts.update_property(&[gtk::accessible::Property::Label("Whom you can write to")]);
        let listed = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(300)
            .child(&contacts)
            .build();
        content.append(&listed);
        let note = window::text("", &["meta"]);
        content.append(&note);
        let refusal = window::text("", &["problem-text"]);
        refusal.set_visible(false);
        content.append(&refusal);

        let body = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .height_request(170)
            .accepts_tab(false)
            .build();
        // GTK measures text the box opens with before the box has a width,
        // so its height is wrong until it is measured again.
        body.connect_map(|body| {
            let frames = Cell::new(0);
            body.add_tick_callback(move |body, _| {
                frames.set(frames.get() + 1);
                if frames.get() < 3 {
                    return glib::ControlFlow::Continue;
                }
                body.queue_resize();
                glib::ControlFlow::Break
            });
        });
        let body_label = label("Message", body.upcast_ref());
        body_label.set_margin_top(14);
        content.append(&body_label);
        content.append(&body);

        let ask = gtk::CheckButton::with_label("Ask");
        let tell = gtk::CheckButton::with_label("Just tell");
        tell.set_group(Some(&ask));
        ask.set_active(true);
        let kind = gtk::Box::builder().spacing(24).margin_top(14).build();
        kind.append(&ask);
        kind.append(&tell);
        content.append(&kind);

        let send = window::button("Send", &["primary"]);
        send.set_halign(gtk::Align::Start);
        send.set_margin_top(14);
        content.append(&send);
        let standing = window::text("", &["meta"]);
        content.append(&standing);
        let (tried, drop) = droppable();
        content.append(&tried);
        Self {
            to,
            picture,
            contacts,
            listed,
            note,
            refusal,
            body,
            ask,
            tell,
            send,
            standing,
            tried,
            drop,
            known: RefCell::default(),
            narrowed: RefCell::default(),
            key: RefCell::default(),
            sending: Cell::new(false),
        }
    }

    fn fill(&self, draft: &Draft) {
        self.to.set_text(&draft.to);
        self.body.buffer().set_text(&draft.body);
        self.tell.set_active(draft.tell);
    }

    fn said(&self) -> String {
        let buffer = self.body.buffer();
        let (start, end) = buffer.bounds();
        buffer.text(&start, &end, false).to_string()
    }

    /// What closing the page would lose: what is typed, unless the outbox
    /// has it.
    fn left(&self) -> Option<Draft> {
        let draft = Draft {
            to: self.to.text().to_string(),
            body: self.said(),
            tell: self.tell.is_active(),
        };
        (self.key.borrow().is_none() && !draft.body.trim().is_empty()).then_some(draft)
    }

    /// The refused message this page is of, as the person has changed it.
    fn changed(&self, shell: &Rc<Shell>) -> Option<Message> {
        let snapshot = shell.snapshot();
        let mut unsent = snapshot.unsent.iter();
        let kept = unsent.find(|kept| Some(&kept.key) == self.key.borrow().as_ref())?;
        kept.refused.as_ref()?;
        kept.changed(&self.to.text(), &self.said(), self.ask.is_active())
    }

    /// The message as it is on the page, when it has a name and something
    /// to say.
    fn message(&self) -> Option<Message> {
        Message::new(&self.to.text(), &self.said(), self.ask.is_active())
    }

    /// Has the page answer to what the person does.
    fn act(self: &Rc<Self>, shell: &Rc<Shell>) {
        let narrowing = {
            let (writing, shell) = (Rc::downgrade(self), Rc::downgrade(shell));
            Rc::new(move || {
                if let (Some(writing), Some(shell)) = (writing.upgrade(), shell.upgrade()) {
                    writing.narrow(&shell);
                    writing.ready();
                }
            })
        };
        self.to.connect_changed({
            let (narrowing, refusal) = (narrowing.clone(), self.refusal.downgrade());
            move |_| {
                if let Some(refusal) = refusal.upgrade() {
                    refusal.set_visible(false);
                }
                narrowing();
            }
        });
        self.body.buffer().connect_changed({
            let narrowing = narrowing.clone();
            move |_| narrowing()
        });
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter({
            let (writing, shell) = (Rc::downgrade(self), Rc::downgrade(shell));
            move |_| {
                if let (Some(writing), Some(shell)) = (writing.upgrade(), shell.upgrade()) {
                    writing.recall(&shell);
                }
                narrowing();
            }
        });
        self.body.add_controller(focus);
        let body = self.body.downgrade();
        self.to.connect_activate(move |_| {
            if let Some(body) = body.upgrade() {
                body.grab_focus();
            }
        });
        // The page's own handlers would keep it alive past its close if
        // they held it, so each holds it weakly.
        self.contacts.connect_row_activated({
            let writing = Rc::downgrade(self);
            move |_, row| {
                let Some(writing) = writing.upgrade() else {
                    return;
                };
                writing.to.set_text(&row.widget_name());
                writing.body.grab_focus();
            }
        });
        self.send.connect_clicked({
            let (writing, shell) = (Rc::downgrade(self), Rc::downgrade(shell));
            move |_| {
                let (Some(writing), Some(shell)) = (writing.upgrade(), shell.upgrade()) else {
                    return;
                };
                let Some(message) = writing.message() else {
                    return;
                };
                let instead_of = writing.key.replace(Some(message.key.clone()));
                writing.on_its_way(true);
                shell.send(Command::Write {
                    message,
                    instead_of,
                });
            }
        });
    }

    /// Brings back what was left unfinished to the one named, once the
    /// person goes on from the name to an empty message.
    fn recall(&self, shell: &Rc<Shell>) {
        if self.key.borrow().is_some() || !self.said().is_empty() {
            return;
        }
        let left = shell.drafts.borrow_mut().to(&self.to.text());
        if let Some(left) = left {
            self.fill(&left);
        }
    }

    /// Has Drop take the message out of the outbox and close the page.
    fn droppable(self: &Rc<Self>, shell: &Rc<Shell>) {
        let (writing, shell) = (Rc::downgrade(self), Rc::downgrade(shell));
        self.drop.connect_clicked(move |_| {
            let (Some(writing), Some(shell)) = (writing.upgrade(), shell.upgrade()) else {
                return;
            };
            if let Some(key) = writing.key.borrow().clone() {
                shell.send(Command::Drop(key));
                shell.navigation.pop();
            }
        });
    }

    /// Reads whom this person can write to. Without an answer, a typed
    /// name still works.
    fn load(self: &Rc<Self>, shell: &Rc<Shell>) {
        let snapshot = shell.snapshot();
        let (Some(client), Some(me)) = (snapshot.client.clone(), snapshot.me()) else {
            return;
        };
        let me = me.to_owned();
        let (writing, shown) = (Rc::downgrade(self), shell.clone());
        shell.run(async move { client.contacts(&me).await }, move |listed| {
            if let (Some(writing), Ok(contacts)) = (writing.upgrade(), listed) {
                writing.known.replace(contacts);
                writing.narrowed.replace(None);
                writing.narrow(&shown);
            }
        });
    }

    /// Shows what the typed name could mean, or the picture of the one it
    /// is. The rows are made again only when they change, since this runs
    /// at each key.
    fn narrow(&self, shell: &Rc<Shell>) {
        let known = self.known.borrow();
        let narrowed = narrow(&known, &self.to.text(), self.body.has_focus());
        // Why the server refused a name says more of it.
        let refused = self.refusal.is_visible();
        self.note.set_visible(narrowed.note.is_some() && !refused);
        self.note
            .set_label(narrowed.note.as_deref().unwrap_or_default());
        let mut drawn = self.narrowed.borrow_mut();
        let same =
            |drawn: &Narrowed| drawn.shown == narrowed.shown && drawn.chosen == narrowed.chosen;
        if drawn.as_ref().is_some_and(same) {
            return;
        }
        self.contacts.remove_all();
        for &place in &narrowed.shown {
            self.contacts.append(&contact(shell, &known[place]));
        }
        self.listed.set_visible(!narrowed.shown.is_empty());
        // A scrollbar needs more height than one or two contacts take.
        let few = narrowed.shown.len() <= CONTACTS;
        self.listed.set_vscrollbar_policy(if few {
            gtk::PolicyType::Never
        } else {
            gtk::PolicyType::Automatic
        });
        window::empty(&self.picture);
        if let Some(place) = narrowed.chosen {
            self.picture.append(&portrait(shell, &known[place]));
        }
        self.picture.set_visible(narrowed.chosen.is_some());
        *drawn = Some(narrowed);
    }

    fn ready(&self) {
        self.send
            .set_sensitive(!self.sending.get() && self.message().is_some());
    }

    /// Holds the page still while its message is on its way.
    fn on_its_way(&self, sending: bool) {
        self.sending.set(sending);
        for part in [
            self.to.upcast_ref::<gtk::Widget>(),
            self.contacts.upcast_ref(),
            self.body.upcast_ref(),
            self.ask.upcast_ref(),
            self.tell.upcast_ref(),
        ] {
            part.set_sensitive(!sending);
        }
        self.ready();
    }

    /// Says where the page's message stands, and returns the id of the
    /// exchange it made once it has.
    fn refresh(&self, shell: &Rc<Shell>) -> Option<String> {
        let snapshot = shell.snapshot();
        let key = self.key.borrow().clone();
        if let Some(id) = key.as_ref().and_then(|key| snapshot.sent.get(key)) {
            return Some(id.clone());
        }
        let kept = snapshot
            .unsent
            .iter()
            .find(|message| Some(&message.key) == key.as_ref());
        let refused = kept.and_then(|message| message.refused.as_deref());
        // A person who has begun to change a refused message has read why.
        if refused.is_some() && (self.sending.get() || self.refusal.label().is_empty()) {
            self.refusal
                .set_label(&not_sent(refused.unwrap_or_default()));
            self.refusal.set_visible(true);
            self.note.set_visible(false);
        } else if refused.is_none() {
            self.refusal.set_label("");
            self.refusal.set_visible(false);
        }
        // Until the account has taken what Send sent, the page waits.
        if kept.is_some() {
            self.on_its_way(refused.is_none());
        }
        let waits = self.sending.get() && (!snapshot.connected || snapshot.stalled);
        self.standing.set_visible(waits);
        self.standing
            .set_label("Not sent yet. Your message is sent when the server can be reached.");
        let tried = kept.is_some_and(|message| message.tried && message.refused.is_none());
        self.tried.set_visible(tried);
        None
    }
}
