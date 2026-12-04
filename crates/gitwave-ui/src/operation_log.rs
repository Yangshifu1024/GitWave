use std::collections::VecDeque;

use gitwave_core::domain::workspace::{RepoRef, Workspace};
use nsh_base::button;
use nsh_core::{prelude::*, t};

#[derive(Clone, Copy)]
pub(crate) struct OperationLog {
    workspaces: Signal<Vec<Workspace>>,
    open: Signal<bool>,
    entries: Signal<VecDeque<Entry>>,
}

#[derive(Clone, PartialEq, Eq)]
struct Entry {
    time: String,
    repository: String,
    operation: &'static str,
    state: State,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Succeeded,
    Failed,
    Cancelled,
    Partial,
}

impl From<bool> for State {
    fn from(succeeded: bool) -> Self {
        if succeeded {
            Self::Succeeded
        } else {
            Self::Failed
        }
    }
}

impl State {
    fn key(self) -> &'static str {
        match self {
            Self::Succeeded => "status.log.success",
            Self::Failed => "status.log.failed",
            Self::Cancelled => "status.log.cancelled",
            Self::Partial => "status.log.partial",
        }
    }
}

impl OperationLog {
    pub(crate) fn new(workspaces: Signal<Vec<Workspace>>) -> Self {
        Self {
            workspaces,
            open: signal(false),
            entries: signal(VecDeque::new()),
        }
    }

    pub(crate) fn record(self, repo: &RepoRef, operation: &'static str, state: impl Into<State>) {
        let label = crate::workbench::repository_name(repo);
        let repository = self
            .workspaces
            .with_untracked(|workspaces| {
                workspaces
                    .iter()
                    .find(|workspace| workspace.id == repo.workspace_id)
                    .map(|workspace| format!("{} / {label}", workspace.name))
            })
            .unwrap_or(label);
        self.entries.update(|entries| {
            entries.push_front(Entry {
                time: chrono::Local::now().format("%H:%M:%S").to_string(),
                repository,
                operation,
                state: state.into(),
            });
            entries.truncate(200);
        });
    }

    pub(crate) fn controls(self) -> impl IntoElement {
        view()
            .child(
                button()
                    .child(text(|| t!("status.log.title")))
                    .on_press(move || self.open.set(true)),
            )
            .child(dynamic(move || {
                self.open.get().then(|| {
                    crate::ui::dialog()
                        .label(|| t!("status.log.title"))
                        .on_cancel(move || self.open.set(false))
                        .child(crate::ui::dialog_body(
                            view()
                                .p_4()
                                .gap_3()
                                .child(crate::ui::dialog_heading(
                                    || t!("status.log.title"),
                                    move || self.open.set(false),
                                ))
                                .child(dynamic(move || {
                                    self.entries
                                        .with(VecDeque::is_empty)
                                        .then(|| text(|| t!("status.log.empty")))
                                }))
                                .child(
                                    virtual_list(
                                        move || self.entries.with(VecDeque::len),
                                        move |row| {
                                            view()
                                                .flex_row()
                                                .gap_3()
                                                .py_1()
                                                .child(text(move || {
                                                    self.entries.with(|entries| {
                                                        entries
                                                            .get(row.index())
                                                            .map(|entry| entry.time.clone())
                                                            .unwrap_or_default()
                                                    })
                                                }))
                                                .child(
                                                    text(move || {
                                                        self.entries.with(|entries| {
                                                            entries
                                                                .get(row.index())
                                                                .map(|entry| {
                                                                    entry.repository.clone()
                                                                })
                                                                .unwrap_or_default()
                                                        })
                                                    })
                                                    .flex_1(),
                                                )
                                                .child(text(move || {
                                                    self.entries.with(|entries| {
                                                        entries
                                                            .get(row.index())
                                                            .map(|entry| t!(entry.operation))
                                                            .unwrap_or_default()
                                                    })
                                                }))
                                                .child(text(move || {
                                                    self.entries.with(|entries| {
                                                        entries
                                                            .get(row.index())
                                                            .map(|entry| t!(entry.state.key()))
                                                            .unwrap_or_default()
                                                    })
                                                }))
                                        },
                                    )
                                    .estimated_item_size(px(28.0))
                                    .h(move || {
                                        px(self.entries.with(VecDeque::len).min(15) as f32 * 28.0)
                                    }),
                                )
                                .child(
                                    crate::ui::dialog_secondary()
                                        .child(text(|| t!("common.close")))
                                        .on_press(move || self.open.set(false)),
                                ),
                            650.0,
                        ))
                })
            }))
    }
}
