use std::path::Path;

use gitwave_core::domain::{lfs::LfsStatus, workspace::RepoRef};
use gitwave_core::infrastructure::git::{git2_adapter::open_local, lfs};
use nsh_core::prelude::*;

use crate::ui;

enum Action {
    Load,
    Install,
    Track(String),
    Untrack(String),
}

#[derive(Clone, Copy)]
pub(crate) struct Lfs {
    owner: Owner,
    repository: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    target: Signal<Option<RepoRef>>,
    state: Signal<Option<LfsStatus>>,
    pattern: Signal<String>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
}

impl Lfs {
    pub(crate) fn new(repository: Signal<Option<RepoRef>>, busy: Signal<bool>) -> Self {
        let state = Self {
            owner: Owner::current(),
            repository,
            busy,
            target: signal(None),
            state: signal_with(None, SignalEquals::Never),
            pattern: signal(String::new()),
            error: signal(None),
            request: signal(0),
        };
        effect(move || {
            let _ = repository.get();
            state.close();
        });
        state
    }

    pub(crate) fn open(self) {
        let Some(target) = self.repository.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.target.set(Some(target));
        self.state.set(None);
        self.pattern.set(String::new());
        self.run(Action::Load, || {});
    }

    fn close(self) {
        self.next_request();
        self.target.set(None);
    }

    fn next_request(self) -> u64 {
        let request = self.request.get_untracked().wrapping_add(1);
        self.request.set(request);
        request
    }

    fn cancel(self) {
        if !self.busy.get_untracked() {
            self.close();
        }
    }

    pub(crate) fn dialogs(self, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        dynamic(move || self.target.get().map(|repo| self.editor(repo, refresh)))
    }

    fn editor(self, target: RepoRef, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        crate::ui::dialog()
            .label(|| nsh_core::t!("repo.lfs.title"))
            .on_cancel(move || self.cancel())
            .child(ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("repo.lfs.title"),
                        move || self.cancel(),
                    ))
                    .child(text(target.path).select_text())
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(dynamic(move || {
                        self.state.with(|status| match status {
                            Some(status) if !status.available => {
                                Some(text(|| nsh_core::t!("repo.lfs.unavailable")))
                            }
                            Some(status) if status.installed => {
                                Some(text(|| nsh_core::t!("repo.lfs.installedNote")))
                            }
                            None if self.busy.get() => {
                                Some(text(|| nsh_core::t!("common.loading")))
                            }
                            _ => None,
                        })
                    }))
                    .child(dynamic(move || {
                        self.state
                            .with(|status| {
                                status
                                    .as_ref()
                                    .is_some_and(|status| status.available && !status.installed)
                            })
                            .then(|| {
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("repo.lfs.installButton")))
                                    .disabled(self.busy)
                                    .on_press(move || self.run(Action::Install, refresh))
                            })
                    }))
                    .child(
                        virtual_list(
                            move || {
                                self.state.with(|status| {
                                    status.as_ref().map_or(0, |status| status.patterns.len())
                                })
                            },
                            move |row| {
                                self.state
                                    .with(|status| {
                                        status.as_ref()?.patterns.get(row.index()).cloned()
                                    })
                                    .map_or_else(view, |pattern| {
                                        view()
                                            .h(px(30.0))
                                            .w_full()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(text(pattern.clone()).flex_1().truncate())
                                            .child(
                                                crate::ui::dialog_secondary()
                                                    .child(text(|| {
                                                        nsh_core::t!("repo.lfs.stopTracking")
                                                    }))
                                                    .disabled(self.busy)
                                                    .on_press(move || {
                                                        self.run(
                                                            Action::Untrack(pattern.clone()),
                                                            refresh,
                                                        )
                                                    }),
                                            )
                                    })
                            },
                        )
                        .estimated_item_size(px(30.0))
                        .h(move || {
                            px(self.state.with(|status| {
                                status
                                    .as_ref()
                                    .map_or(0, |status| status.patterns.len().min(6))
                                    as f32
                                    * 30.0
                            }))
                        }),
                    )
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_input()
                                    .label(|| nsh_core::t!("repo.lfs.patternLabel"))
                                    .placeholder(|| nsh_core::t!("repo.lfs.patternPlaceholder"))
                                    .value(self.pattern)
                                    .readonly(self.busy)
                                    .flex_1()
                                    .on_change(move |pattern: &str| {
                                        self.pattern.set(pattern.to_owned())
                                    })
                                    .on_submit(move |_: &str| self.track(refresh)),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("repo.lfs.track")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self
                                                .pattern
                                                .with(|pattern| pattern.trim().is_empty())
                                    })
                                    .on_press(move || self.track(refresh)),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(self.busy)
                                    .on_press(move || self.cancel()),
                            ),
                    ),
                510.0,
            ))
    }

    fn track(self, refresh: impl Fn() + 'static) {
        let pattern = self.pattern.get_untracked();
        if !pattern.trim().is_empty() {
            self.run(Action::Track(pattern.trim().to_owned()), refresh);
        }
    }

    fn run(self, action: Action, refresh: impl Fn() + 'static) {
        let Some(target) = self.target.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let modifies_repo = !matches!(action, Action::Load);
        let clear_pattern = matches!(action, Action::Track(_));
        let request = self.next_request();
        self.error.set(None);
        self.busy.set(true);
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || make_change(&target, action)).await;
            self.busy.set(false);
            if self.request.get_untracked() != request {
                return;
            }
            match result {
                Ok(Ok(status)) => {
                    self.state.set(Some(status));
                    if clear_pattern {
                        self.pattern.set(String::new());
                    }
                    if modifies_repo {
                        refresh();
                    }
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }
}

fn make_change(target: &RepoRef, action: Action) -> gitwave_core::domain::error::Result<LfsStatus> {
    let repo = open_local(Path::new(&target.path))?;
    match action {
        Action::Load => {}
        Action::Install => {
            lfs::lfs_install(&repo)?;
        }
        Action::Track(pattern) => lfs::track_pattern(&repo, &pattern)?,
        Action::Untrack(pattern) => lfs::untrack_pattern(&repo, &pattern)?,
    }
    Ok(LfsStatus {
        available: lfs::lfs_available(),
        installed: lfs::lfs_installed(&repo)?,
        patterns: lfs::list_tracked_patterns(&repo)?,
    })
}
