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
use nsh_core::prelude::*;

use crate::history_view;

#[derive(Clone, Copy)]
pub(crate) struct Stashes {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    active: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    log: crate::operation_log::OperationLog,
    target: Signal<Option<RepoRef>>,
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
    scope: SharedString,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            message: String::new(),
            scope: "all".into(),
        }
    }
}

fn stash_id(entry: &StashEntry) -> String {
    format!("{}:{}:{}", entry.index, entry.oid, entry.message)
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
            let _ = active.get();
            state.close();
        });
        state
    }

    pub(crate) fn button(self) -> impl IntoElement {
        crate::chrome::resource_button()
            .child(text(|| nsh_core::t!("changes.stash.title")))
            .disabled(move || self.busy.get() || self.active.with(Option::is_none))
            .on_press(move || self.open())
    }

    pub(crate) fn toolbar_button(self) -> impl IntoElement {
        crate::chrome::title_action()
            .child(crate::chrome::icon(crate::chrome::glyph::ARCHIVE, 14.0))
            .child(text(|| nsh_core::t!("changes.stash.title")))
            .disabled(move || self.busy.get() || self.active.with(Option::is_none))
            .on_press(move || self.open())
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        dynamic(move || {
            self.target
                .with(Option::is_some)
                .then(|| self.editor(on_change.clone()))
        })
    }

    fn editor(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let submit = on_change.clone();
        let after_confirm = on_change.clone();
        let save = on_change.clone();
        let mut actions = view().flex_row().flex_wrap().items_center().gap_2();
        for (label, action) in [
            ("changes.stash.apply", StashAction::Apply),
            ("changes.stash.pop", StashAction::Pop),
            ("changes.stash.drop", StashAction::Drop),
        ] {
            let complete = on_change.clone();
            actions = actions.child(
                if action == StashAction::Drop {
                    crate::ui::dialog_danger()
                } else {
                    crate::ui::dialog_secondary()
                }
                .child(text(move || nsh_core::t!(label)))
                .disabled(move || {
                    self.busy.get() || self.confirming.get() || self.selected.with(Option::is_none)
                })
                .on_press(move || self.update(action, complete.clone())),
            );
        }
        crate::ui::dialog()
            .label(|| nsh_core::t!("changes.stash.title"))
            .on_cancel(move || self.dismiss())
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("changes.stash.title"),
                        move || self.dismiss(),
                    ))
                    .child(
                        crate::ui::dialog_select(
                            || nsh_core::t!("changes.stash.select"),
                            move || {
                                let selected = self.selected.get()?;
                                self.entries.with(|entries| {
                                    entries
                                        .iter()
                                        .find(|entry| stash_id(entry) == selected.as_ref())
                                        .map(|entry| {
                                            format!("stash@{{{}}}  {}", entry.index, entry.message)
                                                .into()
                                        })
                                })
                            },
                        )
                        .items(move || {
                            self.entries.with(|entries| {
                                entries
                                    .iter()
                                    .map(|entry| {
                                        SelectItem::new(
                                            stash_id(entry),
                                            format!("stash@{{{}}}  {}", entry.index, entry.message),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .value(move || SelectValue::from(self.selected.get()))
                        .disabled(move || {
                            self.busy.get()
                                || self.confirming.get()
                                || self.entries.with(Vec::is_empty)
                        })
                        .on_change(move |id: &Option<SharedString>| self.select_stash(id.clone())),
                    )
                    .child(dynamic(move || {
                        self.selected.with(Option::is_some).then(|| self.details())
                    }))
                    .child(actions)
                    .child(dynamic(move || {
                        self.confirmation.get().map(|(entry, action)| {
                            let complete = after_confirm.clone();
                            let (message, label) = match action {
                                StashAction::Drop => {
                                    ("changes.stash.dropConfirmTitle", "changes.stash.drop")
                                }
                                StashAction::Apply => {
                                    ("changes.stash.applyConfirmTitle", "changes.stash.apply")
                                }
                                StashAction::Pop => {
                                    ("changes.stash.popConfirmTitle", "changes.stash.pop")
                                }
                            };
                            let stash = format!("stash@{{{}}} {}", entry.index, entry.message);
                            let mut message = nsh_core::t!(message, label = stash);
                            if action == StashAction::Drop {
                                message.push(' ');
                                message.push_str(&nsh_core::t!(
                                    "changes.stash.dropConfirmIrreversible"
                                ));
                            }
                            crate::ui::confirm(
                                message,
                                move || nsh_core::t!(label),
                                action == StashAction::Drop,
                                move || {
                                    if let Some((entry, action)) = self.confirmation.get_untracked()
                                    {
                                        self.confirmation.set(None);
                                        self.confirming.set(false);
                                        self.run(
                                            Operation::Update { entry, action },
                                            complete.clone(),
                                        );
                                    }
                                },
                                move || {
                                    self.confirmation.set(None);
                                    self.confirming.set(false);
                                },
                            )
                        })
                    }))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("changes.stash.messagePlaceholder"))
                            .placeholder(|| nsh_core::t!("changes.stash.messagePlaceholder"))
                            .value(move || self.draft().message)
                            .readonly(move || self.busy.get())
                            .on_change(move |message: &str| {
                                self.edit_draft(|draft| draft.message = message.to_owned())
                            })
                            .on_submit(move |message: &str| {
                                self.edit_draft(|draft| draft.message = message.to_owned());
                                self.save(submit.clone());
                            }),
                    )
                    .child(
                        crate::ui::dialog_select(
                            || nsh_core::t!("changes.stash.scope"),
                            move || {
                                Some(if self.draft().scope.as_ref() == "all" {
                                    nsh_core::t!("changes.stash.includeUntracked").into()
                                } else {
                                    nsh_core::t!("changes.stash.trackedOnly").into()
                                })
                            },
                        )
                        .items(|| {
                            vec![
                                SelectItem::new(
                                    "all",
                                    nsh_core::t!("changes.stash.includeUntracked"),
                                ),
                                SelectItem::new(
                                    "tracked",
                                    nsh_core::t!("changes.stash.trackedOnly"),
                                ),
                            ]
                        })
                        .value(move || SelectValue::from(Some(self.draft().scope)))
                        .disabled(move || self.busy.get())
                        .on_change(move |id: &Option<SharedString>| {
                            if let Some(id) = id {
                                self.edit_draft(|draft| draft.scope = id.clone());
                            }
                        }),
                    )
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(move || self.busy.get() || self.confirming.get())
                                    .on_press(move || self.dismiss()),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("changes.stash.saveButton")))
                                    .disabled(move || self.busy.get() || self.confirming.get())
                                    .on_press(move || self.save(save.clone())),
                            ),
                    ),
                540.0,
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
        self.confirming.set(false);
        self.confirmation.set(None);
    }

    fn dismiss(self) {
        if !self.busy.get_untracked() && !self.confirming.get_untracked() {
            self.close();
        }
    }

    fn open(self) {
        let Some(repo) = self.active.get_untracked() else {
            return;
        };
        self.error.set(None);
        self.entries.set(Vec::new());
        self.target.set(Some(repo));
        self.refresh();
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
        self.entries.set(Vec::new());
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
                include_untracked: draft.scope.as_ref() == "all",
            },
            on_change,
        );
    }

    fn update(self, action: StashAction, on_change: impl Fn() + 'static) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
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
                }
                Ok(Err(error)) => self.report(error.to_string(), editor_is_current),
                Err(error) => self.report(error.to_string(), editor_is_current),
            }
            if editor_is_current {
                self.refresh();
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
