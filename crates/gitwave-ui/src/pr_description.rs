use std::sync::Arc;

use gitwave_core::{
    application::{AppContext, use_cases::ai_preview::AiTask},
    domain::workspace::RepoRef,
    infrastructure::github_pr::{self, Target},
};
use nsh_core::{element::set_clipboard, prelude::*, t};

use crate::ai_preview::AiPreview;

#[derive(Clone, Copy)]
pub(crate) struct PrDescription {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    target: Signal<Option<RepoRef>>,
    request: Signal<u64>,
    ai: AiPreview,
    accept_when_empty: Signal<bool>,
    title: Signal<String>,
    body: Signal<String>,
    base: Signal<String>,
    reviewed: Signal<Option<Arc<Target>>>,
    published: Signal<Option<String>>,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
}

impl PrDescription {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            context,
            repository,
            target: signal(None),
            request: signal(0),
            ai: AiPreview::new(repository),
            accept_when_empty: signal(false),
            title: signal(String::new()),
            body: signal(String::new()),
            base: signal(String::new()),
            reviewed: signal(None),
            published: signal(None),
            busy: signal(false),
            error: signal(None),
        };
        effect(move || {
            let repo = repository.get();
            if state
                .target
                .with_untracked(|target| target.is_some() && *target != repo)
            {
                state.reset();
            }
        });
        effect(move || {
            if !state.accept_when_empty.get() {
                return;
            }
            if let Some(suggestion) = state.ai.pr_reply() {
                state.accept_when_empty.set(false);
                if state.title.with_untracked(|title| title.trim().is_empty())
                    && state.body.with_untracked(|body| body.trim().is_empty())
                    && state.reviewed.with_untracked(Option::is_none)
                {
                    state.title.set(suggestion.title);
                    state.body.set(suggestion.body);
                    state.ai.close();
                }
            } else if let Some(error) = state.ai.failure() {
                state.accept_when_empty.set(false);
                state.error.set(Some(error));
                state.ai.close();
            }
        });
        state
    }

    pub(crate) fn open(self, direct: bool) {
        let (Some(context), Some(repo)) = (
            self.context.get_untracked(),
            self.repository.get_untracked(),
        ) else {
            return;
        };
        if self.target.with_untracked(Option::is_some) {
            return;
        }
        self.reset();
        self.target.set(Some(repo.clone()));
        self.generate(context, repo, direct);
    }

    fn generate(self, context: AppContext, repo: RepoRef, direct: bool) {
        if self.busy.get_untracked() || self.published.with_untracked(Option::is_some) {
            return;
        }
        self.error.set(None);
        self.accept_when_empty.set(direct);
        let task = AiTask::Pr { base: None };
        if direct {
            self.ai.explain(context, repo, task);
        } else {
            self.ai.open(context, repo, task);
        }
    }

    fn reset(self) {
        self.request
            .update(|request| *request = request.wrapping_add(1));
        self.accept_when_empty.set(false);
        self.ai.close();
        self.target.set(None);
        self.title.set(String::new());
        self.body.set(String::new());
        self.base.set(String::new());
        self.reviewed.set(None);
        self.published.set(None);
        self.busy.set(false);
        self.error.set(None);
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.reset();
        }
    }

    fn current(self, request: u64, repo: &RepoRef) -> bool {
        request == self.request.get_untracked()
            && self
                .target
                .with_untracked(|target| target.as_ref() == Some(repo))
    }

    fn review(self) {
        let (Some(context), Some(repo)) =
            (self.context.get_untracked(), self.target.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked()
            || self.ai.active()
            || self.published.with_untracked(Option::is_some)
        {
            return;
        }
        let request = self.request.get_untracked();
        let path = repo.path.clone();
        self.reviewed.set(None);
        self.error.set(None);
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || github_pr::target(&context.open_repo(&path)?)).await;
            if !self.current(request, &repo) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(target)) => {
                    self.base.set(target.base.clone());
                    self.reviewed.set(Some(Arc::new(target)));
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string())),
                Err(error) => self.error.set(Some(error.to_string())),
            }
        });
    }

    fn can_publish(self) -> bool {
        !self.busy.get()
            && !self.ai.active()
            && self.published.with(Option::is_none)
            && self.title.with(|title| !title.trim().is_empty())
            && self.reviewed.with(|target| {
                target.as_ref().is_some_and(|target| {
                    self.base
                        .with(|base| !base.trim().is_empty() && base.trim() != target.head)
                })
            })
    }

    fn publish(self) {
        if !self.can_publish() {
            return;
        }
        let (Some(context), Some(repo), Some(reviewed)) = (
            self.context.get_untracked(),
            self.target.get_untracked(),
            self.reviewed.get_untracked(),
        ) else {
            return;
        };
        let request = self.request.get_untracked();
        let path = repo.path.clone();
        let title = self.title.get_untracked();
        let body = self.body.get_untracked();
        let base = self.base.get_untracked();
        self.error.set(None);
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                github_pr::create(
                    &context.open_repo(&path)?,
                    &reviewed,
                    base.trim(),
                    title.trim(),
                    &body,
                )
            })
            .await;
            if !self.current(request, &repo) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(url)) => self.published.set(Some(url)),
                Ok(Err(error)) => self.error.set(Some(error.to_string())),
                Err(error) => self.error.set(Some(error.to_string())),
            }
        });
    }

    pub(crate) fn dialog(self) -> impl IntoElement {
        dynamic(move || {
            self.target.with(Option::is_some).then(|| {
                crate::ui::dialog()
                    .label(|| t!("commits.pr.title"))
                    .on_cancel(move || self.close())
                    .child(crate::ui::dialog_body(
                        view()
                            .p_4()
                            .gap_3()
                            .child(crate::ui::dialog_heading(
                                || t!("commits.pr.title"),
                                move || self.close(),
                            ))
                            .child(dynamic(move || {
                                if self.ai.active() && !self.accept_when_empty.get() {
                                    view()
                                        .gap_2()
                                        .child(self.ai.panel())
                                        .child(dynamic(move || {
                                            self.ai.pr_reply().map(|reply| {
                                                crate::ui::dialog_primary()
                                                    .child(text(|| t!("commits.pr.useGenerated")))
                                                    .on_press(move || {
                                                        self.title.set(reply.title.clone());
                                                        self.body.set(reply.body.clone());
                                                        self.ai.close();
                                                    })
                                            })
                                        }))
                                        .into_element()
                                } else {
                                    self.draft().into_element()
                                }
                            })),
                        650.0,
                    ))
            })
        })
    }

    fn draft(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(crate::ui::dialog_label(|| t!("commits.pr.description")))
            .child(dynamic(move || {
                self.accept_when_empty
                    .get()
                    .then(|| text(|| t!("commits.pr.generating")))
            }))
            .child(crate::ui::dialog_label(|| t!("commits.pr.titleLabel")))
            .child(
                crate::ui::dialog_input()
                    .label(|| t!("commits.pr.titleLabel"))
                    .value(self.title)
                    .readonly(move || self.busy.get() || self.published.with(Option::is_some))
                    .on_change(move |value: &str| self.title.set(value.to_owned())),
            )
            .child(crate::ui::dialog_label(|| {
                t!("commits.pr.descriptionMarkdown")
            }))
            .child(
                crate::ui::dialog_input()
                    .label(|| t!("commits.pr.descriptionLabel"))
                    .multiline(true)
                    .h(px(178.0))
                    .value(self.body)
                    .readonly(move || self.busy.get() || self.published.with(Option::is_some))
                    .on_change(move |value: &str| self.body.set(value.to_owned())),
            )
            .child(dynamic(move || {
                self.error.get().map(crate::ui::dialog_error)
            }))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("commits.action.copyTitle")))
                            .disabled(move || self.title.with(|title| title.trim().is_empty()))
                            .on_press(move || drop(set_clipboard(self.title.get_untracked()))),
                    )
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("commits.action.copyDescription")))
                            .disabled(move || self.body.with(|body| body.trim().is_empty()))
                            .on_press(move || drop(set_clipboard(self.body.get_untracked()))),
                    )
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("commits.action.copyAll")))
                            .disabled(move || {
                                self.title.with(|title| title.trim().is_empty())
                                    && self.body.with(|body| body.trim().is_empty())
                            })
                            .on_press(move || {
                                drop(set_clipboard(
                                    format!(
                                        "{}\n\n{}",
                                        self.title.get_untracked(),
                                        self.body.get_untracked()
                                    )
                                    .trim(),
                                ))
                            }),
                    ),
            )
            .child(dynamic(move || {
                self.reviewed.get().map(|target| {
                    let oid = target.oid.chars().take(7).collect::<String>();
                    let label = move || {
                        t!(
                            "commits.pr.target",
                            repository = &target.repository,
                            head = &target.head,
                            oid = &oid
                        )
                    };
                    view()
                        .gap_1()
                        .child(text(label))
                        .child(text(|| t!("commits.pr.base")))
                        .child(
                            crate::ui::dialog_input()
                                .label(|| t!("commits.pr.base"))
                                .value(self.base)
                                .readonly(move || {
                                    self.busy.get() || self.published.with(Option::is_some)
                                })
                                .on_change(move |value: &str| self.base.set(value.to_owned())),
                        )
                        .child(
                            crate::ui::dialog_primary()
                                .child(text(|| t!("commits.pr.publish")))
                                .disabled(move || !self.can_publish())
                                .on_press(move || self.publish()),
                        )
                })
            }))
            .child(dynamic(move || {
                self.published.get().map(|url| text(url).select_text())
            }))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(
                        crate::ui::dialog_primary()
                            .child(text(|| t!("commits.pr.review")))
                            .disabled(move || {
                                self.busy.get()
                                    || self.ai.active()
                                    || self.published.with(Option::is_some)
                            })
                            .on_press(move || self.review()),
                    )
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("common.close")))
                            .disabled(self.busy)
                            .on_press(move || self.close()),
                    ),
            )
    }
}
