use std::path::{Path, PathBuf};

use gitwave_core::{application::AppContext, domain::workspace::Workspace};
use nsh_base::{button, dialog};
use nsh_core::{element::input, file_dialog::OpenDialog, prelude::*};

use crate::{catalog, ui};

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

    pub(crate) fn controls(
        self,
        completed: impl Fn(Workspace, String, bool) + Copy + 'static,
    ) -> impl IntoElement {
        view()
            .child(
                button()
                    .child(text(|| nsh_core::t!("menu.repository.add.text")))
                    .disabled(move || self.context.with(Option::is_none) || self.adding.get())
                    .on_press(move || self.open()),
            )
            .child(dynamic(move || {
                self.open.get().then(|| self.editor(completed))
            }))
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
        dialog()
            .label("Add Local Repositories")
            .on_cancel(move || self.close())
            .child(ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(text("Add Local Repositories"))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(
                                input()
                                    .label("Repository directory")
                                    .placeholder("Repository directory")
                                    .value(self.path)
                                    .readonly(locked)
                                    .flex_1()
                                    .on_change(move |value: &str| self.path.set(value.to_owned()))
                                    .on_submit(move |_: &str| self.queue_typed_path()),
                            )
                            .child(
                                button()
                                    .child(text("Add to List"))
                                    .disabled(move || {
                                        locked() || self.path.with(|path| path.trim().is_empty())
                                    })
                                    .on_press(move || self.queue_typed_path()),
                            )
                            .child(
                                button()
                                    .child(text("Browse…"))
                                    .disabled(locked)
                                    .on_press(move || self.browse()),
                            ),
                    )
                    .child(
                        virtual_list(
                            move || self.paths.with(Vec::len),
                            move |row| {
                                view()
                                    .w_full()
                                    .h(px(32.0))
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        text(move || {
                                            self.paths.with(|paths| {
                                                paths
                                                    .get(row.index())
                                                    .map(|path| path.display().to_string())
                                                    .unwrap_or_default()
                                            })
                                        })
                                        .truncate(),
                                    )
                                    .child(
                                        button()
                                            .child(text(|| nsh_core::t!("common.remove")))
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
                        .h(px(160.0)),
                    )
                    .child(dynamic(move || self.error.get().map(text)))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(
                                button()
                                    .child(text(move || {
                                        if self.adding.get() {
                                            "Adding…"
                                        } else {
                                            "Add Repositories"
                                        }
                                    }))
                                    .disabled(move || {
                                        locked()
                                            || (self.paths.with(Vec::is_empty)
                                                && self.path.with(|path| path.trim().is_empty()))
                                    })
                                    .on_press(move || self.submit(completed)),
                            )
                            .child(
                                button()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(locked)
                                    .on_press(move || self.close()),
                            ),
                    ),
                690.0,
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
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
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
