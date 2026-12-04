use std::sync::Arc;

use gitwave_core::{
    application::{
        AppContext,
        branch_checkout::rebase::{InteractiveRebasePlan, prepare_interactive_rebase},
    },
    domain::workspace::RepoRef,
    infrastructure::git::interactive_rebase::{
        InteractiveRebaseAction as Action, InteractiveRebaseKind, InteractiveRebaseResult,
        InteractiveRebaseTodo,
    },
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::prelude::*;

const ACTIONS: [(&str, &str, Action); 6] = [
    ("pick", "Pick", Action::Pick),
    ("reword", "Reword", Action::Reword),
    ("edit", "Edit", Action::Edit),
    ("squash", "Squash", Action::Squash),
    ("fixup", "Fixup", Action::Fixup),
    ("drop", "Drop", Action::Drop),
];

#[derive(Clone, Copy)]
pub(crate) struct InteractiveRebase {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repo: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    session: Signal<Option<Session>>,
    commits: Signal<Vec<InteractiveRebaseTodo>>,
    selected: Signal<Option<SharedString>>,
    error: Signal<Option<SharedString>>,
}

#[derive(Clone)]
struct Session {
    repo: RepoRef,
    upstream: String,
    plan: Arc<InteractiveRebasePlan>,
}

pub(crate) fn result_message(result: InteractiveRebaseResult) -> String {
    match result.kind {
        InteractiveRebaseKind::Clean | InteractiveRebaseKind::AlreadyUpToDate => {
            nsh_core::t!("branches.irebase.completed")
        }
        InteractiveRebaseKind::PausedForEdit => {
            nsh_core::t!("branches.irebase.pausedInChanges")
        }
        InteractiveRebaseKind::Conflicts | InteractiveRebaseKind::AutoAborted => {
            nsh_core::t!(
                "branches.irebase.stopped",
                files = result.conflicts.join(", ")
            )
        }
    }
}

impl InteractiveRebase {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repo: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            context,
            repo,
            busy,
            notice,
            session: signal_with(None, SignalEquals::Never),
            commits: signal_with(Vec::new(), SignalEquals::Never),
            selected: signal(None),
            error: signal(None),
        };
        effect(move || {
            let _ = repo.get();
            state.session.set(None);
        });
        state
    }

    pub(crate) fn open(self, upstream: String) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let captured = repo.clone();
        let branch = upstream.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                prepare_interactive_rebase(&context, &captured.workspace_id, &captured.id, &branch)
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok(plan)) if plan.todos().is_empty() => {
                    self.notice
                        .set(nsh_core::t!("branches.irebase.noLocalCommits").into());
                }
                Ok(Ok(plan)) => {
                    self.selected
                        .set(plan.todos().first().map(|todo| todo.oid.clone().into()));
                    self.commits.set(plan.todos().to_vec());
                    self.error.set(None);
                    self.session.set(Some(Session {
                        repo,
                        upstream,
                        plan: Arc::new(plan),
                    }));
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        dynamic(move || {
            self.session
                .get()
                .map(|session| self.editor(session, on_change.clone()))
        })
    }

    fn editor(self, session: Session, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        crate::ui::dialog()
            .label(|| nsh_core::t!("branches.menu.interactiveRebase"))
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(
                        format!("Interactive rebase onto {}", session.upstream),
                        move || self.close(),
                    ))
                    .child(text(|| nsh_core::t!("branches.irebase.orderHint")))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        crate::ui::dialog_select("Commit to edit", move || {
                            self.selected_todo().map(todo_title)
                        })
                        .items(move || {
                            self.commits.with(|commits| {
                                commits
                                    .iter()
                                    .map(|todo| {
                                        SelectItem::new(todo.oid.clone(), todo_title(todo.clone()))
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .value(move || SelectValue::from(self.selected.get()))
                        .disabled(self.busy)
                        .on_change(move |value: &Option<SharedString>| {
                            self.selected.set(value.clone())
                        }),
                    )
                    .child(
                        crate::ui::dialog_select("Commit action", move || {
                            self.selected_todo()
                                .map(|todo| action_label(todo.action).into())
                        })
                        .items(
                            ACTIONS
                                .iter()
                                .map(|(id, label, _)| SelectItem::new(*id, *label))
                                .collect::<Vec<_>>(),
                        )
                        .value(move || {
                            SelectValue::from(
                                self.selected_todo()
                                    .map(|todo| action_id(todo.action).into()),
                            )
                        })
                        .disabled(move || self.busy.get() || self.selected.with(Option::is_none))
                        .on_change(move |value: &Option<SharedString>| {
                            if let Some((_, _, action)) = ACTIONS
                                .iter()
                                .find(|(id, _, _)| Some(*id) == value.as_deref())
                            {
                                self.edit_selected(|todo| todo.action = *action);
                            }
                        }),
                    )
                    .child(dynamic(move || {
                        self.selected_todo()
                            .filter(|todo| matches!(todo.action, Action::Reword | Action::Squash))
                            .map(|todo| {
                                let oid = todo.oid.clone();
                                crate::ui::dialog_input()
                                    .label(|| nsh_core::t!("changes.messageBox.ariaLabel"))
                                    .placeholder(|| nsh_core::t!("changes.messageBox.ariaLabel"))
                                    .multiline(true)
                                    .readonly(self.busy)
                                    .value(todo.message.unwrap_or_default())
                                    .on_change(move |value: &str| {
                                        self.commits.update(|commits| {
                                            if let Some(todo) =
                                                commits.iter_mut().find(|todo| todo.oid == oid)
                                            {
                                                todo.message = (!value.trim().is_empty())
                                                    .then(|| value.to_owned());
                                            }
                                        })
                                    })
                            })
                    }))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("branches.irebase.moveEarlier")))
                                    .disabled(move || {
                                        self.busy.get() || self.destination(-1).is_none()
                                    })
                                    .on_press(move || self.move_selected(-1)),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("branches.irebase.moveLater")))
                                    .disabled(move || {
                                        self.busy.get() || self.destination(1).is_none()
                                    })
                                    .on_press(move || self.move_selected(1)),
                            ),
                    )
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.cancel")))
                                    .disabled(self.busy)
                                    .on_press(move || self.close()),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("branches.irebase.start")))
                                    .disabled(self.busy)
                                    .on_press(move || self.start(on_change.clone())),
                            ),
                    ),
                630.0,
            ))
    }

    fn selected_todo(self) -> Option<InteractiveRebaseTodo> {
        let selected = self.selected.get()?;
        self.commits.with(|commits| {
            commits
                .iter()
                .find(|todo| todo.oid == selected.as_ref())
                .cloned()
        })
    }

    fn edit_selected(self, edit: impl FnOnce(&mut InteractiveRebaseTodo)) {
        let Some(selected) = self.selected.get_untracked() else {
            return;
        };
        self.commits.update(|commits| {
            if let Some(todo) = commits
                .iter_mut()
                .find(|todo| todo.oid == selected.as_ref())
            {
                edit(todo);
            }
        });
    }

    fn destination(self, offset: isize) -> Option<(usize, usize)> {
        let selected = self.selected.get()?;
        self.commits.with(|commits| {
            let index = commits
                .iter()
                .position(|todo| todo.oid == selected.as_ref())?;
            let next = index.checked_add_signed(offset)?;
            (next < commits.len()).then_some((index, next))
        })
    }

    fn move_selected(self, offset: isize) {
        if let Some((index, next)) = self.destination(offset) {
            self.commits.update(|commits| commits.swap(index, next));
        }
    }

    fn start(self, on_change: impl Fn() + 'static) {
        let Some((session, context)) = self
            .session
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&session.repo) {
            return;
        }
        let commits = self.commits.get_untracked();
        if commits
            .iter()
            .any(|todo| todo.action == Action::Reword && todo.message.is_none())
        {
            self.error.set(Some(
                "Enter a new message for each commit marked Reword".into(),
            ));
            return;
        }
        self.error.set(None);
        self.busy.set(true);
        let plan = session.plan.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || plan.execute(&context, &commits)).await;
            self.busy.set(false);
            if !self.is_current(&session.repo) {
                return;
            }
            match result {
                Ok(Ok(result)) => {
                    self.session.set(None);
                    self.notice.set(result_message(result).into());
                    on_change();
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.session.set(None);
        }
    }

    fn is_current(self, repo: &RepoRef) -> bool {
        self.repo
            .with_untracked(|selected| selected.as_ref() == Some(repo))
    }
}

fn todo_title(todo: InteractiveRebaseTodo) -> SharedString {
    format!(
        "{}  {}  {}",
        action_label(todo.action),
        todo.oid.get(..7).unwrap_or(&todo.oid),
        todo.summary
    )
    .into()
}

fn action_id(action: Action) -> &'static str {
    ACTIONS
        .iter()
        .find(|(_, _, value)| *value == action)
        .map_or("pick", |(id, _, _)| id)
}

fn action_label(action: Action) -> &'static str {
    ACTIONS
        .iter()
        .find(|(_, _, value)| *value == action)
        .map_or("Pick", |(_, label, _)| label)
}
