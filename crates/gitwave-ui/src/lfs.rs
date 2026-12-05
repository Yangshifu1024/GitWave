use std::path::Path;

use gitwave_core::domain::{lfs::LfsStatus, workspace::RepoRef};
use gitwave_core::infrastructure::git::{git2_adapter::open_local, lfs};
use nsh_core::prelude::*;

use crate::{chrome, ui};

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
        dynamic(move || {
            self.target
                .with(Option::is_some)
                .then(|| self.editor(refresh))
        })
    }

    fn editor(self, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        let close = move || self.cancel();
        let title = || nsh_core::t!("repo.lfs.title");
        ui::dialog()
            .label(title)
            .on_cancel(close)
            .child(ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(ui::dialog_heading_with_close(title, close, self.busy))
                    .child(ui::dialog_description(|| {
                        nsh_core::t!("repo.lfs.description")
                    }))
                    .child(dynamic(move || {
                        self.state.with(|status| match status {
                            Some(status) if !status.available => Some(
                                text(|| nsh_core::t!("repo.lfs.unavailable"))
                                    .app_class("rounded-lg bg-muted p-2 text-xs")
                                    .into_element(),
                            ),
                            Some(status) if status.installed => Some(
                                ui::dialog_label(|| nsh_core::t!("repo.lfs.installedNote"))
                                    .into_element(),
                            ),
                            Some(_) => Some(
                                ui::dialog_secondary()
                                    .self_start()
                                    .child(text(|| nsh_core::t!("repo.lfs.installButton")))
                                    .disabled(self.busy)
                                    .on_press(move || self.run(Action::Install, refresh))
                                    .into_element(),
                            ),
                            None if self.busy.get() => Some(
                                ui::dialog_label(|| nsh_core::t!("common.loading")).into_element(),
                            ),
                            None => None,
                        })
                    }))
                    .child(self.patterns(refresh))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                ui::focused_dialog_input(close)
                                    .label(|| nsh_core::t!("repo.lfs.patternLabel"))
                                    .placeholder(|| nsh_core::t!("repo.lfs.patternPlaceholder"))
                                    .value(self.pattern)
                                    .readonly(self.busy)
                                    .min_w(px(0.0))
                                    .flex_1()
                                    .on_change(move |pattern: &str| {
                                        self.pattern.set(pattern.to_owned())
                                    })
                                    .on_submit(move |_: &str| self.track(refresh)),
                            )
                            .child(
                                ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("repo.lfs.track")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self
                                                .pattern
                                                .with(|pattern| pattern.trim().is_empty())
                                    })
                                    .on_press(move || self.track(refresh)),
                            ),
                    )
                    .child(dynamic(move || self.error.get().map(ui::dialog_error))),
                480.0,
                false,
                close,
            ))
    }

    fn patterns(self, refresh: impl Fn() + Copy + 'static) -> impl IntoElement {
        let count = move || {
            self.state
                .with(|status| status.as_ref().map_or(0, |status| status.patterns.len()))
        };
        view()
            .app_class("rounded-xl bg-muted p-3")
            .child(dynamic(move || {
                (count() == 0).then(|| {
                    text(|| nsh_core::t!("repo.lfs.noPatterns"))
                        .app_class("text-xs italic text-muted-foreground")
                })
            }))
            .child(
                virtual_list(count, move |row| {
                    self.state
                        .with(|status| status.as_ref()?.patterns.get(row.index()).cloned())
                        .map_or_else(view, |pattern| {
                            let action = pattern.clone();
                            let accessible_pattern = pattern.clone();
                            view()
                                .h(px(30.0))
                                .w_full()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .app_class("rounded-md border border-border")
                                .child(
                                    text(pattern)
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .app_class("font-mono text-xs")
                                        .truncate(),
                                )
                                .child(
                                    ui::dialog_secondary()
                                        .size(px(24.0))
                                        .px_0()
                                        .accessibility_label(move || {
                                            Some(
                                                nsh_core::t!(
                                                    "repo.lfs.stopTrackingName",
                                                    pattern = &accessible_pattern,
                                                )
                                                .into(),
                                            )
                                        })
                                        .child(chrome::icon(chrome::glyph::CLOSE, 13.0))
                                        .disabled(self.busy)
                                        .on_press(move || {
                                            self.run(Action::Untrack(action.clone()), refresh)
                                        }),
                                )
                        })
                })
                .estimated_item_size(px(32.0))
                .h(move || px(count().min(6) as f32 * 32.0)),
            )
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
