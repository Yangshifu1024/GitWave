use gitwave_core::{
    application::{
        AppContext,
        use_cases::{DiffPreviewRequest, get_diff_preview},
    },
    domain::workspace::RepoRef,
    infrastructure::git::diff_preview::DiffPreview,
};
use nsh_base::{SelectItem, SelectValue, button, dialog};
use nsh_core::prelude::*;

use crate::{history_view, ui};

#[derive(Clone, Copy)]
pub(crate) struct Compare {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    commit: Signal<Option<String>>,
    base: Signal<Option<String>>,
    pair: Signal<Option<[String; 2]>>,
    files: Signal<Vec<SharedString>>,
    file: Signal<Option<SharedString>>,
    preview: Signal<Option<DiffPreview>>,
    split: Signal<bool>,
    expanded: Signal<bool>,
    loading: Signal<bool>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
}

impl Compare {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        commit: Signal<Option<String>>,
    ) -> Self {
        let compare = Self {
            owner: Owner::current(),
            context,
            repository,
            commit,
            base: signal(None),
            pair: signal(None),
            files: signal(Vec::new()),
            file: signal(None),
            preview: signal_with(None, SignalEquals::Never),
            split: signal(false),
            expanded: signal(false),
            loading: signal(false),
            error: signal(None),
            request: signal(0),
        };
        effect(move || {
            let _ = repository.get();
            compare.base.set(None);
            compare.close();
        });
        compare
    }

    pub(crate) fn controls(self) -> impl IntoElement {
        view()
            .flex_row()
            .gap_2()
            .child(
                button()
                    .child(text(|| nsh_core::t!("app.revisions.setBase")))
                    .disabled(move || self.commit.with(Option::is_none))
                    .on_press(move || self.base.set(self.commit.get_untracked())),
            )
            .child(
                button()
                    .child(text(move || {
                        self.base.with(|base| match base {
                            Some(base) => format!("Compare to {}…", short(base)),
                            None => "Compare Commits…".to_owned(),
                        })
                    }))
                    .disabled(move || {
                        self.base.with(|base| {
                            self.commit
                                .with(|tip| base.is_none() || tip.is_none() || base == tip)
                        })
                    })
                    .on_press(move || self.open()),
            )
            .child(dynamic(move || {
                self.pair.get().map(|pair| self.editor(pair))
            }))
    }

    fn open(self) {
        let Some((base, tip)) = self.base.get_untracked().zip(self.commit.get_untracked()) else {
            return;
        };
        if base == tip {
            return;
        }
        self.close();
        self.files.set(Vec::new());
        self.split.set(false);
        self.pair.set(Some([base, tip]));
        self.load(None, false);
    }

    fn load(self, selected: Option<SharedString>, expanded: bool) {
        let Some(((context, repo), pair)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
            .zip(self.pair.get_untracked())
        else {
            return;
        };
        let request = self.invalidate();
        self.loading.set(true);
        self.error.set(None);
        self.preview.set(None);
        self.file.set(selected.clone());
        self.expanded.set(expanded);
        ui::spawn_for(self.owner, async move {
            let path = selected.as_ref().map(ToString::to_string);
            let result = blocking(move || {
                get_diff_preview(
                    &context,
                    &repo.workspace_id,
                    &repo.id,
                    &DiffPreviewRequest {
                        compare: Some(pair),
                        path,
                        expanded,
                        staged: None,
                        commit_oid: None,
                        stash_oid: None,
                    },
                )
            })
            .await;
            if self.request.get_untracked() != request {
                return;
            }
            self.loading.set(false);
            match result {
                Ok(Ok(preview)) if selected.is_none() => {
                    let files: Vec<SharedString> = preview
                        .diff
                        .files
                        .into_iter()
                        .map(|file| file.path.into())
                        .collect();
                    let first = files.first().cloned();
                    self.files.set(files);
                    if let Some(first) = first {
                        self.load(Some(first), false);
                    }
                }
                Ok(Ok(preview)) => self.preview.set(Some(preview)),
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn editor(self, pair: [String; 2]) -> impl IntoElement {
        dialog()
            .label(|| nsh_core::t!("app.workbench.compareCommits"))
            .on_cancel(move || self.close())
            .child(ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(text(format!(
                        "Compare {} → {}",
                        short(&pair[0]),
                        short(&pair[1])
                    )))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                ui::select("Changed file", move || self.file.get())
                                    .items(move || {
                                        self.files.with(|files| {
                                            files
                                                .iter()
                                                .map(|file| {
                                                    SelectItem::new(file.clone(), file.clone())
                                                })
                                                .collect::<Vec<_>>()
                                        })
                                    })
                                    .value(move || SelectValue::from(self.file.get()))
                                    .disabled(move || self.files.with(Vec::is_empty))
                                    .on_change(move |file: &Option<SharedString>| {
                                        if file.is_some()
                                            && self.file.with_untracked(|current| current != file)
                                        {
                                            self.load(file.clone(), false);
                                        }
                                    })
                                    .flex_1(),
                            )
                            .child(
                                button()
                                    .child(text(move || {
                                        if self.split.get() {
                                            nsh_core::t!("app.workbench.unified")
                                        } else {
                                            nsh_core::t!("app.workbench.sideBySide")
                                        }
                                    }))
                                    .on_press(move || self.split.update(|split| *split = !*split)),
                            )
                            .child(
                                button()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .on_press(move || self.close()),
                            ),
                    )
                    .child(dynamic(move || {
                        self.error.get().map(|error| {
                            view().gap_2().child(text(error)).child(
                                button()
                                    .child(text(|| nsh_core::t!("common.retry")))
                                    .on_press(move || {
                                        self.load(
                                            self.file.get_untracked(),
                                            self.expanded.get_untracked(),
                                        );
                                    }),
                            )
                        })
                    }))
                    .child(dynamic(move || {
                        if self.loading.get() {
                            Some(text("Loading comparison…"))
                        } else if self.error.with(Option::is_none) && self.files.with(Vec::is_empty)
                        {
                            Some(text("No file changes between these commits."))
                        } else {
                            self.preview.with(|preview| {
                                let preview = preview.as_ref()?;
                                if preview.too_large {
                                    Some(text(|| nsh_core::t!("diff.preview.tooLarge")))
                                } else if preview.truncated {
                                    Some(text(|| nsh_core::t!("diff.preview.truncated")))
                                } else if preview
                                    .diff
                                    .files
                                    .iter()
                                    .all(|file| file.hunks.is_empty())
                                    && !crate::image_diff::has_images(preview)
                                {
                                    Some(text("No text changes to preview."))
                                } else {
                                    None
                                }
                            })
                        }
                    }))
                    .child(dynamic(move || {
                        (!self.expanded.get()
                            && self.preview.with(|preview| {
                                preview.as_ref().is_some_and(|preview| preview.truncated)
                            }))
                        .then(|| {
                            button()
                                .child(text(|| nsh_core::t!("diff.preview.loadMore")))
                                .on_press(move || {
                                    self.load(self.file.get_untracked(), true);
                                })
                        })
                    }))
                    .child(view().h(px(400.0)).child(crate::image_diff::with_preview(
                        self.context,
                        self.repository,
                        self.file,
                        self.preview,
                        move || history_view::diff_panel(self.file, self.preview, self.split),
                    ))),
                1000.0,
            ))
    }

    fn close(self) {
        self.invalidate();
        self.pair.set(None);
        self.loading.set(false);
    }

    fn invalidate(self) -> u64 {
        let generation = self.request.get_untracked().wrapping_add(1);
        self.request.set(generation);
        generation
    }
}

fn short(oid: &str) -> &str {
    oid.get(..12).unwrap_or(oid)
}
