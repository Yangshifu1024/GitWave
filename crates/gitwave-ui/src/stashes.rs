use std::collections::HashMap;

use gitwave_core::{
    application::{AppContext, list_stashes, save_stash, use_cases::update_stash},
    domain::{
        error::Result,
        stash::{StashAction, StashEntry},
        workspace::RepoRef,
    },
    infrastructure::git::{conflict, working_copy},
};
use nsh_base::{SelectItem, SelectValue, alert_dialog, button, dialog, select};
use nsh_core::{element::input, prelude::*};

#[derive(Clone, Copy)]
pub(crate) struct Stashes {
    context: Signal<Option<AppContext>>,
    active: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    target: Signal<Option<RepoRef>>,
    entries: Signal<Vec<StashEntry>>,
    selected: Signal<Option<SharedString>>,
    drafts: Signal<HashMap<String, Draft>>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
    confirming: Signal<bool>,
    confirmation: Signal<Option<DialogCloser>>,
}

#[derive(Clone, PartialEq, Eq)]
struct Draft {
    message: String,
    scope: SharedString,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            message: String::new(),
            scope: "all".into(),
        }
    }
}

fn stash_id(entry: &StashEntry) -> String {
    format!("{}:{}:{}", entry.index, entry.oid, entry.message)
}

enum Operation {
    Save {
        message: Option<String>,
        include_untracked: bool,
    },
    Update {
        entry: StashEntry,
        action: StashAction,
    },
}

impl Operation {
    fn run(self, context: &AppContext, repo: &RepoRef) -> Result<&'static str> {
        match self {
            Self::Save {
                message,
                include_untracked,
            } => {
                save_stash(
                    context,
                    &repo.workspace_id,
                    Some(&repo.id),
                    message,
                    include_untracked,
                )?;
                Ok("Saved stash")
            }
            Self::Update { entry, action } => {
                update_stash(context, &repo.workspace_id, &repo.id, &entry, action)?;
                Ok(match action {
                    StashAction::Apply => "Applied stash",
                    StashAction::Pop => "Popped stash",
                    StashAction::Drop => "Dropped stash",
                })
            }
        }
    }
}

impl Stashes {
    pub fn new(
        context: Signal<Option<AppContext>>,
        active: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        let state = Self {
            context,
            active,
            busy,
            notice,
            target: signal(None),
            entries: signal(Vec::new()),
            selected: signal(None),
            drafts: signal(HashMap::new()),
            error: signal(None),
            request: signal(0),
            confirming: signal(false),
            confirmation: signal_with(None, SignalEquals::Never),
        };
        effect(move || {
            let _ = active.get();
            state.close();
        });
        state
    }

    pub fn controls(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        view()
            .child(
                button()
                    .child(text("Stash"))
                    .disabled(move || self.busy.get() || self.active.with(Option::is_none))
                    .on_press(move || self.open()),
            )
            .child(dynamic(move || {
                self.target
                    .with(Option::is_some)
                    .then(|| self.editor(on_change.clone()))
            }))
    }

    fn editor(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let submit = on_change.clone();
        let save = on_change.clone();
        let mut actions = view().flex_row().gap_2();
        for (label, action) in [
            ("Apply", StashAction::Apply),
            ("Pop", StashAction::Pop),
            ("Drop", StashAction::Drop),
        ] {
            let complete = on_change.clone();
            actions = actions.child(
                button()
                    .child(text(label))
                    .disabled(move || {
                        self.busy.get()
                            || self.confirming.get()
                            || self.selected.with(Option::is_none)
                    })
                    .on_press(move || self.update(action, complete.clone())),
            );
        }
        dialog()
            .label("Stashes")
            .on_cancel(move || self.dismiss())
            .child(
                view()
                    .gap_3()
                    .p_4()
                    .child(text("Stashes"))
                    .child(
                        select()
                            .placeholder("Select a stash")
                            .items(move || {
                                self.entries.with(|entries| {
                                    entries
                                        .iter()
                                        .map(|entry| {
                                            SelectItem::new(
                                                stash_id(entry),
                                                format!(
                                                    "stash@{{{}}}  {}",
                                                    entry.index, entry.message
                                                ),
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                })
                            })
                            .value(move || SelectValue::from(self.selected.get()))
                            .disabled(move || self.busy.get() || self.entries.with(Vec::is_empty))
                            .on_change(move |id: &Option<SharedString>| {
                                self.selected.set(id.clone())
                            }),
                    )
                    .child(actions)
                    .child(
                        input()
                            .label("Stash message")
                            .placeholder("Stash message")
                            .value(move || self.draft().message)
                            .readonly(move || self.busy.get())
                            .on_change(move |message: &str| {
                                self.edit_draft(|draft| draft.message = message.to_owned())
                            })
                            .on_submit(move |message: &str| {
                                self.edit_draft(|draft| draft.message = message.to_owned());
                                self.save(submit.clone());
                            }),
                    )
                    .child(
                        select()
                            .items(vec![
                                SelectItem::new("all", "Include untracked files"),
                                SelectItem::new("tracked", "Tracked files only"),
                            ])
                            .value(move || SelectValue::from(Some(self.draft().scope)))
                            .disabled(move || self.busy.get())
                            .on_change(move |id: &Option<SharedString>| {
                                if let Some(id) = id {
                                    self.edit_draft(|draft| draft.scope = id.clone());
                                }
                            }),
                    )
                    .child(dynamic(move || self.error.get().map(text)))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(
                                button()
                                    .child(text("Save Stash"))
                                    .disabled(move || self.busy.get() || self.confirming.get())
                                    .on_press(move || self.save(save.clone())),
                            )
                            .child(
                                button()
                                    .child(text("Close"))
                                    .disabled(move || self.busy.get() || self.confirming.get())
                                    .on_press(move || self.dismiss()),
                            ),
                    ),
            )
    }

    fn next_request(self) -> u64 {
        let next = self.request.get_untracked().wrapping_add(1);
        self.request.set(next);
        next
    }

    fn close(self) {
        self.next_request();
        self.target.set(None);
        self.confirming.set(false);
        if let Some(closer) = self.confirmation.get_untracked() {
            self.confirmation.set(None);
            closer.close();
        }
    }

    fn dismiss(self) {
        if !self.busy.get_untracked() && !self.confirming.get_untracked() {
            self.close();
        }
    }

    fn open(self) {
        let Some(repo) = self.active.get_untracked() else {
            return;
        };
        self.error.set(None);
        self.entries.set(Vec::new());
        self.selected.set(None);
        self.target.set(Some(repo));
        self.refresh();
    }

    fn refresh(self) {
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        self.selected.set(None);
        self.entries.set(Vec::new());
        let request = self.next_request();
        spawn(async move {
            let result =
                blocking(move || list_stashes(&context, &repo.workspace_id, Some(&repo.id))).await;
            if self.request.get_untracked() != request {
                return;
            }
            match result {
                Ok(Ok(entries)) => self.entries.set(entries),
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn draft(self) -> Draft {
        self.target.with(|repo| {
            self.drafts.with(|drafts| {
                repo.as_ref()
                    .and_then(|repo| drafts.get(&repo.id))
                    .cloned()
                    .unwrap_or_default()
            })
        })
    }

    fn edit_draft(self, edit: impl FnOnce(&mut Draft)) {
        if let Some(repo) = self.target.get_untracked() {
            self.drafts
                .update(|drafts| edit(drafts.entry(repo.id).or_default()));
        }
    }

    fn save(self, on_change: impl Fn() + 'static) {
        let draft = self.draft();
        let message = draft.message.trim().to_owned();
        self.run(
            Operation::Save {
                message: (!message.is_empty()).then_some(message),
                include_untracked: draft.scope.as_ref() == "all",
            },
            on_change,
        );
    }

    fn update(self, action: StashAction, on_change: impl Fn() + 'static) {
        let Some(id) = self.selected.get_untracked() else {
            return;
        };
        let Some(entry) = self.entries.with_untracked(|entries| {
            entries
                .iter()
                .find(|entry| stash_id(entry) == id.as_ref())
                .cloned()
        }) else {
            return;
        };
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || self.confirming.get_untracked() || !self.is_current(&repo) {
            return;
        }
        let request = self.request.get_untracked();
        self.confirming.set(true);
        spawn(async move {
            let dirty = if action == StashAction::Drop {
                false
            } else {
                let target = repo.clone();
                let result = blocking(move || -> Result<bool> {
                    let repo = context.open_repo(&target.path)?;
                    Ok(!working_copy::status(&repo, &target.id)?.files.is_empty()
                        || !conflict::list_conflicts(&repo)?.is_empty())
                })
                .await;
                if self.request.get_untracked() != request || !self.is_current(&repo) {
                    return;
                }
                match result {
                    Ok(Ok(dirty)) => dirty,
                    Ok(Err(error)) => {
                        self.confirming.set(false);
                        self.report(error.to_string(), true);
                        return;
                    }
                    Err(error) => {
                        self.confirming.set(false);
                        self.report(error.to_string(), true);
                        return;
                    }
                }
            };
            let approved = if action == StashAction::Drop || dirty {
                let label = match action {
                    StashAction::Apply => "Apply",
                    StashAction::Pop => "Pop",
                    StashAction::Drop => "Drop",
                };
                let description = match action {
                    StashAction::Drop => format!(
                        "Permanently drop stash@{{{}}} {}?",
                        entry.index, entry.message,
                    ),
                    _ => format!(
                        "The worktree has local changes. {label} stash@{{{}}} {}?",
                        entry.index, entry.message,
                    ),
                };
                let dialog = alert_dialog()
                    .title(format!("{label} stash?"))
                    .description(description)
                    .cancel("cancel", "Cancel")
                    .close_on_escape(true);
                let dialog = if action == StashAction::Drop {
                    dialog.destructive("confirm", label)
                } else {
                    dialog.action("confirm", label)
                };
                let answer = dialog.show();
                self.confirmation.set(answer.closer());
                let answer = answer.await;
                if self.request.get_untracked() != request || !self.is_current(&repo) {
                    return;
                }
                self.confirmation.set(None);
                match answer {
                    Ok(answer) => answer.action.as_deref() == Some("confirm"),
                    Err(error) => {
                        self.report(error.to_string(), true);
                        false
                    }
                }
            } else {
                true
            };
            self.confirming.set(false);
            if approved {
                self.run(Operation::Update { entry, action }, on_change);
            }
        });
    }

    fn run(self, operation: Operation, on_change: impl Fn() + 'static) {
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || self.confirming.get_untracked() || !self.is_current(&repo) {
            return;
        }
        let saving = matches!(&operation, Operation::Save { .. });
        let request = self.request.get_untracked();
        self.busy.set(true);
        self.error.set(None);
        let target = repo.clone();
        spawn(async move {
            let result = blocking(move || operation.run(&context, &target)).await;
            self.busy.set(false);
            if saving && matches!(&result, Ok(Ok(_))) {
                self.drafts.update(|drafts| {
                    if let Some(draft) = drafts.get_mut(&repo.id) {
                        draft.message.clear();
                    }
                });
            }
            if !self.is_current(&repo) {
                return;
            }
            let editor_is_current = self.request.get_untracked() == request;
            match result {
                Ok(Ok(message)) => {
                    self.notice.set(message.into());
                }
                Ok(Err(error)) => self.report(error.to_string(), editor_is_current),
                Err(error) => self.report(error.to_string(), editor_is_current),
            }
            if editor_is_current {
                self.refresh();
            }
            on_change();
        });
    }

    fn report(self, message: String, editor_is_current: bool) {
        let message = SharedString::from(message);
        if editor_is_current {
            self.error.set(Some(message.clone()));
        }
        self.notice.set(message);
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.active
            .with_untracked(|repo| repo.as_ref() == Some(target))
    }
}
