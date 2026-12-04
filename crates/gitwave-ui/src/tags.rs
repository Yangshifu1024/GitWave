use std::sync::{Arc, Mutex};

use gitwave_core::{
    application::{
        AppContext,
        tag_management::{TagPlan, create_prepared, delete_prepared, prepare_tags},
    },
    domain::{error::Result, workspace::RepoRef},
    infrastructure::git::tag::TagInfo,
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::prelude::*;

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
    selected: Signal<Option<SharedString>>,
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
            selected: signal(None),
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

    pub(crate) fn button(self) -> impl IntoElement {
        crate::chrome::resource_button()
            .child(text(|| nsh_core::t!("repo.tags.title")))
            .disabled(move || self.busy.get() || self.repo.with(Option::is_none))
            .on_press(move || self.open())
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        dynamic(move || {
            self.session
                .get()
                .map(|session| self.editor(session, on_change.clone()))
        })
    }

    fn open(self) {
        let Some((context, repo)) = self.context.get_untracked().zip(self.repo.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let commit = self.commit.get_untracked();
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let target = repo.clone();
            let result = blocking(move || {
                let commit = match commit {
                    Some(commit) => commit,
                    None => gitwave_core::infrastructure::git::git2_adapter::open_local(
                        std::path::Path::new(&target.path),
                    )?
                    .head()?
                    .peel_to_commit()?
                    .id()
                    .to_string(),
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
                    self.selected.set(None);
                    self.confirm_remove.set(None);
                    self.name.set(String::new());
                    self.annotation.set(String::new());
                    self.error.set(None);
                    self.session.set(Some(Session {
                        repo,
                        plan: Arc::new(Mutex::new(plan)),
                    }));
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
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
        let title = move || nsh_core::t!("commits.tag.managerTitle", sha = &tip[..7]);
        let after_create = on_change.clone();
        crate::ui::dialog()
            .label(title.clone())
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(title, move || self.close()))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        crate::ui::dialog_select(
                            || nsh_core::t!("commits.tag.select"),
                            move || self.selected.get(),
                        )
                        .items(move || {
                            self.entries.with(|entries| {
                                entries
                                    .iter()
                                    .map(|tag| SelectItem::new(tag.name.clone(), tag.name.clone()))
                                    .collect::<Vec<_>>()
                            })
                        })
                        .value(move || SelectValue::from(self.selected.get()))
                        .disabled(move || self.busy.get() || self.entries.with(Vec::is_empty))
                        .on_change(move |tag: &Option<SharedString>| {
                            self.confirm_remove.set(None);
                            self.selected.set(tag.clone());
                        }),
                    )
                    .child(dynamic(move || {
                        let selected = self.selected.get()?;
                        self.entries.with(|entries| {
                            entries
                                .iter()
                                .find(|tag| tag.name == selected.as_ref())
                                .and_then(|tag| tag.annotation.clone())
                                .map(text)
                        })
                    }))
                    .child(
                        crate::ui::dialog_danger()
                            .child(text(|| nsh_core::t!("repo.tags.menu.delete")))
                            .disabled(move || {
                                self.busy.get() || self.selected.with(Option::is_none)
                            })
                            .on_press(move || {
                                self.confirm_remove.set(self.selected.get_untracked())
                            }),
                    )
                    .child(dynamic(move || {
                        self.confirm_remove.get().map(|name| {
                            let complete = on_change.clone();
                            crate::ui::confirm(
                                nsh_core::t!("repo.tags.deleteDialog.description", name = name),
                                || nsh_core::t!("repo.tags.menu.delete"),
                                true,
                                move || self.delete(complete.clone()),
                                move || self.confirm_remove.set(None),
                            )
                        })
                    }))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("commits.tag.name"))
                            .placeholder(|| nsh_core::t!("commits.tag.namePlaceholder"))
                            .value(self.name)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.name.set(value.to_owned())),
                    )
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("commits.tag.annotation"))
                            .placeholder(|| nsh_core::t!("commits.tag.annotationPlaceholder"))
                            .value(self.annotation)
                            .multiline(true)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.annotation.set(value.to_owned())),
                    )
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(self.busy)
                                    .on_press(move || self.close()),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("commits.tag.createButton")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.name.with(|name| name.trim().is_empty())
                                    })
                                    .on_press(move || self.create(after_create.clone())),
                            ),
                    ),
                460.0,
            ))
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
                    self.selected.set(None);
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
                    self.notice
                        .set(format!("{message}. Could not reload tags: {error}").into());
                    on_change();
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_current(self, repo: &RepoRef) -> bool {
        self.repo
            .with_untracked(|current| current.as_ref() == Some(repo))
    }
}
