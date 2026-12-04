//! Workbench-owned prompts share the window's dialog layout and transition.
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use nsh_core::{AccessibilityRole, prelude::*};
use tokio::sync::oneshot;

use crate::ui;

#[derive(Clone, Copy)]
pub(crate) struct Confirmations {
    pending: Signal<VecDeque<Rc<Pending>>>,
    next: Signal<u64>,
}

struct Pending {
    id: u64,
    content: Confirmation,
    reply: RefCell<Option<oneshot::Sender<Answer>>>,
}

pub(crate) struct Answer {
    pub(crate) action: Option<&'static str>,
}

#[derive(Clone)]
pub(crate) struct Confirmation {
    host: Confirmations,
    title: SharedString,
    description: Option<SharedString>,
    actions: Vec<Action>,
}

#[derive(Clone)]
struct Action {
    id: &'static str,
    label: SharedString,
    kind: ActionKind,
}

#[derive(Clone, Copy)]
enum ActionKind {
    Cancel,
    Regular,
    Destructive,
}

impl Confirmations {
    pub(crate) fn new() -> Self {
        Self {
            pending: signal_with(VecDeque::new(), SignalEquals::Never),
            next: signal(0),
        }
    }

    pub(crate) fn alert(self) -> Confirmation {
        Confirmation {
            host: self,
            title: "".into(),
            description: None,
            actions: Vec::new(),
        }
    }

    fn finish(self, id: u64, action: Option<&'static str>) {
        let mut done = None;
        self.pending.update(|pending| {
            if pending.front().is_some_and(|prompt| prompt.id == id) {
                done = pending.pop_front();
            }
        });
        if let Some(prompt) = done
            && let Some(reply) = prompt.reply.borrow_mut().take()
        {
            let _ = reply.send(Answer { action });
        }
    }

    pub(crate) fn panel(self) -> impl IntoElement {
        dynamic(move || {
            let (id, content) = self.pending.with(|pending| {
                pending
                    .front()
                    .map(|prompt| (prompt.id, prompt.content.clone()))
            })?;
            let dismiss = move || self.finish(id, None);
            let title = content.title;
            let last = content.actions.len().saturating_sub(1);
            Some(
                ui::dialog()
                    .key(id.to_string())
                    .role(AccessibilityRole::AlertDialog)
                    .label(title.clone())
                    .close_on_backdrop_press(false)
                    .on_cancel(dismiss)
                    .child(ui::dialog_body(
                        view()
                            .p_4()
                            .gap_3()
                            .child(ui::dialog_heading(title, dismiss))
                            .child(content.description.map(ui::dialog_description))
                            .child(ui::dialog_actions().children(
                                content.actions.into_iter().enumerate().map(
                                    move |(index, action)| {
                                        let button = match action.kind {
                                            ActionKind::Destructive => ui::dialog_danger(),
                                            ActionKind::Regular if index == last => {
                                                ui::dialog_primary()
                                            }
                                            _ => ui::dialog_secondary(),
                                        };
                                        button
                                            .child(text(action.label))
                                            .on_press(move || self.finish(id, Some(action.id)))
                                    },
                                ),
                            )),
                        480.0,
                    )),
            )
        })
    }
}

impl Confirmation {
    pub(crate) fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }

    pub(crate) fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub(crate) fn cancel(self, id: &'static str, label: impl Into<SharedString>) -> Self {
        self.add(id, label.into(), ActionKind::Cancel)
    }

    pub(crate) fn action(self, id: &'static str, label: impl Into<SharedString>) -> Self {
        self.add(id, label.into(), ActionKind::Regular)
    }

    pub(crate) fn destructive(self, id: &'static str, label: impl Into<SharedString>) -> Self {
        self.add(id, label.into(), ActionKind::Destructive)
    }

    fn add(mut self, id: &'static str, label: SharedString, kind: ActionKind) -> Self {
        self.actions.push(Action { id, label, kind });
        self
    }

    pub(crate) fn show(self) -> oneshot::Receiver<Answer> {
        let host = self.host;
        let id = host.next.get_untracked();
        host.next.set(id.wrapping_add(1));
        let (reply, answer) = oneshot::channel();
        host.pending.update(move |queue| {
            queue.push_back(Rc::new(Pending {
                id,
                content: self,
                reply: RefCell::new(Some(reply)),
            }))
        });
        answer
    }
}
