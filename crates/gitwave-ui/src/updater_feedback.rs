use nsh_base::{ButtonElement, progress, text_view};
use nsh_core::{
    element::batch,
    prelude::*,
    runtime::{UpdatePrompt, UpdatePromptOptions, prompt_for_update, set_update_presenter},
    t,
};

use crate::ui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Download,
    Stage,
    Restart,
    OpenLink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Checking { quiet: bool },
    Available,
    Working(Operation),
    Ready,
    Staged,
    Failed(Operation, String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Transfer {
    received: u64,
    total: Option<u64>,
}

impl Transfer {
    fn percent(self) -> Option<f32> {
        self.total
            .filter(|total| *total > 0 && self.received < *total)
            .map(|total| (self.received as f64 * 100.0 / total as f64).floor() as f32)
    }

    fn received_all(self) -> bool {
        self.total
            .is_some_and(|total| total > 0 && self.received >= total)
    }

    fn label(self) -> String {
        let megabytes = |bytes| format!("{:.1}", bytes as f64 / 1_000_000.0);
        let received = megabytes(self.received);
        if let Some(total) = self.total.filter(|total| *total > 0) {
            t!(
                "updater.progress.receivedOfTotal",
                received = received,
                total = megabytes(total)
            )
        } else {
            t!("updater.progress.received", received = received)
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Updates {
    owner: Owner,
    phase: Signal<Phase>,
    prompt: Stored<Option<UpdatePrompt>>,
    visible: Signal<bool>,
    checked: Signal<bool>,
    transfer: Signal<Transfer>,
    git_busy: Signal<bool>,
}

impl Updates {
    pub(crate) fn new(git_busy: Signal<bool>) -> Self {
        let updates = Self {
            owner: Owner::current(),
            phase: signal(Phase::Idle),
            prompt: stored(None),
            visible: signal(false),
            checked: signal(false),
            transfer: signal(Transfer::default()),
            git_busy,
        };
        set_update_presenter(move |prompt| updates.present(prompt));
        updates
    }

    fn present(self, prompt: &UpdatePrompt) -> bool {
        // The SDK can use its fallback alert if our main window went away
        // or this check was initiated outside the workbench.
        if !self.owner.is_live()
            || !self
                .phase
                .with_untracked(|phase| matches!(phase, Phase::Checking { .. }))
        {
            return false;
        }
        self.prompt.with(|slot| *slot = Some(prompt.clone()));
        batch(|| {
            self.phase.set(Phase::Available);
            self.visible.set(true);
        });
        true
    }

    pub(crate) fn checked(self) -> bool {
        self.checked.get_untracked()
    }

    pub(crate) fn busy(self) -> bool {
        self.phase.with(|phase| *phase != Phase::Idle)
    }

    pub(crate) fn needs_uncovered_window(self) -> bool {
        self.visible.get()
            || self
                .phase
                .with(|phase| matches!(phase, Phase::Checking { quiet: false }))
    }

    pub(crate) fn installing(self) -> bool {
        self.phase.with_untracked(|phase| {
            matches!(phase, Phase::Working(Operation::Stage | Operation::Restart))
        })
    }

    pub(crate) fn check(self, quiet: bool) {
        if self.phase.get_untracked() != Phase::Idle {
            return;
        }
        self.checked.set(true);
        self.phase.set(Phase::Checking { quiet });
        ui::spawn_for(self.owner, async move {
            prompt_for_update(UpdatePromptOptions::default().quiet(quiet)).await;
            // The SDK presents no-update and check errors itself. Its return
            // carries no result, and the presenter may already own an offer.
            if self.phase.get_untracked() == (Phase::Checking { quiet }) {
                self.phase.set(Phase::Idle);
            }
        });
    }

    fn dismiss(self) {
        match self.phase.get_untracked() {
            Phase::Working(Operation::Download) => self.visible.set(false),
            Phase::Working(_) => {}
            _ => self.clear(),
        }
    }

    fn clear(self) {
        self.visible.set(false);
        self.prompt.with(|slot| *slot = None);
        self.phase.set(Phase::Idle);
    }

    fn perform(self, operation: Operation) {
        let allowed = match self.phase.get_untracked() {
            Phase::Available => matches!(operation, Operation::Download | Operation::OpenLink),
            Phase::Ready => matches!(operation, Operation::Stage | Operation::Restart),
            Phase::Failed(previous, _) => previous == operation,
            _ => false,
        };
        if !allowed || (operation == Operation::Restart && self.git_busy.get_untracked()) {
            return;
        }
        let Some(prompt) = self.prompt.get() else {
            return;
        };
        self.transfer.set(Transfer::default());
        self.phase.set(Phase::Working(operation));
        ui::spawn_for(self.owner, async move {
            let result = match operation {
                Operation::Download => prompt
                    .download(move |received, total| {
                        self.transfer.set(Transfer { received, total })
                    })
                    .await
                    .map(|()| Phase::Ready),
                Operation::Stage => prompt.install_on_quit().await.map(|()| Phase::Staged),
                // A successful restart exits this process. Only failures
                // come back from the SDK.
                Operation::Restart => prompt.install_and_restart().await.map(|()| Phase::Idle),
                Operation::OpenLink => prompt
                    .open_url()
                    .await
                    .then_some(Phase::Idle)
                    .ok_or_else(|| t!("updater.progress.openFailed")),
            };
            match result {
                Ok(Phase::Idle) => self.clear(),
                Ok(phase) => self.phase.set(phase),
                Err(error) => self.phase.set(Phase::Failed(operation, error)),
            }
        });
    }

    fn progress_label(self) -> String {
        match self.phase.get() {
            Phase::Checking { .. } => t!("updater.progress.checking"),
            Phase::Working(Operation::Download) if self.transfer.get().received_all() => {
                t!("updater.progress.verifying")
            }
            Phase::Working(Operation::Download) => t!("updater.downloadingAria"),
            Phase::Working(Operation::Restart) => t!("updater.progress.installing"),
            Phase::Working(Operation::Stage) => t!("updater.progress.preparing"),
            Phase::Working(Operation::OpenLink) => t!("updater.progress.opening"),
            Phase::Ready => t!("updater.progress.ready"),
            Phase::Failed(..) => t!("updater.progress.failed"),
            _ => String::new(),
        }
    }

    fn progress_bar(self) -> nsh_base::ProgressElement {
        let value = move || {
            (self.phase.get() == Phase::Working(Operation::Download))
                .then(|| self.transfer.get().percent())
                .flatten()
        };
        progress()
            .value(move || value().unwrap_or(0.0))
            .indeterminate(move || value().is_none())
            .accessibility_label(move || Some(self.progress_label().into()))
            .track_class("h-1 overflow-hidden rounded-full bg-muted")
            .indicator_class(move || {
                Some(
                    if value().is_some() {
                        "h-1 rounded-full bg-primary"
                    } else {
                        "h-1 w-1/2 animate-pulse rounded-full bg-primary"
                    }
                    .into(),
                )
            })
    }

    pub(crate) fn feedback(self, show_background_check: bool) -> impl IntoElement {
        let showing = computed(move || match self.phase.get() {
            Phase::Checking { quiet } => show_background_check || !quiet,
            Phase::Working(_) | Phase::Ready | Phase::Failed(..) => true,
            _ => false,
        });
        let doing_work = computed(move || {
            matches!(self.phase.get(), Phase::Checking { .. } | Phase::Working(_))
        });
        dynamic(move || {
            showing.get().then(|| {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text(move || self.progress_label()).app_class(
                        if show_background_check {
                            "text-xs text-muted-foreground"
                        } else {
                            "text-xs text-workbench-muted"
                        },
                    ))
                    .child(dynamic(move || {
                        doing_work.get().then(|| self.progress_bar().w(px(40.0)))
                    }))
                    .child(dynamic(move || {
                        (self.phase.get() != Phase::Idle
                            && !matches!(self.phase.get(), Phase::Checking { .. })
                            && !self.visible.get())
                        .then(|| {
                            (if show_background_check {
                                crate::chrome::title_action()
                            } else {
                                crate::chrome::workbench_title_action()
                            })
                            .child(text(|| t!("updater.actions.details")))
                            .on_press(move || self.visible.set(true))
                        })
                    }))
            })
        })
    }

    pub(crate) fn dialog(self) -> impl IntoElement {
        dynamic(move || {
            if !self.visible.get() {
                return None;
            }
            self.prompt.get().map(|prompt| self.offer(prompt))
        })
    }

    fn offer(self, prompt: UpdatePrompt) -> impl IntoElement {
        let automatic = signal(prompt.automatic);
        let current_version = prompt.current_version.trim_start_matches('v').to_owned();
        let version = format!("v{}", prompt.version.trim_start_matches('v'));
        let release_url =
            format!("https://github.com/Yangshifu1024/GitWave/releases/tag/{version}");
        let opening_notes = signal(false);
        let notes_error = signal(false);
        let dialog_owner = Owner::current();
        let show_notes = move || {
            if opening_notes.get_untracked() {
                return;
            }
            opening_notes.set(true);
            notes_error.set(false);
            let opened = open_url(release_url.clone());
            ui::spawn_for(dialog_owner, async move {
                notes_error.set(!opened.await);
                opening_notes.set(false);
            });
        };
        let notes = prompt
            .notes
            .clone()
            .filter(|notes| !notes.trim().is_empty());
        let can_install = prompt.can_install;
        let close = move || self.dismiss();
        let blocks_close = move || {
            self.phase.with(|phase| {
                matches!(phase, Phase::Working(operation) if *operation != Operation::Download)
            })
        };
        let focus_container = self.phase.get_untracked() != Phase::Available;
        let set_automatic = {
            let prompt = prompt.clone();
            move |enabled| {
                automatic.set(enabled);
                prompt.set_automatic(enabled);
            }
        };
        ui::dialog()
            .label(|| t!("updater.title.available"))
            .on_cancel(close)
            .child(ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(ui::dialog_heading_with_close(
                        || t!("updater.title.available"),
                        close,
                        blocks_close,
                    ))
                    .child(text(move || {
                        t!("updater.availableVersion", version = version)
                    }))
                    .child((!current_version.is_empty()).then(|| {
                        ui::dialog_label(move || {
                            t!("updater.runningVersion", version = current_version)
                        })
                    }))
                    .child(
                        ui::dialog_secondary()
                            .self_start()
                            .child(text(|| t!("updater.viewReleaseNotes")))
                            .disabled(move || opening_notes.get() || blocks_close())
                            .on_press(show_notes),
                    )
                    .child(notes.map(|notes| {
                        view()
                            .gap_1()
                            .child(ui::dialog_label(|| t!("updater.notesTitle")))
                            .child(
                                scroll()
                                    .max_h(px(160.0))
                                    .app_class("rounded-md bg-muted")
                                    .child(
                                        text_view()
                                            .markdown(move || Some(notes.clone().into()))
                                            .selectable(true)
                                            .text_xs()
                                            .px_2()
                                            .py_1(),
                                    ),
                            )
                    }))
                    .child(dynamic(move || {
                        notes_error
                            .get()
                            .then(|| ui::dialog_error(t!("updater.notesLinkFailed")))
                    }))
                    .child(dynamic(move || {
                        let active = self.phase.get() == Phase::Available;
                        (active && can_install).then(|| {
                            ui::checkbox(
                                || t!("updater.automatic"),
                                move || automatic.get(),
                                set_automatic.clone(),
                            )
                        })
                    }))
                    .child(dynamic(move || self.phase_content(prompt.clone()))),
                480.0,
                focus_container,
                close,
            ))
    }

    fn phase_content(self, prompt: UpdatePrompt) -> impl IntoElement {
        let close = || ui::dialog_close().on_press(move || self.dismiss());
        match self.phase.get() {
            Phase::Available => {
                let action = if prompt.can_install {
                    Operation::Download
                } else {
                    Operation::OpenLink
                };
                view()
                    .gap_2()
                    .child(
                        (!prompt.can_install)
                            .then(|| ui::dialog_description(|| t!("updater.manualInstall"))),
                    )
                    .child(
                        ui::dialog_actions()
                            .child(
                                ui::dialog_secondary()
                                    .child(text(|| t!("updater.actions.skip")))
                                    .on_press(move || {
                                        prompt.skip();
                                        self.clear();
                                    }),
                            )
                            .child(view().flex_1())
                            .child(ui::focus_dialog_button(
                                ui::dialog_secondary()
                                    .child(text(|| t!("updater.actions.later")))
                                    .on_press(move || self.dismiss()),
                            ))
                            .child(self.action(action)),
                    )
                    .into_element()
            }
            Phase::Working(operation) => view()
                .gap_2()
                .child(text(move || self.progress_label()))
                .child(self.progress_bar())
                .child((operation == Operation::Download).then(|| {
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(move || self.transfer.get().label())
                                .flex_1()
                                .app_class("text-xs text-muted-foreground"),
                        )
                        .child(
                            ui::dialog_secondary()
                                .child(text(|| t!("updater.actions.hide")))
                                .on_press(move || self.dismiss()),
                        )
                }))
                .into_element(),
            Phase::Ready => view()
                .gap_2()
                .child(text(|| t!("updater.progress.ready")))
                .child(dynamic(move || {
                    self.git_busy
                        .get()
                        .then(|| ui::dialog_description(|| t!("updater.progress.gitBusy")))
                }))
                .child(
                    ui::dialog_actions()
                        .child(close())
                        .child(self.action(Operation::Stage))
                        .child(self.action(Operation::Restart)),
                )
                .into_element(),
            Phase::Staged => view()
                .gap_2()
                .child(text(|| t!("updater.progress.staged")))
                .child(ui::dialog_actions().child(close()))
                .into_element(),
            Phase::Failed(operation, error) => view()
                .gap_2()
                .child(text(|| t!("updater.progress.failed")))
                .child(ui::dialog_error(error))
                .child(
                    ui::dialog_actions().child(close()).child(
                        ui::dialog_primary()
                            .child(text(|| t!("updater.actions.tryAgain")))
                            .disabled(move || {
                                operation == Operation::Restart && self.git_busy.get()
                            })
                            .on_press(move || self.perform(operation)),
                    ),
                )
                .into_element(),
            Phase::Idle | Phase::Checking { .. } => view().into_element(),
        }
    }

    fn action(self, operation: Operation) -> ButtonElement {
        let button = if operation == Operation::Stage {
            ui::dialog_secondary()
        } else {
            ui::dialog_primary()
        };
        button
            .child(text(move || match operation {
                Operation::Download => t!("updater.actions.download"),
                Operation::Stage => t!("updater.actions.installOnQuit"),
                Operation::Restart => t!("updater.actions.installAndRestart"),
                Operation::OpenLink => t!("updater.actions.openReleases"),
            }))
            .disabled(move || operation == Operation::Restart && self.git_busy.get())
            .on_press(move || self.perform(operation))
    }
}

#[cfg(test)]
mod tests {
    use super::Transfer;

    #[test]
    fn download_percent_is_available_only_with_an_incomplete_known_total() {
        assert_eq!(
            Transfer {
                received: 4,
                total: Some(10)
            }
            .percent(),
            Some(40.0)
        );
        for total in [None, Some(0), Some(4)] {
            assert_eq!(Transfer { received: 4, total }.percent(), None);
        }
        assert!(
            Transfer {
                received: 4,
                total: Some(4)
            }
            .received_all()
        );
        assert!(
            !Transfer {
                received: 4,
                total: None
            }
            .received_all()
        );
    }
}
