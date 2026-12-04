use std::path::Path;

use gitwave_core::domain::{hooks::HookInfo, workspace::RepoRef};
use gitwave_core::infrastructure::git::{git2_adapter::open_local, hooks};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::prelude::*;

use crate::ui;

const PRE_COMMIT_SAMPLE: &str = "#!/bin/sh\n# Exit with a non-zero status to reject the commit.\n";

#[derive(Clone, Copy)]
pub(crate) struct Hooks {
    owner: Owner,
    repository: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    target: Signal<Option<RepoRef>>,
    entries: Signal<Vec<HookInfo>>,
    selected: Signal<Option<SharedString>>,
    script: Signal<String>,
    baseline: Signal<Option<String>>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
}

impl Hooks {
    pub(crate) fn new(
        repository: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            repository,
            busy,
            notice,
            target: signal(None),
            entries: signal(Vec::new()),
            selected: signal(None),
            script: signal(String::new()),
            baseline: signal(None),
            error: signal(None),
            request: signal(0),
        };
        effect(move || {
            let _ = repository.get();
            state.close();
        });
        state
    }

    pub(crate) fn dialogs(self) -> impl IntoElement {
        dynamic(move || self.target.get().map(|target| self.editor(target)))
    }

    fn advance(self) -> u64 {
        let request = self.request.get_untracked().wrapping_add(1);
        self.request.set(request);
        request
    }

    fn close(self) {
        self.advance();
        self.target.set(None);
    }

    fn cancel(self) {
        if !self.busy.get_untracked() {
            self.close();
        }
    }

    pub(crate) fn open(self) {
        let Some(repo) = self.repository.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let request = self.advance();
        self.entries.set(Vec::new());
        self.selected.set(None);
        self.baseline.set(None);
        self.script.set(String::new());
        self.error.set(None);
        self.target.set(Some(repo.clone()));
        ui::spawn_for(self.owner, async move {
            let result =
                blocking(move || hooks::list_hooks(&open_local(Path::new(&repo.path))?)).await;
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

    fn select(self, name: SharedString) {
        let Some(repo) = self.target.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let request = self.advance();
        self.selected.set(Some(name.clone()));
        self.baseline.set(None);
        self.script.set(String::new());
        self.error.set(None);
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let repo = open_local(Path::new(&repo.path))?;
                hooks::read_hook(&repo, &name)
            })
            .await;
            if self.request.get_untracked() != request {
                return;
            }
            match result {
                Ok(Ok(script)) => {
                    self.script.set(script.clone());
                    self.baseline.set(Some(script));
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn selected_entry(self) -> Option<HookInfo> {
        let selected = self.selected.get()?;
        self.entries.with(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == selected.as_ref())
                .cloned()
        })
    }

    fn editor(self, target: RepoRef) -> impl IntoElement {
        let font_size = crate::appearance::code_size();
        crate::ui::dialog()
            .label(|| nsh_core::t!("repo.hooks.title"))
            .on_cancel(move || self.cancel())
            .child(ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("repo.hooks.title"),
                        move || self.cancel(),
                    ))
                    .child(text(target.path).select_text())
                    .child(
                        ui::dialog_select("Hook", move || self.selected.get())
                            .items(move || {
                                self.entries.with(|entries| {
                                    entries
                                        .iter()
                                        .map(|entry| {
                                            SelectItem::new(entry.name.clone(), entry.name.clone())
                                        })
                                        .collect::<Vec<_>>()
                                })
                            })
                            .value(move || SelectValue::from(self.selected.get()))
                            .disabled(move || self.busy.get() || self.entries.with(Vec::is_empty))
                            .on_change(move |name: &Option<SharedString>| {
                                if let Some(name) = name {
                                    self.select(name.clone());
                                }
                            }),
                    )
                    .child(dynamic(move || {
                        self.selected_entry().map(|entry| {
                            let status = if !entry.exists {
                                "Missing"
                            } else if cfg!(unix) && entry.executable {
                                "Executable"
                            } else if cfg!(unix) {
                                "Execute permission missing"
                            } else {
                                "Installed"
                            };
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(text(status))
                                .child(text(entry.actual_path).select_text())
                        })
                    }))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("repo.hooks.script"))
                            .app_class("font-mono rounded-md border border-input bg-popover p-2")
                            .text_size(font_size)
                            .multiline(true)
                            .h(px(240.0))
                            .value(self.script)
                            .readonly(move || {
                                self.busy.get() || self.baseline.with(Option::is_none)
                            })
                            .on_change(move |script: &str| self.script.set(script.to_owned())),
                    )
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("common.save")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.baseline.with(|original| {
                                                original.as_ref().is_none_or(|original| {
                                                    self.script.with(|draft| draft == original)
                                                })
                                            })
                                    })
                                    .on_press(move || self.save()),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("repo.hooks.insertSample")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.baseline.with(Option::is_none)
                                            || self
                                                .selected
                                                .with(|name| name.as_deref() != Some("pre-commit"))
                                    })
                                    .on_press(move || {
                                        self.script.set(PRE_COMMIT_SAMPLE.to_owned())
                                    }),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("repo.hooks.reload")))
                                    .disabled(move || {
                                        self.busy.get() || self.selected.with(Option::is_none)
                                    })
                                    .on_press(move || {
                                        if let Some(name) = self.selected.get_untracked() {
                                            self.select(name);
                                        }
                                    }),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(self.busy)
                                    .on_press(move || self.cancel()),
                            ),
                    ),
                690.0,
            ))
    }

    fn save(self) {
        let Some(((repo, entry), original)) = self
            .target
            .get_untracked()
            .zip(self.selected_entry())
            .zip(self.baseline.get_untracked())
        else {
            return;
        };
        let script = self.script.get_untracked();
        if self.busy.get_untracked() || script == original {
            return;
        }
        let request = self.request.get_untracked();
        self.error.set(None);
        self.busy.set(true);
        ui::spawn_for(self.owner, async move {
            let saved = script.clone();
            let name = entry.name.clone();
            let result = blocking(move || save_hook(&repo, &entry, &original, &saved)).await;
            self.busy.set(false);
            if self.request.get_untracked() != request {
                return;
            }
            match result {
                Ok(Ok(entries)) => {
                    self.entries.set(entries);
                    self.baseline.set(Some(script));
                    self.notice
                        .set(nsh_core::t!("repo.hooks.saved", name = name).into());
                }
                Ok(Err(error)) => self.error.set(Some(error.into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }
}

fn save_hook(
    target: &RepoRef,
    entry: &HookInfo,
    original: &str,
    script: &str,
) -> Result<Vec<HookInfo>, String> {
    let repo = open_local(Path::new(&target.path)).map_err(|error| error.to_string())?;
    let hooks_dir = hooks::hooks_dir(&repo).map_err(|error| error.to_string())?;
    if hooks_dir.join(&entry.name) != Path::new(&entry.actual_path) {
        return Err("The repository's hooks directory changed. Reopen Git Hooks.".into());
    }
    let fresh = hooks::read_hook(&repo, &entry.name).map_err(|error| error.to_string())?;
    if fresh != original {
        return Err("The hook changed on disk. Reload it before saving.".into());
    }
    hooks::write_hook(&repo, &entry.name, script).map_err(|error| error.to_string())?;
    hooks::list_hooks(&repo).map_err(|error| error.to_string())
}
