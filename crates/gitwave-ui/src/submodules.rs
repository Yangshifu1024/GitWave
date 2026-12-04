use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gitwave_core::{
    application::{
        AppContext,
        use_cases::{
            add_submodule_in_repo, deinit_submodule_in_repo, init_submodule_in_repo,
            list_submodules_in_repo, update_submodule_in_repo,
        },
    },
    domain::{
        error::{AppError, Result},
        workspace::RepoRef,
    },
    infrastructure::git::submodule::SubmoduleInfo,
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub(crate) struct Submodules {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repo: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    target: Signal<Option<RepoRef>>,
    entries: Signal<Vec<SubmoduleInfo>>,
    selected: Signal<Option<SharedString>>,
    confirm_remove: Signal<Option<SubmoduleInfo>>,
    url: Signal<String>,
    path: Signal<String>,
    recursive: Signal<bool>,
    cancel: Signal<Option<Arc<AtomicBool>>>,
    error: Signal<Option<SharedString>>,
}

enum Action {
    Add { url: String, path: String },
    Init(SubmoduleInfo),
    Update(SubmoduleInfo, bool),
    Deinit(SubmoduleInfo),
}

impl Action {
    fn run(
        self,
        context: &AppContext,
        repo: &RepoRef,
        flag: Option<Arc<AtomicBool>>,
    ) -> Result<&'static str> {
        let ws = &repo.workspace_id;
        let id = &repo.id;
        if let Self::Init(entry) | Self::Update(entry, _) | Self::Deinit(entry) = &self {
            let current = list_submodules_in_repo(context, ws, id)?;
            if !current.iter().any(|current| {
                current.name == entry.name && current.path == entry.path && current.url == entry.url
            }) {
                return Err(AppError::version_conflict(
                    "git.submodule_target_changed",
                    "The submodule changed. Review the updated submodule list.",
                ));
            }
        }
        match self {
            Self::Add { url, path } => {
                add_submodule_in_repo(context, ws, id, url, path, flag, None)?;
                Ok("Added submodule")
            }
            Self::Init(entry) => {
                init_submodule_in_repo(context, ws, id, &entry.name)?;
                Ok("Initialized submodule")
            }
            Self::Update(entry, recursive) => {
                update_submodule_in_repo(context, ws, id, &entry.name, recursive, flag, None)?;
                Ok("Updated submodule")
            }
            Self::Deinit(entry) => {
                deinit_submodule_in_repo(context, ws, id, &entry.name)?;
                Ok("Unregistered submodule")
            }
        }
    }
}

impl Submodules {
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
            target: signal(None),
            entries: signal_with(Vec::new(), SignalEquals::Never),
            selected: signal(None),
            confirm_remove: signal_with(None, SignalEquals::Never),
            url: signal(String::new()),
            path: signal(String::new()),
            recursive: signal(false),
            cancel: signal_with(None, SignalEquals::Never),
            error: signal(None),
        };
        effect(move || {
            let _ = repo.get();
            state.target.set(None);
        });
        state
    }

    pub(crate) fn button(self) -> impl IntoElement {
        crate::chrome::resource_button()
            .child(text(|| nsh_core::t!("submodules.title")))
            .disabled(move || self.busy.get() || self.repo.with(Option::is_none))
            .on_press(move || self.open())
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        dynamic(move || {
            self.target
                .with(Option::is_some)
                .then(|| self.editor(on_change.clone()))
        })
    }

    fn open(self) {
        let Some(repo) = self.repo.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.entries.set(Vec::new());
        self.selected.set(None);
        self.confirm_remove.set(None);
        self.url.set(String::new());
        self.path.set(String::new());
        self.recursive.set(false);
        self.target.set(Some(repo));
        self.run(None, || {});
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.target.set(None);
        }
    }

    fn selection(self) -> Option<SubmoduleInfo> {
        let selected = self.selected.get()?;
        self.entries.with(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == selected.as_ref())
                .cloned()
        })
    }

    fn editor(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let after_init = on_change.clone();
        let after_update = on_change.clone();
        let after_deinit = on_change.clone();
        crate::ui::dialog()
            .label(|| nsh_core::t!("submodules.title"))
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("submodules.title"),
                        move || self.close(),
                    ))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        crate::ui::dialog_select(
                            || nsh_core::t!("submodules.select"),
                            move || self.selection().map(|entry| entry.path.into()),
                        )
                        .items(move || {
                            self.entries.with(|entries| {
                                entries
                                    .iter()
                                    .map(|entry| {
                                        let state = match (entry.initialized, entry.in_sync) {
                                            (false, _) => nsh_core::t!("submodules.notInitialized"),
                                            (true, true) => nsh_core::t!("submodules.current"),
                                            (true, false) => {
                                                nsh_core::t!("submodules.updateAvailable")
                                            }
                                        };
                                        SelectItem::new(
                                            entry.name.clone(),
                                            format!("{} · {state}", entry.path),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .value(move || SelectValue::from(self.selected.get()))
                        .disabled(move || self.busy.get() || self.entries.with(Vec::is_empty))
                        .on_change(move |value: &Option<SharedString>| {
                            self.confirm_remove.set(None);
                            self.selected.set(value.clone())
                        }),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("submodules.actions.init")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self
                                                .selection()
                                                .is_none_or(|entry| entry.initialized)
                                    })
                                    .on_press(move || {
                                        if let Some(entry) = self.selection() {
                                            self.run(Some(Action::Init(entry)), after_init.clone());
                                        }
                                    }),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("submodules.actions.update")))
                                    .disabled(move || {
                                        self.busy.get() || self.selected.with(Option::is_none)
                                    })
                                    .on_press(move || {
                                        if let Some(entry) = self.selection() {
                                            self.run(
                                                Some(Action::Update(
                                                    entry,
                                                    self.recursive.get_untracked(),
                                                )),
                                                after_update.clone(),
                                            );
                                        }
                                    }),
                            )
                            .child(
                                crate::ui::dialog_danger()
                                    .child(text(|| nsh_core::t!("submodules.actions.deinit")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self
                                                .selection()
                                                .is_none_or(|entry| !entry.initialized)
                                    })
                                    .on_press(move || self.confirm_remove.set(self.selection())),
                            ),
                    )
                    .child(
                        crate::ui::dialog_select(
                            || nsh_core::t!("submodules.updateScope"),
                            move || {
                                Some(if self.recursive.get() {
                                    nsh_core::t!("submodules.updateRecursive").into()
                                } else {
                                    nsh_core::t!("submodules.updateSingle").into()
                                })
                            },
                        )
                        .items(|| {
                            vec![
                                SelectItem::new("single", nsh_core::t!("submodules.updateSingle")),
                                SelectItem::new(
                                    "recursive",
                                    nsh_core::t!("submodules.updateRecursive"),
                                ),
                            ]
                        })
                        .value(move || {
                            SelectValue::from(Some(SharedString::from(if self.recursive.get() {
                                "recursive"
                            } else {
                                "single"
                            })))
                        })
                        .disabled(self.busy)
                        .on_change(move |value: &Option<SharedString>| {
                            self.recursive.set(value.as_deref() == Some("recursive"))
                        }),
                    )
                    .child(dynamic(move || {
                        self.confirm_remove.get().map(|entry| {
                            let complete = after_deinit.clone();
                            crate::ui::confirm(
                                format!(
                                    "{}
{}",
                                    nsh_core::t!("submodules.deinit.title", name = entry.path),
                                    nsh_core::t!("submodules.deinit.description")
                                ),
                                || nsh_core::t!("submodules.actions.deinit"),
                                true,
                                move || self.deinit(complete.clone()),
                                move || self.confirm_remove.set(None),
                            )
                        })
                    }))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("submodules.add.urlPlaceholder"))
                            .placeholder(|| nsh_core::t!("submodules.add.urlPlaceholder"))
                            .value(self.url)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.url.set(value.to_owned())),
                    )
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("submodules.path"))
                            .placeholder(|| nsh_core::t!("submodules.add.pathPlaceholder"))
                            .value(self.path)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.path.set(value.to_owned())),
                    )
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("submodules.add.button")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.url.with(|s| s.trim().is_empty())
                                            || self.path.with(|s| s.trim().is_empty())
                                    })
                                    .on_press(move || {
                                        let url = self.url.get_untracked().trim().to_owned();
                                        let path = self.path.get_untracked().trim().to_owned();
                                        if !url.is_empty() && !path.is_empty() {
                                            self.run(
                                                Some(Action::Add { url, path }),
                                                on_change.clone(),
                                            );
                                        }
                                    }),
                            )
                            .child(dynamic(move || {
                                self.cancel.with(Option::is_some).then(|| {
                                    crate::ui::dialog_secondary()
                                        .child(text(|| nsh_core::t!("common.cancel")))
                                        .on_press(move || {
                                            if let Some(flag) = self.cancel.get_untracked() {
                                                flag.store(true, Ordering::Release);
                                            }
                                        })
                                })
                            }))
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(self.busy)
                                    .on_press(move || self.close()),
                            ),
                    ),
                520.0,
            ))
    }

    fn deinit(self, on_change: impl Fn() + 'static) {
        let Some(entry) = self.confirm_remove.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || !entry.initialized {
            return;
        }
        self.confirm_remove.set(None);
        self.run(Some(Action::Deinit(entry)), on_change);
    }

    fn run(self, action: Option<Action>, on_change: impl Fn() + 'static) {
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&repo) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let cancel = matches!(&action, Some(Action::Add { .. } | Action::Update(..)))
            .then(|| Arc::new(AtomicBool::new(false)));
        self.cancel.set(cancel.clone());
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let outcome = action.map(|action| action.run(&context, &target, cancel));
                let refreshed = list_submodules_in_repo(&context, &target.workspace_id, &target.id);
                (outcome, refreshed)
            })
            .await;
            self.cancel.set(None);
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok((outcome, refreshed)) => {
                    match refreshed {
                        Ok(entries) => self.entries.set(entries),
                        Err(error) => self.error.set(Some(error.to_string().into())),
                    }
                    match outcome {
                        Some(Ok(message)) => {
                            self.notice.set(message.into());
                            on_change();
                        }
                        Some(Err(error)) => {
                            self.error.set(Some(error.to_string().into()));
                            on_change();
                        }
                        None => {}
                    }
                }
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.target
            .with_untracked(|repo| repo.as_ref() == Some(target))
            && self
                .repo
                .with_untracked(|repo| repo.as_ref() == Some(target))
    }
}
