//! The parts of an exchange's page a person works with: End and its
//! question, the text box, and what tells the page that a person is busy
//! with them.

use std::rc::Rc;

use adw::prelude::*;

use crate::account::Command;
use crate::exchange::describe;
use crate::inbox::Entry;
use crate::window::{self, Shell};

/// `root` and every widget inside it.
fn widgets(root: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut unseen = vec![root.clone()];
    while let Some(widget) = unseen.pop() {
        let mut child = widget.first_child();
        while let Some(next) = child {
            child = next.next_sibling();
            unseen.push(next);
        }
        found.push(widget);
    }
    found
}

/// Whether a person is busy with the page: writing a reply, with the
/// cursor in the text box or text in it, or answering End's question.
pub fn busy(content: &gtk::Box, typed: &gtk::TextBuffer) -> bool {
    let text = typed.text(&typed.start_iter(), &typed.end_iter(), false);
    !text.trim().is_empty()
        || widgets(content.upcast_ref()).iter().any(|widget| {
            widget
                .downcast_ref::<gtk::TextView>()
                .is_some_and(WidgetExt::has_focus)
                || widget
                    .downcast_ref::<gtk::Stack>()
                    .is_some_and(|stack| stack.visible_child_name().as_deref() == Some("confirm"))
        })
}

/// Has the page call `later` when the cursor leaves its text box or
/// End's question closes, which may end a held redraw.
pub fn watch(content: &gtk::Box, later: &Rc<impl Fn() + 'static>) {
    for widget in widgets(content.upcast_ref()) {
        if let Some(view) = widget.downcast_ref::<gtk::TextView>() {
            let focus = gtk::EventControllerFocus::new();
            let later = later.clone();
            focus.connect_leave(move |_| later());
            view.add_controller(focus);
        } else if let Some(stack) = widget.downcast_ref::<gtk::Stack>() {
            let later = later.clone();
            stack.connect_visible_child_name_notify(move |_| later());
        }
    }
}

/// Puts the cursor in the page's text box, if it has one.
pub fn focus_text(content: &gtk::Box) {
    let view = widgets(content.upcast_ref())
        .into_iter()
        .find_map(|widget| widget.downcast::<gtk::TextView>().ok());
    if let Some(view) = view {
        view.grab_focus();
    }
}

/// End, which asks in its place who the end is for before it ends the
/// situation, since the server cannot undo an end.
pub fn end(shell: &Rc<Shell>, entry: &Entry) -> gtk::Stack {
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::None)
        .hhomogeneous(false)
        .vhomogeneous(false)
        .build();
    let end = window::button("End", &["quiet"]);
    end.set_halign(gtk::Align::Start);
    end.set_valign(gtk::Align::Center);
    stack.add_named(&end, Some("end"));
    let confirm = gtk::Box::builder().spacing(8).build();
    confirm.add_css_class("confirm");
    confirm.append(&window::tag(
        &describe::end_for(&entry.exchange),
        "question",
    ));
    let sure = window::button("End", &["primary"]);
    let cancel = window::button("Cancel", &["quiet"]);
    confirm.append(&sure);
    confirm.append(&cancel);
    stack.add_named(&confirm, Some("confirm"));
    let show = |name: &'static str| {
        let stack = stack.downgrade();
        move || {
            if let Some(stack) = stack.upgrade() {
                stack.set_visible_child_name(name);
            }
        }
    };
    let (ask, close) = (show("confirm"), show("end"));
    end.connect_clicked(move |_| ask());
    cancel.connect_clicked({
        let close = close.clone();
        move |_| close()
    });
    let (ending, id) = (shell.clone(), entry.exchange.id.clone());
    sure.connect_clicked(move |_| {
        // The question closes first, so the page draws the end.
        close();
        ending.send(Command::End(id.clone()));
    });
    stack
}
