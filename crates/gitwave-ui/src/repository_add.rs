use std::path::{Path, PathBuf};

use gitwave_core::{application::AppContext, domain::workspace::Workspace};
use nsh_core::{file_dialog::OpenDialog, prelude::*};

use crate::{catalog, chrome, ui};

#[derive(Clone, Copy)]
pub(crate) struct AddRepositories {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    workspace: Signal<Option<SharedString>>,
    selection_request: Signal<u64>,
    adding: Signal<bool>,
    notice: Signal<SharedString>,
    open: Signal<bool>,
    target: Signal<Option<SharedString>>,
    browsing: Signal<bool>,
    path: Signal<String>,
    paths: Signal<Vec<PathBuf>>,
    error: Signal<Option<SharedString>>,
}

impl AddRepositories {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        workspace: Signal<Option<SharedString>>,
        selection_request: Signal<u64>,
        adding: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        Self {
            owner: Owner::current(),
            context,
            workspace,
            selection_request,
            adding,
            notice,
            open: signal(false),
            target: signal(None),
            browsing: signal(false),
            path: signal(String::new()),
            paths: signal(Vec::new()),
            error: signal(None),
        }
    }

    pub(crate) fn dialog(
        self,
        completed: impl Fn(Workspace, String, bool) + Copy + 'static,
    ) -> impl IntoElement {
        dynamic(move || self.open.get().then(|| self.editor(completed)))
    }

    pub(crate) fn open(self) {
        if self.adding.get_untracked() || self.open.get_untracked() {
            return;
        }
        self.target.set(self.workspace.get_untracked());
        self.path.set(String::new());
        self.paths.set(Vec::new());
        self.error.set(None);
        self.open.set(true);
    }

    fn editor(
        self,
        completed: impl Fn(Workspace, String, bool) + Copy + 'static,
    ) -> impl IntoElement {
        let locked = move || self.adding.get() || self.browsing.get();
        let close = move || self.close();
        let title = || nsh_core::t!("commits.repo.addLocalTitle");
        ui::dialog()
            .label(title)
            .on_cancel(close)
            .child(ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(ui::dialog_heading_with_close(title, close, locked))
                    .child(ui::dialog_description(|| {
                        nsh_core::t!("commits.repo.addLocalDescription")
                    }))
                    .child(
                        view()
                            .gap_2()
                            .child(ui::dialog_label(|| nsh_core::t!("commits.repo.location")))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        ui::focused_dialog_input(close)
                                            .label(|| nsh_core::t!("commits.repo.location"))
                                            .placeholder(|| nsh_core::t!("repo.setup.directory"))
                                            .value(self.path)
                                            .readonly(locked)
                                            .min_w(px(0.0))
                                            .flex_1()
                                            .on_change(move |value: &str| {
                                                self.path.set(value.to_owned());
                                                self.error.set(None);
                                            })
                                            .on_submit(move |_: &str| self.queue_typed_path()),
                                    )
                                    .child(
                                        ui::dialog_secondary()
                                            .size(px(30.0))
                                            .px_0()
                                            .accessibility_label(|| {
                                                Some(nsh_core::t!("common.browse").into())
                                            })
                                            .child(chrome::icon(chrome::glyph::OPEN_FOLDER, 14.0))
                                            .disabled(locked)
                                            .on_press(move || self.browse()),
                                    ),
                            )
                            .child(dynamic(move || {
                                self.paths.with(Vec::is_empty).then(|| {
                                    ui::dialog_description(|| {
                                        nsh_core::t!("commits.repo.addLocalEmptyHint")
                                    })
                                })
                            }))
                            .child(dynamic(move || {
                                (!self.paths.with(Vec::is_empty)).then(|| {
                                    ui::dialog_label(move || {
                                        nsh_core::t!(
                                            "commits.repo.addLocalSelected",
                                            count = self.paths.with(Vec::len)
                                        )
                                    })
                                })
                            }))
                            .child(
                                virtual_list(
                                    move || self.paths.with(Vec::len),
                                    move |row| {
                                        view()
                                            .w_full()
                                            .h(px(32.0))
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .px_2()
                                            .app_class("rounded-md bg-muted")
                                            .child(
                                                text(move || {
                                                    self.paths.with(|paths| {
                                                        paths
                                                            .get(row.index())
                                                            .map(|path| path.display().to_string())
                                                            .unwrap_or_default()
                                                    })
                                                })
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate(),
                                            )
                                            .child(
                                                ui::dialog_secondary()
                                                    .size(px(22.0))
                                                    .px_0()
                                                    .accessibility_label(|| {
                                                        Some(nsh_core::t!("common.remove").into())
                                                    })
                                                    .child(chrome::icon(chrome::glyph::CLOSE, 12.0))
                                                    .disabled(locked)
                                                    .on_press(move || {
                                                        self.paths.update(|paths| {
                                                            if row.index() < paths.len() {
                                                                paths.remove(row.index());
                                                            }
                                                        });
                                                        self.error.set(None);
                                                    }),
                                            )
                                    },
                                )
                                .estimated_item_size(px(32.0))
                                .h(move || px(self.paths.with(Vec::len).min(5) as f32 * 32.0)),
                            ),
                    )
                    .child(dynamic(move || self.error.get().map(ui::dialog_error)))
                    .child(ui::dialog_form_actions(
                        ui::dialog_cancel()
                            .w(px(110.0))
                            .disabled(locked)
                            .on_press(close),
                        ui::dialog_primary()
                            .child(text(move || {
                                let count = self.paths.with(|paths| {
                                    let typed = self.path.with(|path| {
                                        let path = path.trim();
                                        (!path.is_empty())
                                            .then(|| std::path::absolute(path).ok())
                                            .flatten()
                                    });
                                    paths.len()
                                        + usize::from(
                                            typed.is_some_and(|path| !paths.contains(&path)),
                                        )
                                });
                                nsh_core::t!("commits.action.addRepositories", count = count)
                            }))
                            .disabled(move || {
                                locked()
                                    || (self.paths.with(Vec::is_empty)
                                        && self.path.with(|path| path.trim().is_empty()))
                            })
                            .on_press(move || self.submit(completed)),
                    )),
                480.0,
                false,
                close,
            ))
    }

    fn queue_typed_path(self) {
        if self.adding.get_untracked() || self.browsing.get_untracked() {
            return;
        }
        let path = self.path.get_untracked();
        if path.trim().is_empty() {
            return;
        }
        match std::path::absolute(Path::new(path.trim())) {
            Ok(path) => {
                self.append([path]);
                self.path.set(String::new());
            }
            Err(error) => self.error.set(Some(error.to_string().into())),
        }
    }

    fn append(self, added: impl IntoIterator<Item = PathBuf>) {
        self.paths.update(|paths| {
            for path in added {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        });
        self.error.set(None);
    }

    fn browse(self) {
        if self.browsing.get_untracked() || self.adding.get_untracked() {
            return;
        }
        self.browsing.set(true);
        ui::spawn_for(self.owner, async move {
            let result = pick_paths(OpenDialog::folders().multiple(true)).await;
            self.browsing.set(false);
            match result {
                Ok(Some(paths)) => self.append(paths),
                Ok(None) => {}
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn submit(self, completed: impl Fn(Workspace, String, bool) + Copy + 'static) {
        if self.adding.get_untracked() || self.browsing.get_untracked() {
            return;
        }
        self.queue_typed_path();
        if self.path.with_untracked(|path| !path.trim().is_empty()) {
            return;
        }
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        let paths = self.paths.get_untracked();
        if paths.is_empty() {
            return;
        }
        let target = self.target.get_untracked();
        let workspace = target.as_ref().map(ToString::to_string);
        let request = self.selection_request.get_untracked();
        self.adding.set(true);
        self.error.set(None);
        ui::spawn_for(self.owner, async move {
            let result =
                blocking(move || catalog::add_repositories(&context, workspace, paths)).await;
            self.adding.set(false);
            match result {
                Ok(Ok((workspace, summary))) => {
                    let message = format!(
                        "Added {} · Skipped {} · Failed {}",
                        summary.added.len(),
                        summary.skipped.len(),
                        summary.failed.len()
                    );
                    if let (Some(workspace), Some(last)) = (workspace, summary.added.last()) {
                        let current = request == self.selection_request.get_untracked()
                            && self.workspace.get_untracked() == target;
                        self.close();
                        completed(workspace, last.id.clone(), current);
                        if current {
                            self.notice.set(message.into());
                        }
                    } else {
                        let detail = summary.failed.first().map_or_else(
                            || message.clone(),
                            |failure| format!("{message}\n{}: {}", failure.path, failure.error),
                        );
                        self.error.set(Some(detail.into()));
                    }
                }
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn close(self) {
        if !self.adding.get_untracked() && !self.browsing.get_untracked() {
            self.open.set(false);
        }
    }
}
