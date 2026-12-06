use std::sync::{Arc, Mutex};

use gitwave_core::{
    application::desktop_services::{TagInfo, references::head_commit},
    application::{
        AppContext,
        tag_management::{
            TagPlan, create_prepared, delete_prepared, prepare_tag_deletion, prepare_tags,
        },
    },
    domain::{error::Result, workspace::RepoRef},
};
use nsh_base::{SelectValue, Tree, TreeApi, TreeEntry, TreeItem, menu_item, tree};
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
    confirmations: crate::confirmation::Confirmations,
    session: Signal<Option<Session>>,
    entries: Signal<Vec<TagInfo>>,
    confirm_remove: Signal<Option<SharedString>>,
    name: Signal<String>,
    annotation: Signal<String>,
    error: Signal<Option<SharedString>>,
}

#[derive(Clone)]
struct Session {
    repo: RepoRef,
    plan: Arc<Mutex<TagPlan>>,
}

enum Edit {
    Create { name: String, annotation: String },
    Delete(SharedString),
}

impl Tags {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repo: Signal<Option<RepoRef>>,
        commit: Signal<Option<String>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
        confirmations: crate::confirmation::Confirmations,
    ) -> Self {
        let tags = Self {
            owner: Owner::current(),
            context,
            repo,
            commit,
            busy,
            notice,
            confirmations,
            session: signal_with(None, SignalEquals::Never),
            entries: signal_with(Vec::new(), SignalEquals::Never),
            confirm_remove: signal(None),
            name: signal(String::new()),
            annotation: signal(String::new()),
            error: signal(None),
        };
        effect(move || {
            let _ = repo.get();
            tags.session.set(None);
        });
        tags
    }

    pub(crate) fn panel(
        self,
        tags: impl Fn() -> Option<Vec<TagInfo>> + 'static,
        on_locate: impl Fn(String) + Clone + 'static,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let entries = computed(tags);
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
        dynamic(move || {
            self.session
                .get()
                .map(|session| self.editor(session, on_change.clone()))
        })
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
                    self.confirm_remove.set(None);
                    self.name.set(String::new());
                    self.annotation.set(String::new());
                    self.error.set(None);
                    self.session.set(Some(Session {
                        repo,
                        plan: Arc::new(Mutex::new(plan)),
                    }));
                }
                Ok(Err(error)) => self.notice.set(crate::locale::error_message(&error).into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn editor(self, session: Session, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let tip = session
            .plan
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tip()
            .to_string();
        let title = move || t!("commits.tag.managerTitle", sha = &tip[..7]);
        let after_create = on_change.clone();
        let close = move || self.close();
        view()
            .child(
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
                                .max_h(|| {
                                    px((nsh_core::element::window().height.0 - 197.0).max(50.0))
                                })
                                .child(
                                    view()
                                        .gap_3()
                                        .child(self.manager_rows())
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
                                        .child(dynamic(move || {
                                            self.error.get().map(ui::dialog_error)
                                        })),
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
                )),
            )
            .child(dynamic(move || {
                let name = self.confirm_remove.get()?;
                let complete = on_change.clone();
                let dismiss = move || self.confirm_remove.set(None);
                let title = || t!("repo.tags.deleteDialog.title");
                Some(
                    ui::dialog()
                        .role(AccessibilityRole::AlertDialog)
                        .label(title)
                        .on_cancel(dismiss)
                        .child(ui::dialog_body_in_viewport(
                            view()
                                .p_4()
                                .gap_3()
                                .child(ui::dialog_heading(title, dismiss))
                                .child(ui::dialog_description(move || {
                                    t!("repo.tags.deleteDialog.description", name = name)
                                }))
                                .child(ui::dialog_form_actions(
                                    ui::focus_dialog_button(ui::dialog_cancel())
                                        .w(relative(0.3125))
                                        .on_press(dismiss),
                                    ui::dialog_danger()
                                        .child(text(|| t!("common.delete")))
                                        .disabled(self.busy)
                                        .on_press(move || self.delete(complete.clone())),
                                )),
                            480.0,
                            0.9,
                            false,
                        )),
                )
            }))
    }

    fn manager_rows(self) -> impl IntoElement {
        dynamic(move || {
            self.entries.with(|tags| {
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
                                        self.confirm_remove.set(Some(selected.clone().into()))
                                    }),
                            )
                    }))
            })
        })
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.session.set(None);
        }
    }

    fn create(self, on_change: impl Fn() + 'static) {
        let Some(session) = self.session.get_untracked() else {
            return;
        };
        let name = self.name.get_untracked().trim().to_owned();
        if !name.is_empty() && !self.busy.get_untracked() {
            self.busy.set(true);
            self.run(
                session,
                Edit::Create {
                    name,
                    annotation: self.annotation.get_untracked(),
                },
                on_change,
            );
        }
    }

    fn delete(self, on_change: impl Fn() + 'static) {
        let Some((session, name)) = self
            .session
            .get_untracked()
            .zip(self.confirm_remove.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&session.repo) {
            return;
        }
        self.confirm_remove.set(None);
        self.busy.set(true);
        self.run(session, Edit::Delete(name), on_change);
    }

    fn delete_row(self, tag: TagInfo, on_change: impl Fn() + 'static) {
        let Some((context, repo)) = self.context.get_untracked().zip(self.repo.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let name = tag.name.clone();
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
            let plan = match prepared {
                Ok(Ok(plan)) => plan,
                Ok(Err(error)) => {
                    self.notice.set(crate::locale::error_message(&error).into());
                    on_change();
                    return;
                }
                Err(error) => {
                    self.notice.set(error.to_string().into());
                    return;
                }
            };
            let answer = self
                .confirmations
                .alert()
                .title(t!("repo.tags.deleteDialog.title"))
                .description(t!("repo.tags.deleteDialog.description", name = name))
                .detail(t!("commits.header.tag"), name.clone())
                .width(420.0)
                .split_actions(108.0 / 388.0)
                .cancel("cancel", t!("common.cancel"))
                .destructive("delete", t!("common.delete"))
                .show()
                .await;
            if !matches!(answer, Ok(answer) if answer.action == Some("delete"))
                || self.busy.get_untracked()
                || !self.is_current(&repo)
            {
                return;
            }
            self.busy.set(true);
            let result = blocking(move || plan.execute(&context)).await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            let message = match result {
                Ok(Ok(())) => t!("repo.tags.deleteDialog.deleted", name = name).to_string(),
                Ok(Err(error)) => crate::locale::error_message(&error),
                Err(error) => error.to_string(),
            };
            self.notice.set(message.into());
            on_change();
        });
    }

    fn run(self, session: Session, edit: Edit, on_change: impl Fn() + 'static) {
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
                let message = match edit {
                    Edit::Create { name, annotation } => {
                        let annotation =
                            (!annotation.trim().is_empty()).then_some(annotation.as_str());
                        create_prepared(&context, &plan, &name, annotation)?;
                        format!("Created tag {name}")
                    }
                    Edit::Delete(name) => {
                        delete_prepared(&context, &mut plan, name.as_ref())?;
                        format!("Deleted tag {name}")
                    }
                };
                let refreshed = prepare_tags(
                    &context,
                    &repo.workspace_id,
                    &repo.id,
                    &plan.tip().to_string(),
                );
                Ok((message, refreshed))
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&session.repo) {
                return;
            }
            match result {
                Ok(Ok((message, Ok(plan)))) => {
                    self.entries.set(plan.tags().to_vec());
                    self.confirm_remove.set(None);
                    self.name.set(String::new());
                    self.annotation.set(String::new());
                    *session
                        .plan
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = plan;
                    self.notice.set(message.into());
                    on_change();
                }
                Ok(Ok((message, Err(error)))) => {
                    self.session.set(None);
                    self.notice.set(
                        format!(
                            "{message}. Could not reload tags: {}",
                            crate::locale::error_message(&error)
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
        self.repo
            .with_untracked(|current| current.as_ref() == Some(repo))
    }
}
