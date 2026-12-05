use std::{path::Path, time::Duration};

use gitwave_core::{
    domain::{
        error_codes::git::HISTORY_CURSOR_EXPIRED,
        history::CommitSummary,
        workspace::{RepoRef, RepoStatus},
    },
    infrastructure::git::{git2_adapter, history},
};
use nsh_core::{element::input, prelude::*};

#[derive(Clone, Copy)]
pub(crate) struct HistorySearch {
    owner: Owner,
    repository: Signal<Option<RepoRef>>,
    open: Signal<bool>,
    query: Signal<String>,
    matches: Signal<Vec<CommitSummary>>,
    cursor: Signal<Option<String>>,
    progress: Signal<Option<SharedString>>,
    busy: Signal<bool>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
}

impl HistorySearch {
    pub(crate) fn new(repository: Signal<Option<RepoRef>>) -> Self {
        let search = Self {
            owner: Owner::current(),
            repository,
            open: signal(false),
            query: signal(String::new()),
            matches: signal(Vec::new()),
            cursor: signal(None),
            progress: signal(None),
            busy: signal(false),
            error: signal(None),
            request: signal(0),
        };
        effect(move || {
            let _ = repository.get();
            search.close();
        });
        search
    }

    pub(crate) fn controls(self, locate: impl Fn(String) + Copy + 'static) -> impl IntoElement {
        view()
            .child(
                crate::chrome::title_action()
                    .child(crate::chrome::icon(crate::chrome::glyph::SEARCH, 13.0))
                    .child(text(|| nsh_core::t!("app.workbench.search")))
                    .disabled(move || {
                        self.repository.with(|repo| {
                            repo.as_ref()
                                .is_none_or(|repo| repo.status == RepoStatus::Missing)
                        })
                    })
                    .on_press(move || self.open()),
            )
            .child(dynamic(move || {
                self.open.get().then(|| self.editor(locate))
            }))
    }

    fn editor(self, locate: impl Fn(String) + Copy + 'static) -> impl IntoElement {
        let field = element_ref();
        let composing = signal(false);
        let close = move || self.close();
        crate::ui::dialog()
            .label(|| nsh_core::t!("app.workbench.search"))
            .on_cancel(close)
            .child(crate::ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("app.workbench.search"),
                        close,
                    ))
                    .child(
                        view()
                            .h(px(32.0))
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .app_class("rounded-[6px] border border-input bg-background focus-within:outline-2 focus-within:outline-ring focus-within:outline-offset-[-1px]")
                            .child(crate::chrome::icon(crate::chrome::glyph::SEARCH, 16.0))
                            .child(
                                input()
                                    .app_class("text-sm")
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .auto_focus(true)
                                    .element_ref(&field)
                                    .label(|| nsh_core::t!("app.workbench.search"))
                                    .placeholder(|| nsh_core::t!("app.workbench.searchHint"))
                                    .value(self.query)
                                    .on_change(move |query: &str| self.change(query))
                                    .on_composition_change(move |event: &nsh_core::element::Composition| {
                                        composing.set(event.composing);
                                    })
                                    .on_key_press(move |key: &str| {
                                        if key == "Escape" && !composing.get_untracked() {
                                            close();
                                        }
                                    }),
                            )
                            .child(dynamic(move || {
                                self.query.with(|query| !query.is_empty()).then(|| {
                                    nsh_base::button()
                                        .app_class("size-6 shrink-0 flex-row items-center justify-center rounded-sm text-muted-foreground hover:bg-accent focus-visible:border-ring")
                                        // Tab moves from the query to the first available result.
                                        .focusable(move || self.matches.with(Vec::is_empty))
                                        .accessibility_label(|| Some(nsh_core::t!("app.workbench.clearSearch").into()))
                                        .child(crate::chrome::icon(crate::chrome::glyph::CLOSE, 14.0))
                                        .on_press(move || {
                                            self.change("");
                                            field.focus();
                                        })
                                })
                            })),
                    )
                    .child(virtual_list(
                        move || self.matches.with(Vec::len),
                        move |row| self.result_row(row.index(), locate),
                    )
                    .estimated_item_size(px(28.0))
                    .h(move || {
                        let height = nsh_core::element::window().height.0 * 0.45;
                        px((self.matches.with(Vec::len) as f32 * 28.0).min(height))
                    }))
                    .child(dynamic(move || {
                        self.busy.get().then(|| {
                            crate::ui::dialog_label(|| nsh_core::t!("palette.searchingCommits"))
                        })
                    }))
                    .child(dynamic(move || self.error.get().map(crate::ui::dialog_error)))
                    .child(dynamic(move || {
                        (!self.busy.get()
                            && self.error.with(Option::is_none)
                            && self.progress.with(Option::is_some)
                            && self.matches.with(Vec::is_empty))
                            .then(|| crate::ui::dialog_label(|| nsh_core::t!("app.workbench.noSearchResults")))
                    }))
                    .child(dynamic(move || self.progress.get().map(crate::ui::dialog_label)))
                    .child(dynamic(move || {
                        let retry = self.error.with(Option::is_some);
                        (retry || self.cursor.with(Option::is_some)).then(|| {
                            crate::ui::dialog_secondary()
                                .child(text(move || {
                                    if retry {
                                        nsh_core::t!("common.retry")
                                    } else {
                                        nsh_core::t!("palette.continueSearch")
                                    }
                                }))
                                .disabled(self.busy)
                                .on_press(move || self.search(false))
                        })
                    })),
                640.0,
                false,
                close,
            ))
    }

    fn result_row(
        self,
        index: usize,
        locate: impl Fn(String) + Copy + 'static,
    ) -> impl IntoElement {
        let commit = computed(move || {
            self.matches.with(|matches| {
                matches.get(index).map(|commit| {
                    let sha = commit.sha.get(..7).unwrap_or(&commit.sha).to_owned();
                    (sha, commit.message_summary.clone(), commit.author.clone())
                })
            })
        });
        nsh_base::button()
            .app_class("h-7 w-full flex-row items-center gap-2 border-l-[3px] border-transparent px-2 text-xs hover:bg-accent focus-visible:border-ring")
            .accessibility_label(move || commit.with(|row| row.as_ref().map(|(sha, summary, author)| {
                format!("{sha} {summary} {author}").into()
            })))
            .child(text(move || commit.with(|row| row.as_ref().map_or_else(String::new, |(sha, _, _)| sha.clone())))
                .app_class("shrink-0 font-mono text-muted-foreground"))
            .child(text(move || commit.with(|row| row.as_ref().map_or_else(String::new, |(_, summary, _)| summary.clone())))
                .app_class("min-w-0 flex-1 truncate"))
            .on_press(move || {
                let sha = self.matches.with_untracked(|matches| {
                    matches.get(index).map(|commit| commit.sha.clone())
                });
                if let Some(sha) = sha {
                    self.close();
                    locate(sha);
                }
            })
    }

    pub(crate) fn open(self) {
        self.query.set(String::new());
        self.open.set(true);
    }

    pub(crate) fn is_open(self) -> bool {
        self.open.get()
    }

    pub(crate) fn query(self) -> String {
        self.query.get()
    }

    pub(crate) fn results(self) -> Vec<CommitSummary> {
        self.matches.get()
    }

    pub(crate) fn busy(self) -> bool {
        self.busy.get()
    }

    pub(crate) fn can_continue(self) -> bool {
        self.error.with(Option::is_some) || self.cursor.with(Option::is_some)
    }

    pub(crate) fn notice(self) -> Option<SharedString> {
        self.error.get().or_else(|| self.progress.get())
    }

    pub(crate) fn continue_search(self) {
        self.search(false);
    }

    pub(crate) fn change(self, query: &str) {
        if self
            .query
            .with_untracked(|previous| previous.trim() == query.trim())
        {
            self.query.set(query.to_owned());
            return;
        }
        self.query.set(query.to_owned());
        self.invalidate();
        self.search(true);
    }

    fn search(self, debounce: bool) {
        let query = self.query.get_untracked();
        let query = query.trim().to_owned();
        let Some(repo) = self.repository.get_untracked() else {
            return;
        };
        if query.is_empty() || self.busy.get_untracked() || !self.open.get_untracked() {
            return;
        }
        let request = self.request.get_untracked();
        let cursor = self.cursor.get_untracked();
        let append = cursor.is_some();
        self.busy.set(true);
        self.error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            if debounce {
                timer(Duration::from_millis(250)).await;
                if self.request.get_untracked() != request {
                    return;
                }
            }
            let result = blocking(move || {
                let repo = git2_adapter::open_local(Path::new(&repo.path))?;
                match history::commit_log_page(&repo, 30, Some(&query), cursor.as_deref()) {
                    Err(error) if append && error.code() == HISTORY_CURSOR_EXPIRED => {
                        history::commit_log_page(&repo, 30, Some(&query), None)
                            .map(|page| (page, false))
                    }
                    result => result.map(|page| (page, append)),
                }
            })
            .await;
            if self.request.get_untracked() != request {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok((page, append))) => {
                    self.matches.update(|matches| {
                        if !append {
                            matches.clear();
                        }
                        matches.extend(page.commits);
                    });
                    let mut progress = nsh_core::t!(
                        "palette.searchProgress",
                        scanned = page.scanned,
                        total = page.snapshot_size
                    );
                    if page.snapshot_truncated {
                        progress.push(' ');
                        progress.push_str(&nsh_core::t!(
                            "app.workbench.searchLimit",
                            count = page.snapshot_size
                        ));
                    }
                    self.progress.set(Some(progress.into()));
                    self.cursor.set(page.next_cursor);
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    pub(crate) fn close(self) {
        self.open.set(false);
        self.query.set(String::new());
        self.invalidate();
    }

    fn invalidate(self) {
        self.request
            .update(|request| *request = request.wrapping_add(1));
        self.matches.set(Vec::new());
        self.cursor.set(None);
        self.progress.set(None);
        self.error.set(None);
        self.busy.set(false);
    }
}
