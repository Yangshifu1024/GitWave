use gitwave_core::{
    application::{AppContext, use_cases::get_path_history_page},
    domain::workspace::RepoRef,
};
use nsh_base::{button, dialog};
use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub(crate) struct PathHistory {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    commit: Signal<Option<String>>,
    file: Signal<Option<SharedString>>,
    request: Signal<u64>,
    path: Signal<Option<SharedString>>,
    rows: Signal<Vec<(String, String)>>,
    next: Signal<Option<String>>,
    busy: Signal<bool>,
    error: Signal<Option<SharedString>>,
}

impl PathHistory {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        commit: Signal<Option<String>>,
        file: Signal<Option<SharedString>>,
    ) -> Self {
        let history = Self {
            owner: Owner::current(),
            context,
            repository,
            commit,
            file,
            request: signal(0),
            path: signal(None),
            rows: signal(Vec::new()),
            next: signal(None),
            busy: signal(false),
            error: signal(None),
        };
        effect(move || {
            let _ = repository.get();
            history.close();
        });
        history
    }

    pub(crate) fn controls(
        self,
        locate: impl Fn(String, SharedString) + Copy + 'static,
    ) -> impl IntoElement {
        view()
            .child(
                crate::chrome::panel_action()
                    .child(text(|| nsh_core::t!("app.revisions.path")))
                    .disabled(move || self.file.with(Option::is_none))
                    .on_press(move || self.open()),
            )
            .child(dynamic(move || {
                self.path.get().map(|path| self.editor(path, locate))
            }))
    }

    fn open(self) {
        let Some((file, commit)) = self.file.get_untracked().zip(self.commit.get_untracked())
        else {
            return;
        };
        self.close();
        self.path.set(Some(file));
        self.next.set(Some(commit));
        self.load_page();
    }

    fn load_page(self) {
        let Some((((context, repo), path), start)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
            .zip(self.path.get_untracked())
            .zip(self.next.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let request = self.request.get_untracked();
        crate::ui::spawn_for(self.owner, async move {
            let path = path.to_string();
            let result = blocking(move || {
                get_path_history_page(&context, &repo.workspace_id, &repo.id, &start, &path)
            })
            .await;
            if self.request.get_untracked() != request {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(page)) => {
                    self.rows.update(|rows| rows.extend(page.entries));
                    self.next.set(page.next);
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn editor(
        self,
        path: SharedString,
        locate: impl Fn(String, SharedString) + Copy + 'static,
    ) -> impl IntoElement {
        let file = path.clone();
        dialog()
            .label(|| nsh_core::t!("app.revisions.path"))
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(text(|| nsh_core::t!("app.revisions.path")))
                    .child(text(path).select_text())
                    .child(text(|| nsh_core::t!("app.revisions.pathHint")))
                    .child(dynamic(move || self.error.get().map(text)))
                    .child(dynamic(move || {
                        if self.busy.get() {
                            Some(text("Searching older commits…"))
                        } else if self.rows.with(Vec::is_empty) && self.error.with(Option::is_none)
                        {
                            Some(text(|| nsh_core::t!("app.revisions.noEntries")))
                        } else {
                            None
                        }
                    }))
                    .child(
                        virtual_list(
                            move || self.rows.with(Vec::len),
                            move |row| {
                                let file = file.clone();
                                button()
                                    .w_full()
                                    .h(px(30.0))
                                    .flex_row()
                                    .items_center()
                                    .child(text(move || {
                                        self.rows.with(|rows| {
                                            rows.get(row.index())
                                                .map(|(sha, subject)| {
                                                    format!(
                                                        "{}   {subject}",
                                                        sha.get(..7).unwrap_or(sha)
                                                    )
                                                })
                                                .unwrap_or_default()
                                        })
                                    }))
                                    .on_press(move || {
                                        let commit = self.rows.with_untracked(|rows| {
                                            rows.get(row.index()).map(|(sha, _)| sha.clone())
                                        });
                                        if let Some(commit) = commit {
                                            self.close();
                                            locate(commit, file.clone());
                                        }
                                    })
                            },
                        )
                        .estimated_item_size(px(30.0))
                        .h(px(260.0)),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(dynamic(move || {
                                let retry = self.error.with(Option::is_some);
                                self.next.with(Option::is_some).then(|| {
                                    button()
                                        .child(text(if retry {
                                            "Retry"
                                        } else {
                                            "Continue Searching Older Commits"
                                        }))
                                        .disabled(self.busy)
                                        .on_press(move || self.load_page())
                                })
                            }))
                            .child(
                                button()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .on_press(move || self.close()),
                            ),
                    ),
                660.0,
            ))
    }

    fn close(self) {
        self.request
            .update(|request| *request = request.wrapping_add(1));
        self.path.set(None);
        self.rows.set(Vec::new());
        self.next.set(None);
        self.busy.set(false);
        self.error.set(None);
    }
}
