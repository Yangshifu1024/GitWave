use std::path::Path;

use gitwave_core::domain::{hooks::HookInfo, workspace::RepoRef};
use gitwave_core::infrastructure::git::{git2_adapter::open_local, hooks};
use nsh_base::button;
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
        dynamic(move || self.target.with(Option::is_some).then(|| self.editor()))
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

    fn editor(self) -> impl IntoElement {
        ui::titled_dialog(
            || nsh_core::t!("repo.hooks.title"),
            move || self.cancel(),
            720.0,
            |body| {
                body.child(ui::dialog_description(|| {
                    nsh_core::t!("repo.hooks.description")
                }))
                .child(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(self.hook_list())
                        .child(self.script_editor()),
                )
                .child(dynamic(move || self.error.get().map(ui::dialog_error)))
                .child(
                    ui::dialog_actions().child(
                        ui::dialog_primary()
                            .child(text(move || {
                                self.selected.get().map_or_else(
                                    || nsh_core::t!("common.save"),
                                    |name| nsh_core::t!("repo.hooks.saveName", name = name),
                                )
                            }))
                            .disabled(move || {
                                self.busy.get()
                                    || self.baseline.with(|original| {
                                        original.as_ref().is_none_or(|original| {
                                            self.script.with(|draft| draft == original)
                                        })
                                    })
                            })
                            .on_press(move || self.save()),
                    ),
                )
            },
        )
    }

    fn hook_list(self) -> impl IntoElement {
        virtual_list(
            move || self.entries.with(Vec::len),
            move |row| {
                let entry = self.entries.with(|entries| entries.get(row.index()).cloned());
                let Some(entry) = entry else {
                    return view().into_element();
                };
                let name = SharedString::from(entry.name);
                let selected_name = name.clone();
                let action = name.clone();
                button()
                    .app_class("h-7 w-full flex-row items-center gap-2 rounded-md px-2 text-left hover:bg-accent selected:bg-accent")
                    .selected(move || self.selected.with(|selected| selected.as_ref() == Some(&selected_name)))
                    .disabled(self.busy)
                    .accessibility_label(Some(name.clone()))
                    .child(
                        view()
                            .size(px(6.0))
                            .flex_none()
                            .app_class(if entry.exists {
                                "rounded-full bg-primary"
                            } else {
                                "rounded-full border border-border"
                            }),
                    )
                    .child(
                        text(name)
                            .flex_1()
                            .min_w(px(0.0))
                            .app_class("font-mono text-xs")
                            .truncate(),
                    )
                    .on_press(move || self.select(action.clone()))
                    .into_element()
            },
        )
        .estimated_item_size(px(30.0))
        .w(px(176.0))
        .h(px(318.0))
        .flex_none()
    }

    fn script_editor(self) -> impl IntoElement {
        let font_size = crate::appearance::code_size();
        view().min_w(px(0.0)).flex_1().child(dynamic(move || {
            let Some(name) = self.selected.get() else {
                return ui::dialog_label(|| nsh_core::t!("repo.hooks.selectHint")).into_element();
            };
            view()
                .gap_2()
                .child(dynamic(move || {
                    self.selected_entry().map(|entry| {
                        text(nsh_core::t!(
                            "repo.hooks.actualPath",
                            path = entry.actual_path
                        ))
                        .select_text()
                        .app_class("font-mono text-[11px] text-muted-foreground")
                    })
                }))
                .child(
                    ui::dialog_input()
                        .label(|| nsh_core::t!("repo.hooks.script"))
                        .placeholder(move || {
                            nsh_core::t!("repo.hooks.scriptPlaceholder", name = &name)
                        })
                        .app_class("font-mono rounded-md border border-input bg-popover p-2")
                        .text_size(font_size)
                        .multiline(true)
                        .h(px(280.0))
                        .w_full()
                        .value(self.script)
                        .readonly(move || self.busy.get() || self.baseline.with(Option::is_none))
                        .on_change(move |script: &str| self.script.set(script.to_owned())),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(
                            ui::dialog_secondary()
                                .child(text(|| nsh_core::t!("repo.hooks.insertSample")))
                                .accessibility_label(|| {
                                    Some(nsh_core::t!("repo.hooks.insertSampleTitle").into())
                                })
                                .disabled(move || {
                                    self.busy.get()
                                        || self.baseline.with(Option::is_none)
                                        || self
                                            .selected
                                            .with(|name| name.as_deref() != Some("pre-commit"))
                                })
                                .on_press(move || self.script.set(PRE_COMMIT_SAMPLE.to_owned())),
                        )
                        .child(
                            ui::dialog_secondary()
                                .child(text(|| nsh_core::t!("repo.hooks.reload")))
                                .disabled(self.busy)
                                .on_press(move || {
                                    if let Some(name) = self.selected.get_untracked() {
                                        self.select(name);
                                    }
                                }),
                        ),
                )
                .into_element()
        }))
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
