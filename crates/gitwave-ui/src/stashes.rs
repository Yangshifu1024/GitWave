use std::collections::HashMap;

use gitwave_core::{
    application::{
        AppContext, list_stashes, save_stash,
        use_cases::{DiffPreviewRequest, get_diff_preview, update_stash},
    },
    domain::{
        error::Result,
        stash::{StashAction, StashEntry},
        workspace::RepoRef,
    },
    infrastructure::git::{conflict, diff_preview::DiffPreview, working_copy},
};
use nsh_base::{SelectItem, SelectValue, button};
use nsh_core::{prelude::*, t};

use crate::{
    chrome::{self, glyph},
    history_view, ui,
};

#[derive(Clone, Copy)]
pub(crate) struct Stashes {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    active: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    log: crate::operation_log::OperationLog,
    target: Signal<Option<RepoRef>>,
    expanded: Signal<bool>,
    creating: Signal<bool>,
    entries: Signal<Vec<StashEntry>>,
    selected: Signal<Option<SharedString>>,
    files: Signal<Option<Vec<(SharedString, bool)>>>,
    selected_file: Signal<Option<SharedString>>,
    preview: Signal<Option<DiffPreview>>,
    split: Signal<bool>,
    detail_error: Signal<Option<SharedString>>,
    detail_request: Signal<u64>,
    drafts: Signal<HashMap<String, Draft>>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
    confirming: Signal<bool>,
    confirmation: Signal<Option<(StashEntry, StashAction)>>,
}

#[derive(Clone, PartialEq, Eq)]
struct Draft {
    message: String,
    include_untracked: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            message: String::new(),
            include_untracked: true,
        }
    }
}

fn stash_id(entry: &StashEntry) -> String {
    format!("{}:{}:{}", entry.index, entry.oid, entry.message)
}

fn stash_title(entry: &StashEntry) -> String {
    let message = if entry.message.is_empty() {
        t!("changes.stash.noMessage")
    } else {
        entry.message.clone()
    };
    format!("stash@{{{}}} · {message}", entry.index)
}

enum Operation {
    Save {
        message: Option<String>,
        include_untracked: bool,
    },
    Update {
        entry: StashEntry,
        action: StashAction,
    },
}

impl Operation {
    fn label(&self) -> &'static str {
        match self {
            Self::Save { .. } => "changes.stash.saveButton",
            Self::Update {
                action: StashAction::Apply,
                ..
            } => "changes.stash.apply",
            Self::Update {
                action: StashAction::Pop,
                ..
            } => "changes.stash.pop",
            Self::Update {
                action: StashAction::Drop,
                ..
            } => "changes.stash.drop",
        }
    }

    fn run(self, context: &AppContext, repo: &RepoRef) -> Result<&'static str> {
        match self {
            Self::Save {
                message,
                include_untracked,
            } => {
                save_stash(
                    context,
                    &repo.workspace_id,
                    Some(&repo.id),
                    message,
                    include_untracked,
                )?;
                Ok("Saved stash")
            }
            Self::Update { entry, action } => {
                update_stash(context, &repo.workspace_id, &repo.id, &entry, action)?;
                Ok(match action {
                    StashAction::Apply => "Applied stash",
                    StashAction::Pop => "Popped stash",
                    StashAction::Drop => "Dropped stash",
                })
            }
        }
    }
}

impl Stashes {
    pub fn new(
        context: Signal<Option<AppContext>>,
        active: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
        log: crate::operation_log::OperationLog,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            context,
            active,
            busy,
            notice,
            log,
            target: signal(None),
            expanded: signal(true),
            creating: signal(false),
            entries: signal(Vec::new()),
            selected: signal(None),
            files: signal(None),
            selected_file: signal(None),
            preview: signal_with(None, SignalEquals::Never),
            split: signal(false),
            detail_error: signal(None),
            detail_request: signal(0),
            drafts: signal(HashMap::new()),
            error: signal(None),
            request: signal(0),
            confirming: signal(false),
            confirmation: signal_with(None, SignalEquals::Never),
        };
        effect(move || {
            let target = active.get();
            state.close();
            state.error.set(None);
            state.entries.set(Vec::new());
            state.expanded.set(true);
            state.target.set(target);
            state.refresh();
        });
        state
    }

    pub(crate) fn sidebar(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        view()
            .child(
                chrome::resource_disclosure(self.expanded, || t!("changes.stash.title"))
                    .disabled(move || {
                        self.busy.get()
                            || self.confirming.get()
                            || self.active.with(Option::is_none)
                    })
                    .on_press(move || {
                        self.expanded.update(|expanded| *expanded = !*expanded);
                        if self.expanded.get_untracked() {
                            self.refresh();
                        }
                    }),
            )
            .child(dynamic(move || {
                let target = self.target.get()?;
                self.expanded.get().then(|| {
                    let count = self.entries.with(Vec::len);
                    view()
                        .gap_1()
                        .child(
                            self.error
                                .get()
                                .filter(|_| !self.creating.get())
                                .map(ui::dialog_error),
                        )
                        .child((count > 0).then(|| {
                            let complete = on_change.clone();
                            virtual_list(
                                move || self.entries.with(Vec::len),
                                move |row| {
                                    let complete = complete.clone();
                                    let target = target.clone();
                                    dynamic(move || {
                                        self.entries
                                            .with(|entries| entries.get(row.index()).cloned())
                                            .map(|entry| {
                                                self.row(target.clone(), entry, complete.clone())
                                            })
                                    })
                                },
                            )
                            .estimated_item_size(px(62.0))
                            .h(px(count.min(4) as f32 * 62.0))
                        }))
                })
            }))
    }

    fn row(
        self,
        target: RepoRef,
        entry: StashEntry,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let title = stash_title(&entry);
        let oid: String = entry.oid.chars().take(7).collect();
        let id = stash_id(&entry);
        let selected = id.clone();
        let view_action = id.clone();
        let row_target = target.clone();
        let view_target = target.clone();
        view()
            .min_w(px(0.0))
            .gap_1()
            .child(
                button().app_class("h-9 w-full min-w-0 flex-row items-center gap-2 rounded-sm px-2 text-[12px] hover:bg-sidebar-accent selected:bg-sidebar-selection focus-visible:border-ring")
                    .selected(move || self.selected.with(|id| id.as_deref() == Some(selected.as_str())))
                    .disabled(move || self.busy.get() || self.confirming.get())
                    .child(chrome::icon(glyph::ARCHIVE, 13.0).app_class("text-primary"))
                    .child(view().min_w(px(0.0)).flex_1()
                        .child(text(title).truncate())
                        .child(text(oid).app_class("font-mono text-[10px] text-muted-foreground")))
                    .on_press(move || {
                        if self.is_current(&row_target) { self.select_stash(Some(id.clone().into())); }
                    }),
            )
            .child(
                view().flex_row().flex_wrap().gap_1().app_class("pl-2")
                    .child(
                        self.entry_action("changes.stash.view")
                            .on_press(move || {
                                if self.is_current(&view_target) { self.select_stash(Some(view_action.clone().into())); }
                            }),
                    )
                    .children([
                        ("changes.stash.apply", StashAction::Apply),
                        ("changes.stash.pop", StashAction::Pop),
                        ("changes.stash.drop", StashAction::Drop),
                    ].map(|(label, action)| {
                        let entry = entry.clone();
                        let complete = on_change.clone();
                        let target = target.clone();
                        self.entry_action(label)
                            .app_class(if action == StashAction::Drop { "text-destructive" } else { "text-chrome-secondary" })
                            .on_press(move || {
                                if self.is_current(&target) { self.update(entry.clone(), action, complete.clone()); }
                            })
                    })),
            )
    }

    fn entry_action(self, label: &'static str) -> nsh_base::ButtonElement {
        button()
            .app_class("h-5 shrink-0 flex-row items-center rounded-sm px-1 text-[10px] hover:bg-sidebar-accent focus-visible:border-ring disabled:opacity-40")
            .disabled(move || self.busy.get() || self.confirming.get())
            .child(text(move || t!(label)))
    }

    pub(crate) fn toolbar_button(
        self,
        can_stash: impl Fn() -> bool + Copy + 'static,
    ) -> impl IntoElement {
        chrome::title_action()
            .child(chrome::icon(glyph::ARCHIVE, 14.0))
            .child(text(|| t!("changes.stash.title")))
            .accessibility_label(|| Some(t!("changes.stash.buttonTitle").into()))
            .disabled(move || self.busy.get() || !can_stash())
            .on_press(move || {
                if can_stash() {
                    self.open_create();
                }
            })
    }

    pub(crate) fn open_create(self) {
        if !self.busy.get_untracked()
            && !self.confirming.get_untracked()
            && self.target.get_untracked().is_some()
        {
            self.error.set(None);
            self.creating.set(true);
        }
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let after_save = on_change.clone();
        view()
            .child(dynamic(move || {
                self.creating
                    .get()
                    .then(|| self.create_form(after_save.clone()))
            }))
            .child(dynamic(move || {
                if self.creating.get() || self.confirmation.with(Option::is_some) {
                    return None;
                }
                let id = self.selected.get()?;
                self.entries
                    .with(|entries| {
                        entries
                            .iter()
                            .find(|entry| stash_id(entry) == id.as_ref())
                            .cloned()
                    })
                    .map(|entry| {
                        let title = stash_title(&entry);
                        let close = move || {
                            if !self.busy.get_untracked() && !self.confirming.get_untracked() {
                                self.select_stash(None);
                            }
                        };
                        ui::dialog()
                            .label(title.clone())
                            .on_cancel(close)
                            .child(ui::dialog_body(
                                view()
                                    .gap_3()
                                    .p_4()
                                    .child(ui::dialog_heading(title, close))
                                    .child(self.details())
                                    .child(
                                        ui::dialog_actions().child(
                                            ui::dialog_secondary()
                                                .child(text(|| t!("common.close")))
                                                .on_press(close),
                                        ),
                                    ),
                                660.0,
                            ))
                    })
            }))
            .child(dynamic(move || {
                self.confirmation
                    .get()
                    .map(|(entry, action)| self.confirm_action(entry, action, on_change.clone()))
            }))
    }

    fn create_form(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let submit = on_change.clone();
        let close = move || {
            if !self.busy.get_untracked() {
                self.creating.set(false);
                self.error.set(None);
            }
        };
        let title = || t!("changes.stash.saveTitle");
        ui::dialog()
            .label(title)
            .on_cancel(close)
            .child(ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(ui::dialog_heading(title, close))
                    .child(
                        text(|| t!("changes.stash.saveDescription"))
                            .app_class("text-[12px] text-muted-foreground"),
                    )
                    .child(
                        ui::dialog_input()
                            .label(|| t!("changes.stash.messagePlaceholder"))
                            .placeholder(|| t!("changes.stash.messagePlaceholder"))
                            .value(move || self.draft().message)
                            .readonly(self.busy)
                            .on_change(move |message: &str| {
                                self.edit_draft(|draft| draft.message = message.to_owned())
                            })
                            .on_submit(move |message: &str| {
                                self.edit_draft(|draft| draft.message = message.to_owned());
                                self.save(submit.clone());
                            }),
                    )
                    .child(
                        ui::checkbox(
                            || t!("changes.stash.includeUntracked"),
                            move || self.draft().include_untracked,
                            move |checked| {
                                self.edit_draft(|draft| draft.include_untracked = checked)
                            },
                        )
                        .disabled(self.busy),
                    )
                    .child(dynamic(move || self.error.get().map(ui::dialog_error)))
                    .child(
                        ui::dialog_actions()
                            .child(
                                ui::dialog_secondary()
                                    .child(text(|| t!("common.cancel")))
                                    .disabled(self.busy)
                                    .on_press(close),
                            )
                            .child(
                                ui::dialog_primary()
                                    .child(text(|| t!("changes.stash.saveButton")))
                                    .disabled(self.busy)
                                    .on_press(move || self.save(on_change.clone())),
                            ),
                    ),
                460.0,
            ))
    }

    fn confirm_action(
        self,
        entry: StashEntry,
        action: StashAction,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let (message, label) = match action {
            StashAction::Drop => ("changes.stash.dropConfirmTitle", "changes.stash.drop"),
            StashAction::Apply => ("changes.stash.applyConfirmTitle", "changes.stash.apply"),
            StashAction::Pop => ("changes.stash.popConfirmTitle", "changes.stash.pop"),
        };
        let title = t!(message, label = stash_title(&entry));
        let close = move || {
            self.confirmation.set(None);
            self.confirming.set(false);
        };
        ui::dialog()
            .label(title.clone())
            .on_cancel(close)
            .child(ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(ui::dialog_heading(title, close))
                    .child(
                        (action == StashAction::Drop)
                            .then(|| text(|| t!("changes.stash.dropConfirmIrreversible"))),
                    )
                    .child(
                        ui::dialog_actions()
                            .child(
                                ui::dialog_secondary()
                                    .child(text(|| t!("common.cancel")))
                                    .on_press(close),
                            )
                            .child(
                                if action == StashAction::Drop {
                                    ui::dialog_danger()
                                } else {
                                    ui::dialog_primary()
                                }
                                .child(text(move || t!(label)))
                                .on_press(move || {
                                    if let Some((entry, action)) = self.confirmation.get_untracked()
                                    {
                                        close();
                                        self.run(
                                            Operation::Update { entry, action },
                                            on_change.clone(),
                                        );
                                    }
                                }),
                            ),
                    ),
                460.0,
            ))
    }

    fn details(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(dynamic(move || self.detail_message().map(text)))
            .child(dynamic(move || {
                self.files.with(|files| {
                    files
                        .as_ref()
                        .filter(|files| !files.is_empty())
                        .map(|files| {
                            let items = files
                                .iter()
                                .map(|(path, untracked)| {
                                    let label = if *untracked {
                                        format!(
                                            "{path} ({})",
                                            nsh_core::t!("changes.stash.untracked")
                                        )
                                        .into()
                                    } else {
                                        path.clone()
                                    };
                                    SelectItem::new(path.clone(), label)
                                })
                                .collect::<Vec<_>>();
                            view()
                                .gap_2()
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(
                                            crate::ui::dialog_select(
                                                || nsh_core::t!("changes.stash.selectFile"),
                                                move || self.selected_file.get(),
                                            )
                                            .items(items)
                                            .value(move || {
                                                SelectValue::from(self.selected_file.get())
                                            })
                                            .on_change(move |path: &Option<SharedString>| {
                                                if let Some(path) = path {
                                                    self.select_file(path.clone());
                                                }
                                            }),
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
                                                .on_press(move || {
                                                    self.split.update(|split| *split = !*split)
                                                }),
                                        ),
                                )
                                .child(view().h(px(250.0)).child(crate::image_diff::with_preview(
                                    self.context,
                                    self.target,
                                    self.selected_file,
                                    self.preview,
                                    move || {
                                        history_view::diff_panel(
                                            self.selected_file,
                                            self.preview,
                                            self.split,
                                        )
                                    },
                                )))
                        })
                })
            }))
    }

    fn detail_message(self) -> Option<SharedString> {
        if let Some(error) = self.detail_error.get() {
            return Some(error);
        }
        match self.files.with(|files| files.as_ref().map(Vec::is_empty)) {
            None => return Some(nsh_core::t!("changes.stash.detailLoading").into()),
            Some(true) => return Some(nsh_core::t!("changes.stash.detailEmptyFiles").into()),
            Some(false) => {}
        }
        self.preview.with(|preview| {
            match preview {
                Some(preview) if preview.too_large => Some(nsh_core::t!("diff.preview.tooLarge")),
                Some(preview) if preview.truncated => Some(nsh_core::t!("diff.preview.truncated")),
                Some(preview)
                    if preview.diff.files.iter().all(|file| file.hunks.is_empty())
                        && !crate::image_diff::has_images(preview) =>
                {
                    Some(nsh_core::t!("diff.preview.noText"))
                }
                None => Some(nsh_core::t!("diff.preview.loading")),
                _ => None,
            }
            .map(Into::into)
        })
    }

    fn select_stash(self, id: Option<SharedString>) {
        self.selected.set(id);
        self.files.set(None);
        self.selected_file.set(None);
        self.load_detail(None);
    }

    fn select_file(self, path: SharedString) {
        let listed = self.files.with_untracked(|files| {
            files
                .as_ref()
                .is_some_and(|files| files.iter().any(|(file, _)| file == &path))
        });
        if listed && self.selected_file.get_untracked().as_ref() != Some(&path) {
            self.selected_file.set(Some(path.clone()));
            self.load_detail(Some(path));
        }
    }

    fn load_detail(self, path: Option<SharedString>) {
        self.preview.set(None);
        self.detail_error.set(None);
        let request = self.detail_request.get_untracked().wrapping_add(1);
        self.detail_request.set(request);
        let Some(((entry, repo), context)) = self
            .selected_entry()
            .zip(self.target.get_untracked())
            .zip(self.context.get_untracked())
        else {
            return;
        };
        let is_file = path.is_some();
        let options = DiffPreviewRequest {
            path: path.map(|path| path.to_string()),
            staged: None,
            commit_oid: None,
            stash_oid: Some(entry.oid),
            expanded: false,
        };
        crate::ui::spawn_for(self.owner, async move {
            let target = repo.clone();
            let result = blocking(move || {
                get_diff_preview(&context, &target.workspace_id, &target.id, &options)
            })
            .await;
            if self.detail_request.get_untracked() != request || !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok(preview)) if is_file => self.preview.set(Some(preview)),
                Ok(Ok(preview)) => {
                    let files = preview
                        .diff
                        .files
                        .into_iter()
                        .map(|file| (SharedString::from(file.path), file.untracked == Some(true)))
                        .collect::<Vec<_>>();
                    let first = files.first().map(|(path, _)| path.clone());
                    self.files.set(Some(files));
                    if let Some(path) = first {
                        self.select_file(path);
                    }
                }
                Ok(Err(error)) => self.detail_error.set(Some(error.to_string().into())),
                Err(error) => self.detail_error.set(Some(error.to_string().into())),
            }
        });
    }

    fn selected_entry(self) -> Option<StashEntry> {
        let id = self.selected.get_untracked()?;
        self.entries.with_untracked(|entries| {
            entries
                .iter()
                .find(|entry| stash_id(entry) == id.as_ref())
                .cloned()
        })
    }

    fn next_request(self) -> u64 {
        let next = self.request.get_untracked().wrapping_add(1);
        self.request.set(next);
        next
    }

    fn close(self) {
        self.next_request();
        self.select_stash(None);
        self.target.set(None);
        self.creating.set(false);
        self.confirming.set(false);
        self.confirmation.set(None);
    }

    fn refresh(self) {
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        self.select_stash(None);
        let request = self.next_request();
        crate::ui::spawn_for(self.owner, async move {
            let result =
                blocking(move || list_stashes(&context, &repo.workspace_id, Some(&repo.id))).await;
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

    fn draft(self) -> Draft {
        self.target.with(|repo| {
            self.drafts.with(|drafts| {
                repo.as_ref()
                    .and_then(|repo| drafts.get(&repo.id))
                    .cloned()
                    .unwrap_or_default()
            })
        })
    }

    fn edit_draft(self, edit: impl FnOnce(&mut Draft)) {
        if let Some(repo) = self.target.get_untracked() {
            self.drafts
                .update(|drafts| edit(drafts.entry(repo.id).or_default()));
        }
    }

    fn save(self, on_change: impl Fn() + 'static) {
        let draft = self.draft();
        let message = draft.message.trim().to_owned();
        self.run(
            Operation::Save {
                message: (!message.is_empty()).then_some(message),
                include_untracked: draft.include_untracked,
            },
            on_change,
        );
    }

    fn update(self, entry: StashEntry, action: StashAction, on_change: impl Fn() + 'static) {
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || self.confirming.get_untracked() || !self.is_current(&repo) {
            return;
        }
        let request = self.request.get_untracked();
        self.confirming.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let dirty = if action == StashAction::Drop {
                false
            } else {
                let target = repo.clone();
                let result = blocking(move || -> Result<bool> {
                    let repo = context.open_repo(&target.path)?;
                    Ok(!working_copy::status(&repo, &target.id)?.files.is_empty()
                        || !conflict::list_conflicts(&repo)?.is_empty())
                })
                .await;
                if self.request.get_untracked() != request || !self.is_current(&repo) {
                    return;
                }
                match result {
                    Ok(Ok(dirty)) => dirty,
                    Ok(Err(error)) => {
                        self.confirming.set(false);
                        self.report(error.to_string(), true);
                        return;
                    }
                    Err(error) => {
                        self.confirming.set(false);
                        self.report(error.to_string(), true);
                        return;
                    }
                }
            };
            if action == StashAction::Drop || dirty {
                self.confirmation.set(Some((entry, action)));
            } else {
                self.confirming.set(false);
                self.run(Operation::Update { entry, action }, on_change);
            }
        });
    }

    fn run(self, operation: Operation, on_change: impl Fn() + 'static) {
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || self.confirming.get_untracked() || !self.is_current(&repo) {
            return;
        }
        let saving = matches!(&operation, Operation::Save { .. });
        let label = operation.label();
        let request = self.request.get_untracked();
        self.busy.set(true);
        self.error.set(None);
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || operation.run(&context, &target)).await;
            self.busy.set(false);
            self.log.record(&repo, label, matches!(&result, Ok(Ok(_))));
            if saving && matches!(&result, Ok(Ok(_))) {
                self.drafts.update(|drafts| {
                    if let Some(draft) = drafts.get_mut(&repo.id) {
                        draft.message.clear();
                    }
                });
            }
            if !self.is_current(&repo) {
                return;
            }
            let editor_is_current = self.request.get_untracked() == request;
            match result {
                Ok(Ok(message)) => {
                    self.notice.set(message.into());
                    if saving {
                        self.creating.set(false);
                    }
                    if editor_is_current {
                        self.refresh();
                    }
                }
                Ok(Err(error)) => self.report(error.to_string(), editor_is_current),
                Err(error) => self.report(error.to_string(), editor_is_current),
            }
            on_change();
        });
    }

    fn report(self, message: String, editor_is_current: bool) {
        let message = SharedString::from(message);
        if editor_is_current {
            self.error.set(Some(message.clone()));
        }
        self.notice.set(message);
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.active
            .with_untracked(|repo| repo.as_ref() == Some(target))
    }
}
