use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use gitwave_core::{
    application::{
        AppContext,
        desktop_services::{InlineAuth, TagInfo, references::head_commit},
        sync_ops,
        tag_management::{
            TagDeleteOutcome, TagDeletion, TagPlan, create_prepared, delete_prepared_with_remote,
            prepare_tag_deletion, prepare_tags,
        },
    },
    domain::{
        error::Result,
        error_codes::git::{DELETE_LOCAL_TAG_AFTER_REMOTE_FAILED, TAG_CHANGED},
        workspace::RepoRef,
    },
};
use nsh_base::{SelectItem, SelectValue, Tree, TreeApi, TreeEntry, TreeItem, menu_item, tree};
use nsh_core::{element::component_ref, prelude::*, t};

use crate::{chrome, ui};

#[derive(Clone, Copy)]
pub(crate) struct Tags {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repo: Signal<Option<RepoRef>>,
    commit: Signal<Option<String>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    session: Signal<Option<Session>>,
    entries: Signal<Vec<TagInfo>>,
    delete_prompt: Signal<Option<DeletePrompt>>,
    delete_draft: Signal<DeleteDraft>,
    running_delete: Signal<Option<RunningDelete>>,
    auth_prompt: Signal<Option<TagAuthPrompt>>,
    auth_fields: Signal<crate::sync::AuthFields>,
    name: Signal<String>,
    annotation: Signal<String>,
    error: Signal<Option<SharedString>>,
}

#[derive(Clone)]
struct Session {
    repo: RepoRef,
    tip: String,
    remotes: Vec<String>,
    default_remote: String,
    plan: Arc<Mutex<TagPlan>>,
}

impl Session {
    fn from_plan(repo: RepoRef, plan: TagPlan) -> Self {
        let tip = plan.tip().to_string();
        let remotes = plan.remotes().to_vec();
        let default_remote = plan.default_remote().unwrap_or_default().to_owned();
        Self {
            repo,
            tip,
            remotes,
            default_remote,
            plan: Arc::new(Mutex::new(plan)),
        }
    }
}

fn same_repo(left: &RepoRef, right: &RepoRef) -> bool {
    left.id == right.id && left.workspace_id == right.workspace_id && left.path == right.path
}

#[derive(Clone)]
struct DeletePrompt {
    repo: RepoRef,
    name: SharedString,
    remotes: Vec<String>,
    source: DeleteSource,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct DeleteDraft {
    delete_remote: bool,
    selected_remote: String,
    error: Option<SharedString>,
}

#[derive(Clone)]
enum DeleteSource {
    Standalone(Arc<Mutex<TagDeletion>>),
    Session(Arc<Mutex<TagPlan>>),
}

#[derive(Clone)]
struct RunningDelete {
    cancel: Arc<AtomicBool>,
    timed_out: bool,
}

#[derive(Clone)]
struct TagAuthPrompt {
    repo: RepoRef,
    remote: String,
    origin: String,
}

fn outcome_message(name: &str, outcome: TagDeleteOutcome) -> String {
    match outcome {
        TagDeleteOutcome::LocalOnly => t!("repo.tags.deleteDialog.deletedLocal", name = name),
        TagDeleteOutcome::LocalAndRemote {
            remote,
            remote_already_absent: false,
        } => t!(
            "repo.tags.deleteDialog.deletedLocalAndRemote",
            name = name,
            remote = remote
        ),
        TagDeleteOutcome::LocalAndRemote {
            remote,
            remote_already_absent: true,
        } => t!(
            "repo.tags.deleteDialog.deletedLocalRemoteAbsent",
            name = name,
            remote = remote
        ),
    }
}

impl Tags {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repo: Signal<Option<RepoRef>>,
        commit: Signal<Option<String>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        let tags = Self {
            owner: Owner::current(),
            context,
            repo,
            commit,
            busy,
            notice,
            session: signal_with(None, SignalEquals::Never),
            entries: signal_with(Vec::new(), SignalEquals::Never),
            delete_prompt: signal_with(None, SignalEquals::Never),
            delete_draft: signal(DeleteDraft::default()),
            running_delete: signal_with(None, SignalEquals::Never),
            auth_prompt: signal_with(None, SignalEquals::Never),
            auth_fields: signal(crate::sync::AuthFields::default()),
            name: signal(String::new()),
            annotation: signal(String::new()),
            error: signal(None),
        };
        effect(move || {
            let _ = repo.get();
            tags.session.set(None);
            tags.close_delete();
            tags.close_auth();
        });
        tags
    }

    pub(crate) fn panel(
        self,
        tags: impl Fn() -> Option<Vec<TagInfo>> + 'static,
        on_locate: impl Fn(String) + Clone + 'static,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let entries = computed(move || sidebar_tags(tags()));
        let requested = signal(None::<SharedString>);
        let open = signal(false);
        effect(move || {
            self.repo.get();
            requested.set(None);
            open.set(false);
        });
        let has_tags = computed(move || {
            entries.with(|tags| tags.as_ref().is_some_and(|tags| !tags.is_empty()))
        });
        let selected = computed(move || {
            let commit = self.commit.get()?;
            entries.with(|items| {
                let items = items.as_ref()?;
                if let Some(name) = requested.get().filter(|name| {
                    items
                        .iter()
                        .any(|tag| tag.sha == commit && tag.name == name.as_ref())
                }) {
                    return Some(name);
                }
                items
                    .iter()
                    .find(|tag| tag.sha == commit)
                    .map(|tag| tag.name.clone().into())
            })
        });
        let locate = move |name: &SharedString| {
            requested.set(Some(name.clone()));
            if let Some(sha) = entries.with_untracked(|items| {
                items
                    .as_ref()?
                    .iter()
                    .find(|tag| tag.name == name.as_ref() && !tag.sha.is_empty())
                    .map(|tag| tag.sha.clone())
            }) {
                on_locate(sha);
            }
        };
        let activate = locate.clone();
        let locate_row = locate.clone();
        let tree_ref = component_ref::<Tree>();
        view()
            .child(view().flex_row().items_center().justify_between()
                .child(dynamic(move || {
                    if has_tags.get() {
                        chrome::resource_disclosure(open, chrome::glyph::TAG, || t!("repo.tags.title")).flex_1()
                            .on_press(move || open.update(|open| *open = !*open))
                            .into_element()
                    } else {
                        chrome::resource_disclosure(open, chrome::glyph::TAG, || t!("repo.tags.title")).disabled(true).into_element()
                    }
                }))
                .child(crate::chrome::title_action()
                    .accessibility_label(|| Some(t!("branches.menu.newTag").into()))
                    .disabled(move || self.busy.get() || self.repo.with(Option::is_none))
                    .child(chrome::icon(chrome::glyph::PLUS, 14.0))
                    .on_press(move || self.open(self.commit.get_untracked()))))
            .child(dynamic(move || {
                entries.with(|items| items.as_ref().is_some_and(Vec::is_empty)).then(|| {
                    text(|| t!("repo.tags.empty")).app_class("px-2 py-1 text-[11px] text-workbench-muted")
                })
            }))
            .child(tree()
                .component_ref(&tree_ref)
                .app_class(move || (!(has_tags.get() && open.get())).then(|| SharedString::from("hidden")))
                .accessibility_label(|| Some(t!("repo.tags.title").into()))
                .h(move || px(entries.with(|tags| tags.as_ref().map_or(0, Vec::len)).min(8) as f32 * 28.0))
                .item_class("group/tag-row cursor-pointer disabled:cursor-default h-7 justify-center overflow-hidden rounded-md border border-transparent px-2 hover:bg-sidebar-accent selected:bg-row-selection selected:hover:bg-row-selection focus-visible:border-ring")
                .items(move || entries.with(|tags| tags.iter().flatten().map(|tag| TreeItem::new(tag.name.clone(), tag.name.clone())).collect::<Vec<_>>()))
                .selected(move || SelectValue::from(selected.get()))
                .on_selected_change(locate)
                .on_action(activate)
                .render_item(move |entry: &TreeEntry| {
                    let id = entry.id.clone();
                    let target = id.clone();
                    let tag = computed(move || entries.with(|tags| tags.as_ref()?.iter().find(|tag| tag.name == id.as_ref()).cloned()));
                    let label = entry.label.clone();
                    let fallback = label.clone();
                    let change = on_change.clone();
                    let locate = locate_row.clone();
                    crate::chrome::row_context_menu()
                        .w_full()
                        .min_w(px(0.0))
                        .trigger(view().w_full().min_w(px(0.0)).h_full().flex_row().items_center().gap_2()
                            .tooltip(crate::chrome::tooltip_label(move || tag.with(|tag| tag.as_ref().and_then(|tag| tag.annotation.clone()).unwrap_or_else(|| fallback.to_string()))))
                            .on_press(move || {
                                locate(&target);
                                if let Some(api) = tree_ref.api::<TreeApi>() {
                                    api.focus();
                                }
                            })
                            .child(crate::chrome::icon(crate::chrome::glyph::TAG, 12.0))
                            .child(text(label).flex_1().min_w(px(0.0)).truncate())
                            .child(dynamic(move || tag.with(|tag| {
                                let sha = tag.as_ref()?.sha.get(..7)?;
                                Some(text(format!("({sha})")).app_class("shrink-0 font-mono text-[11px] text-workbench-muted group-selected/tag-row:text-foreground"))
                            }))))
                        .child(menu_item()
                            .app_class("cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 text-destructive focus:bg-accent disabled:opacity-40")
                            .disabled(move || self.busy.get())
                            .child(text(|| t!("repo.tags.menu.delete")))
                            .on_select(move || {
                                if let Some(tag) = tag.get_untracked() {
                                    self.delete_row(tag, change.clone());
                                }
                            }))
                }))
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let on_delete = on_change.clone();
        let on_auth = on_change.clone();
        view()
            .child(dynamic(move || {
                self.session
                    .get()
                    .map(|session| self.editor(session, on_change.clone()))
            }))
            .child(dynamic(move || {
                self.delete_prompt
                    .get()
                    .map(|prompt| self.delete_dialog(prompt, on_delete.clone()))
            }))
            .child(dynamic(move || {
                self.auth_prompt
                    .get()
                    .map(|prompt| self.auth_dialog(prompt, on_auth.clone()))
            }))
    }

    pub(crate) fn open_at(self, commit: String) {
        self.open(Some(commit));
    }

    fn open(self, commit: Option<String>) {
        let Some((context, repo)) = self.context.get_untracked().zip(self.repo.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let target = repo.clone();
            let result = blocking(move || {
                let commit = match commit {
                    Some(commit) => commit,
                    None => head_commit(&target)?.0,
                };
                prepare_tags(&context, &target.workspace_id, &target.id, &commit)
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok(plan)) => {
                    self.entries.set(plan.tags().to_vec());
                    self.close_delete();
                    self.close_auth();
                    self.name.set(String::new());
                    self.annotation.set(String::new());
                    self.error.set(None);
                    self.session.set(Some(Session::from_plan(repo, plan)));
                }
                Ok(Err(error)) => self.notice.set(crate::locale::error_message(&error).into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn editor(self, session: Session, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let tip = session.tip.clone();
        let title = move || t!("commits.tag.managerTitle", sha = &tip[..7]);
        let after_create = on_change.clone();
        let close = move || self.close();
        ui::dialog()
            .label(title.clone())
            .on_cancel(close)
            .child(ui::dialog_body_with_backdrop(
                view()
                    .gap_3()
                    .p_4()
                    .child(ui::dialog_heading(title, close))
                    .child(
                        scroll()
                            .min_h(px(0.0))
                            .max_h(|| px((nsh_core::element::window().height.0 - 197.0).max(50.0)))
                            .child(
                                view()
                                    .gap_3()
                                    .child(self.manager_rows(session))
                                    .child(
                                        view()
                                            .gap_2()
                                            .app_class("rounded-xl bg-background p-3")
                                            .child(
                                                ui::focused_dialog_input(close)
                                                    .min_h(px(33.0))
                                                    .h(px(33.0))
                                                    .label(|| t!("commits.tag.name"))
                                                    .placeholder(|| {
                                                        t!("commits.tag.namePlaceholder")
                                                    })
                                                    .value(self.name)
                                                    .readonly(self.busy)
                                                    .on_change(move |value: &str| {
                                                        self.name.set(value.to_owned())
                                                    }),
                                            )
                                            .child(
                                                ui::dialog_input()
                                                    .h(px(50.0))
                                                    .label(|| t!("commits.tag.annotation"))
                                                    .placeholder(|| {
                                                        t!("commits.tag.annotationPlaceholder")
                                                    })
                                                    .value(self.annotation)
                                                    .multiline(true)
                                                    .readonly(self.busy)
                                                    .on_change(move |value: &str| {
                                                        self.annotation.set(value.to_owned())
                                                    }),
                                            ),
                                    )
                                    .child(dynamic(move || self.error.get().map(ui::dialog_error))),
                            ),
                    )
                    .child(ui::dialog_form_actions(
                        ui::dialog_close()
                            .w(relative(0.3125))
                            .disabled(self.busy)
                            .on_press(close),
                        ui::dialog_primary()
                            .child(text(|| t!("commits.tag.createButton")))
                            .disabled(move || {
                                self.busy.get() || self.name.with(|name| name.trim().is_empty())
                            })
                            .on_press(move || self.create(after_create.clone())),
                    )),
                480.0,
                false,
                close,
            ))
    }

    fn manager_rows(self, session: Session) -> impl IntoElement {
        dynamic(move || {
            let session = session.clone();
            self.entries.with(move |tags| {
                view()
                    .gap(px(6.0))
                    .app_class("rounded-xl bg-background p-3")
                    .child(tags.is_empty().then(|| {
                        text(|| t!("commits.tag.none"))
                            .app_class("text-[12px] italic text-muted-foreground")
                    }))
                    .children(tags.iter().map(|tag| {
                        let name = tag.name.clone();
                        let selected = name.clone();
                        let announce = name.clone();
                        let target_session = session.clone();
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .app_class("rounded-md border border-border px-2 py-1.5")
                            .child(chrome::icon(chrome::glyph::TAG, 13.0))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(text(name).truncate().app_class("text-xs font-medium"))
                                    .child(
                                        tag.annotation
                                            .clone()
                                            .filter(|value| !value.is_empty())
                                            .map(|annotation| {
                                                text(|| t!("commits.tag.annotated"))
                                                    .app_class(
                                                        "shrink-0 text-xs text-muted-foreground",
                                                    )
                                                    .tooltip(chrome::tooltip_label(annotation))
                                            }),
                                    ),
                            )
                            .child(
                                chrome::title_action()
                                    .size(px(28.0))
                                    .px_0()
                                    .justify_center()
                                    .disabled(self.busy)
                                    .accessibility_label(move || {
                                        Some(t!("commits.tag.deleteAria", name = announce).into())
                                    })
                                    .child(chrome::icon(chrome::glyph::TRASH, 13.0))
                                    .on_press(move || {
                                        self.open_session_delete(
                                            target_session.clone(),
                                            selected.clone(),
                                        );
                                    }),
                            )
                    }))
            })
        })
    }

    fn delete_dialog(
        self,
        prompt: DeletePrompt,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let name = prompt.name.clone();
        let description_name = name.clone();
        let detail_name = name.clone();
        let remotes = prompt.remotes.clone();
        let has_remotes = !remotes.is_empty();
        let single_remote = (remotes.len() == 1).then(|| remotes[0].clone());
        let valid_remotes = remotes.clone();
        let dismiss = move || self.cancel_or_close_delete();
        let cancel_disabled = move || {
            if let Some(running) = self.running_delete.get() {
                running.timed_out || running.cancel.load(Ordering::Acquire)
            } else {
                self.busy.get()
            }
        };
        let title = || t!("repo.tags.deleteDialog.title");
        let remote_selector = (remotes.len() > 1).then(|| {
            let items: Vec<SelectItem> = remotes
                .iter()
                .map(|remote| SelectItem::new(remote.clone(), remote.clone()))
                .collect();
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(|| t!("commits.sync.remote"))
                        .w(px(64.0))
                        .flex_none()
                        .app_class("text-xs text-muted-foreground"),
                )
                .child(
                    view().flex_1().min_w(px(0.0)).child(
                        ui::dialog_select(
                            || t!("commits.sync.remote"),
                            move || {
                                Some(
                                    self.delete_draft
                                        .with(|draft| draft.selected_remote.clone().into()),
                                )
                            },
                        )
                        .items(items)
                        .value(move || {
                            SelectValue::from(Some(
                                self.delete_draft.with(|draft| {
                                    SharedString::from(draft.selected_remote.clone())
                                }),
                            ))
                        })
                        .disabled(move || {
                            self.busy.get() || !self.delete_draft.with(|draft| draft.delete_remote)
                        })
                        .on_change(move |value: &Option<SharedString>| {
                            if let Some(remote) = value
                                .as_ref()
                                .filter(|name| valid_remotes.iter().any(|r| r == name.as_ref()))
                            {
                                self.delete_draft.update(|draft| {
                                    draft.selected_remote = remote.to_string();
                                    draft.error = None;
                                });
                            }
                        }),
                    ),
                )
        });
        ui::dialog()
            .role(AccessibilityRole::AlertDialog)
            .label(title)
            .on_cancel(dismiss)
            .child(ui::dialog_body_in_viewport(
                view()
                    .p_4()
                    .gap_3()
                    .child(ui::dialog_heading_with_close(title, dismiss, cancel_disabled))
                    .child(ui::dialog_description(move || {
                        if has_remotes {
                            t!(
                                "repo.tags.deleteDialog.description",
                                name = description_name
                            )
                        } else {
                            t!(
                                "repo.tags.deleteDialog.descriptionLocalOnly",
                                name = description_name
                            )
                        }
                    }))
                    .child(
                        view()
                            .app_class("flex-row items-center gap-2 rounded-md bg-muted p-2")
                            .child(ui::dialog_label(|| t!("commits.header.tag")))
                            .child(text(detail_name).app_class("min-w-0 flex-1 truncate text-sm")),
                    )
                    .child(has_remotes.then(|| {
                        let single = single_remote.clone();
                        view()
                            .gap_2()
                            .p_3()
                            .app_class("rounded-[12px] bg-muted")
                            .child(
                                ui::checkbox(
                                    move || {
                                        if let Some(remote) = &single {
                                            t!(
                                                "repo.tags.deleteDialog.alsoDeleteRemoteSingle",
                                                remote = remote
                                            )
                                        } else {
                                            t!("repo.tags.deleteDialog.alsoDeleteRemote")
                                        }
                                    },
                                    move || self.delete_draft.with(|draft| draft.delete_remote),
                                    move |checked| {
                                        self.delete_draft.update(|draft| {
                                            draft.delete_remote = checked;
                                            draft.error = None;
                                        });
                                    },
                                )
                                .disabled(self.busy),
                            )
                            .child(remote_selector)
                    }))
                    .child(dynamic(move || {
                        self.delete_draft.with(|draft| {
                            draft.delete_remote.then(|| {
                                let remote = draft.selected_remote.clone();
                                text(move || {
                                    t!(
                                        "repo.tags.deleteDialog.remoteWarning",
                                        remote = remote
                                    )
                                })
                                .app_class("rounded-[6px] border border-destructive/30 bg-muted p-2 text-xs text-foreground")
                            })
                        })
                    }))
                    .child(dynamic(move || {
                        self.delete_draft
                            .with(|draft| draft.error.clone().map(ui::dialog_error))
                    }))
                    .child(ui::dialog_form_actions(
                        ui::focus_dialog_button(ui::dialog_cancel())
                            .w(relative(0.3125))
                            .disabled(cancel_disabled)
                            .on_press(dismiss),
                        ui::dialog_danger()
                            .child(text(move || {
                                if self.delete_draft.with(|draft| draft.delete_remote) {
                                    t!("repo.tags.deleteDialog.deleteLocalAndRemote")
                                } else {
                                    t!("repo.tags.deleteDialog.deleteLocal")
                                }
                            }))
                            .disabled(move || {
                                self.busy.get()
                                    || self.delete_draft.with(|draft| {
                                        draft.delete_remote && draft.selected_remote.is_empty()
                                    })
                            })
                            .on_press(move || self.confirm_delete(None, on_change.clone())),
                    )),
                480.0,
                0.9,
                false,
            ))
    }

    fn auth_dialog(
        self,
        prompt: TagAuthPrompt,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        crate::sync::auth_dialog_view(
            prompt.remote,
            prompt.origin,
            self.auth_fields,
            move || self.close_auth(),
            move || self.retry_auth(on_change.clone()),
        )
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.session.set(None);
        }
    }

    fn close_delete(self) {
        self.delete_prompt.set(None);
        self.delete_draft.set(DeleteDraft::default());
        self.running_delete.set(None);
    }

    fn close_auth(self) {
        self.auth_prompt.set(None);
        self.auth_fields.set(crate::sync::AuthFields::default());
    }

    fn cancel_or_close_delete(self) {
        if let Some(running) = self.running_delete.get_untracked() {
            if !running.timed_out && !running.cancel.swap(true, Ordering::AcqRel) {
                self.running_delete.set(Some(running));
                self.notice.set(t!("status.sync.cancelling").into());
            }
            return;
        }
        if !self.busy.get_untracked() {
            self.close_delete();
        }
    }

    fn open_session_delete(self, session: Session, name: String) {
        if self.busy.get_untracked()
            || !self.is_current(&session.repo)
            || self.delete_prompt.with_untracked(Option::is_some)
            || self.auth_prompt.with_untracked(Option::is_some)
        {
            return;
        }
        self.delete_draft.set(DeleteDraft {
            delete_remote: false,
            selected_remote: session.default_remote,
            error: None,
        });
        self.delete_prompt.set(Some(DeletePrompt {
            repo: session.repo,
            name: name.into(),
            remotes: session.remotes,
            source: DeleteSource::Session(session.plan),
        }));
    }

    fn open_standalone_delete(self, repo: RepoRef, deletion: TagDeletion) {
        let name = deletion.name().to_owned();
        let remotes = deletion.remotes().to_vec();
        let selected_remote = deletion.default_remote().unwrap_or_default().to_owned();
        self.delete_draft.set(DeleteDraft {
            delete_remote: false,
            selected_remote,
            error: None,
        });
        self.delete_prompt.set(Some(DeletePrompt {
            repo,
            name: name.into(),
            remotes,
            source: DeleteSource::Standalone(Arc::new(Mutex::new(deletion))),
        }));
    }

    fn create(self, on_change: impl Fn() + 'static) {
        let Some(session) = self.session.get_untracked() else {
            return;
        };
        let name = self.name.get_untracked().trim().to_owned();
        if !name.is_empty() && !self.busy.get_untracked() {
            self.busy.set(true);
            self.create_in_session(session, name, self.annotation.get_untracked(), on_change);
        }
    }

    fn delete_row(self, tag: TagInfo, on_change: impl Fn() + 'static) {
        let Some((context, repo)) = self.context.get_untracked().zip(self.repo.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked()
            || self.delete_prompt.with_untracked(Option::is_some)
            || self.auth_prompt.with_untracked(Option::is_some)
        {
            return;
        }
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let target = repo.clone();
            let prepare_context = context.clone();
            let prepared = blocking(move || {
                prepare_tag_deletion(&prepare_context, &target.workspace_id, &target.id, &tag)
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match prepared {
                Ok(Ok(plan)) => self.open_standalone_delete(repo, plan),
                Ok(Err(error)) => {
                    self.notice.set(crate::locale::error_message(&error).into());
                    on_change();
                }
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn retry_auth(self, on_change: impl Fn() + 'static) {
        let Some(prompt) = self.auth_prompt.get_untracked() else {
            return;
        };
        let fields = self.auth_fields.get_untracked();
        let username = fields.username.trim();
        if self.busy.get_untracked()
            || !self.is_current(&prompt.repo)
            || username.is_empty()
            || fields.password.is_empty()
        {
            return;
        }
        let auth = InlineAuth::new(username.to_owned(), fields.password, fields.remember)
            .for_remote_origin(prompt.origin);
        self.close_auth();
        self.confirm_delete(Some(auth), on_change);
    }

    fn confirm_delete(self, auth: Option<InlineAuth>, on_change: impl Fn() + 'static) {
        let Some((prompt, context)) = self
            .delete_prompt
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&prompt.repo) {
            return;
        }
        let draft = self.delete_draft.get_untracked();
        let remote = (draft.delete_remote && !draft.selected_remote.is_empty())
            .then_some(draft.selected_remote);
        self.delete_draft.update(|draft| draft.error = None);
        self.busy.set(true);
        let name = prompt.name.to_string();
        let repo = prompt.repo.clone();
        self.notice.set(
            match &remote {
                Some(remote) => t!(
                    "repo.tags.deleteDialog.deletingRemote",
                    name = name,
                    remote = remote
                ),
                None => t!("repo.tags.deleteDialog.deleting", name = name),
            }
            .into(),
        );
        let flag = Arc::new(AtomicBool::new(false));
        if remote.is_some() {
            self.running_delete.set(Some(RunningDelete {
                cancel: flag.clone(),
                timed_out: false,
            }));
            self.set_delete_timeout(flag.clone());
        } else {
            self.running_delete.set(None);
        }
        let is_session = matches!(prompt.source, DeleteSource::Session(_));
        let source = prompt.source;
        let run_flag = flag.clone();
        let run_remote = remote.clone();
        let run_name = name.clone();
        let run_repo = repo.clone();
        let had_auth = auth.is_some();
        crate::ui::spawn_for(self.owner, async move {
            let outcome = blocking(
                move || -> Result<(TagDeleteOutcome, Option<Result<Vec<TagInfo>>>)> {
                    let _sync_guard = run_remote
                        .as_ref()
                        .map(|_| sync_ops::register(&run_repo.workspace_id, &run_flag));
                    match source {
                        DeleteSource::Standalone(plan) => {
                            let mut plan = plan
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            let outcome = plan.execute_with_remote(
                                &context,
                                run_remote.as_deref(),
                                Some(run_flag),
                                auth.as_ref(),
                            )?;
                            Ok((outcome, None))
                        }
                        DeleteSource::Session(plan) => {
                            let mut plan = plan
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            let outcome = delete_prepared_with_remote(
                                &context,
                                &mut plan,
                                &run_name,
                                run_remote.as_deref(),
                                Some(run_flag),
                                auth.as_ref(),
                            )?;
                            let refreshed = prepare_tags(
                                &context,
                                &run_repo.workspace_id,
                                &run_repo.id,
                                &plan.tip().to_string(),
                            )
                            .map(|new_plan| {
                                let tags = new_plan.tags().to_vec();
                                *plan = new_plan;
                                tags
                            });
                            Ok((outcome, Some(refreshed)))
                        }
                    }
                },
            )
            .await;
            let timed_out = self.running_delete.with_untracked(|running| {
                running.as_ref().is_some_and(|running| running.timed_out)
            });
            self.running_delete.set(None);
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match outcome {
                Ok(Ok((result, refreshed))) => {
                    self.close_delete();
                    let message = outcome_message(&name, result);
                    match refreshed {
                        Some(Ok(tags)) => {
                            self.entries.set(tags);
                            self.notice.set(message.into());
                        }
                        Some(Err(error)) => {
                            self.session.set(None);
                            let error = crate::locale::error_message(&error);
                            self.notice.set(
                                t!(
                                    "repo.tags.deleteDialog.reloadFailed",
                                    message = message,
                                    error = error
                                )
                                .into(),
                            );
                        }
                        None => self.notice.set(message.into()),
                    }
                    on_change();
                }
                Ok(Err(error)) => {
                    if !timed_out
                        && !flag.load(Ordering::Acquire)
                        && !had_auth
                        && let Some((challenged_remote, origin)) =
                            crate::sync::auth_challenge(&error)
                        && remote.as_deref() == Some(challenged_remote.as_str())
                    {
                        self.notice.set(crate::locale::error_message(&error).into());
                        self.auth_prompt.set(Some(TagAuthPrompt {
                            repo,
                            remote: challenged_remote,
                            origin,
                        }));
                        return;
                    }
                    if matches!(
                        error.code(),
                        DELETE_LOCAL_TAG_AFTER_REMOTE_FAILED | TAG_CHANGED
                    ) {
                        let localized = crate::locale::error_message(&error);
                        self.close_delete();
                        if is_session {
                            self.session.set(None);
                        }
                        self.notice.set(localized.into());
                        on_change();
                    } else {
                        let localized = if timed_out {
                            let operation = t!("repo.tags.deleteDialog.title");
                            crate::locale::error_message(&sync_ops::timeout_error(&operation))
                        } else {
                            crate::locale::error_message(&error)
                        };
                        self.delete_draft
                            .update(|draft| draft.error = Some(localized.clone().into()));
                        self.notice.set(localized.into());
                    }
                }
                Err(error) => {
                    let message = error.to_string();
                    self.delete_draft
                        .update(|draft| draft.error = Some(message.clone().into()));
                    self.notice.set(message.into());
                }
            }
        });
    }

    fn set_delete_timeout(self, flag: Arc<AtomicBool>) {
        crate::ui::spawn_for(self.owner, async move {
            timer(sync_ops::SYNC_OP_TIMEOUT).await;
            let Some(mut running) = self
                .running_delete
                .get_untracked()
                .filter(|running| Arc::ptr_eq(&running.cancel, &flag))
            else {
                return;
            };
            let operation = t!("repo.tags.deleteDialog.title");
            let message = crate::locale::error_message(&sync_ops::timeout_error(&operation));
            let notice = t!("status.sync.timeoutWaiting", message = message);
            self.notice.set(notice.clone().into());
            self.delete_draft.update(|draft| {
                draft.error = Some(notice.into());
            });
            running.timed_out = true;
            self.running_delete.set(Some(running));
            flag.store(true, Ordering::Release);
        });
    }

    fn create_in_session(
        self,
        session: Session,
        name: String,
        annotation: String,
        on_change: impl Fn() + 'static,
    ) {
        let Some(context) = self.context.get_untracked() else {
            self.busy.set(false);
            return;
        };
        let repo = session.repo.clone();
        let plan = session.plan.clone();
        self.error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || -> Result<_> {
                let mut plan = plan
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let annotation = (!annotation.trim().is_empty()).then_some(annotation.as_str());
                create_prepared(&context, &plan, &name, annotation)?;
                let message = t!("status.createdTag", name = name);
                let refreshed = prepare_tags(
                    &context,
                    &repo.workspace_id,
                    &repo.id,
                    &plan.tip().to_string(),
                )
                .map(|new_plan| {
                    let tags = new_plan.tags().to_vec();
                    *plan = new_plan;
                    tags
                });
                Ok((message, refreshed))
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&session.repo) {
                return;
            }
            match result {
                Ok(Ok((message, Ok(tags)))) => {
                    self.entries.set(tags);
                    self.name.set(String::new());
                    self.annotation.set(String::new());
                    self.notice.set(message.into());
                    on_change();
                }
                Ok(Ok((message, Err(error)))) => {
                    self.session.set(None);
                    let error = crate::locale::error_message(&error);
                    self.notice.set(
                        t!(
                            "repo.tags.deleteDialog.reloadFailed",
                            message = message,
                            error = error
                        )
                        .into(),
                    );
                    on_change();
                }
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_current(self, repo: &RepoRef) -> bool {
        self.repo.with_untracked(|current| {
            current
                .as_ref()
                .is_some_and(|current| same_repo(current, repo))
        })
    }
}

fn sidebar_tags(tags: Option<Vec<TagInfo>>) -> Option<Vec<TagInfo>> {
    tags.map(|mut items| {
        items.sort_by(|left, right| right.name.cmp(&left.name));
        items
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(name: &str) -> TagInfo {
        TagInfo {
            name: name.to_string(),
            sha: "abcdef1234567890".to_string(),
            annotation: None,
            target: None,
        }
    }

    #[test]
    fn sidebar_tags_sorts_by_name_descending() {
        let sorted = sidebar_tags(Some(vec![tag("v1.0.0"), tag("v2.0.0"), tag("v1.5.0")]))
            .expect("tags should be present");
        let names: Vec<&str> = sorted.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, vec!["v2.0.0", "v1.5.0", "v1.0.0"]);
    }

    #[test]
    fn sidebar_tags_preserves_none_and_empty() {
        assert_eq!(sidebar_tags(None), None);
        assert_eq!(sidebar_tags(Some(Vec::new())), Some(Vec::new()));
    }
}
