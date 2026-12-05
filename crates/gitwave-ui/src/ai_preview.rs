use std::sync::Arc;

use gitwave_core::{
    application::{
        AppContext,
        use_cases::{
            PaletteIntent, PrDescriptionOutcome,
            ai_preview::{self, AiReply, AiTask, Preview},
        },
    },
    domain::{error::Result, workspace::RepoRef},
    infrastructure::{
        ai::sanitize_ai_language, desktop_runtime, persistence::AppSettingsRepository,
    },
};
use nsh_core::{element::scroll, prelude::*, t};

pub(crate) const REPLY_LANGUAGE_KEY: &str = "gitwave.aiLanguage";

#[derive(Clone, Copy)]
pub(crate) struct AiPreview {
    owner: Owner,
    selection: Signal<Option<RepoRef>>,
    stage: Signal<Option<Stage>>,
    visible: Memo<bool>,
    request: Signal<u64>,
}

#[derive(Clone)]
enum Stage {
    Preparing,
    Reviewing(Arc<Reviewed>),
    Sending,
    Reply(String),
    PullRequest(PrDescriptionOutcome),
    Intent(PaletteIntent),
    Failed(String),
}

struct Reviewed {
    context: AppContext,
    repository: RepoRef,
    task: AiTask,
    language: Option<String>,
    preview: Preview,
}

impl Drop for Reviewed {
    fn drop(&mut self) {
        ai_preview::discard(&self.context, self.preview.id);
    }
}

impl AiPreview {
    pub(crate) fn new(selection: Signal<Option<RepoRef>>) -> Self {
        let stage = signal_with(None, SignalEquals::Never);
        Self {
            owner: Owner::current(),
            selection,
            stage,
            visible: computed(move || stage.with(Option::is_some)),
            request: signal(0),
        }
    }

    pub(crate) fn active(self) -> bool {
        self.visible.get()
    }

    pub(crate) fn reply(self) -> Option<String> {
        self.stage.with(|stage| match stage {
            Some(Stage::Reply(reply)) => Some(reply.clone()),
            _ => None,
        })
    }

    pub(crate) fn pr_reply(self) -> Option<PrDescriptionOutcome> {
        self.stage.with(|stage| match stage {
            Some(Stage::PullRequest(reply)) => Some(reply.clone()),
            _ => None,
        })
    }

    pub(crate) fn failure(self) -> Option<String> {
        self.stage.with(|stage| match stage {
            Some(Stage::Failed(error)) => Some(error.clone()),
            _ => None,
        })
    }

    pub(crate) fn intent(self) -> Option<PaletteIntent> {
        self.stage.with(|stage| match stage {
            Some(Stage::Intent(intent)) => Some(intent.clone()),
            _ => None,
        })
    }

    pub(crate) fn close(self) {
        self.request.update(|value| *value = value.wrapping_add(1));
        self.stage.set(None);
    }

    pub(crate) fn open(self, context: AppContext, repo: RepoRef, task: AiTask) {
        self.prepare(context, repo, task, false);
    }

    pub(crate) fn explain(self, context: AppContext, repo: RepoRef, task: AiTask) {
        self.prepare(context, repo, task, true);
    }

    fn prepare(self, context: AppContext, repo: RepoRef, task: AiTask, direct: bool) {
        self.close();
        let request = self.request.get_untracked();
        self.stage.set(Some(Stage::Preparing));
        crate::ui::spawn_for(self.owner, async move {
            let target = repo.clone();
            let result = blocking(move || prepare(context, repo, task)).await;
            if self.is_current(request, &target) {
                self.stage.set(Some(match result {
                    Ok(Ok(reviewed)) => Stage::Reviewing(Arc::new(reviewed)),
                    Ok(Err(error)) => Stage::Failed(error.to_string()),
                    Err(error) => Stage::Failed(error.to_string()),
                }));
                if direct {
                    self.send();
                }
            }
        });
    }

    fn is_current(self, request: u64, target: &RepoRef) -> bool {
        request == self.request.get_untracked()
            && self
                .selection
                .with_untracked(|selection| selection.as_ref() == Some(target))
    }

    fn send(self) {
        let Some(Stage::Reviewing(reviewed)) = self.stage.get_untracked() else {
            return;
        };
        let request = self.request.get_untracked();
        let target = reviewed.repository.clone();
        if !self.is_current(request, &target) {
            self.close();
            return;
        }
        let runtime = match desktop_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.stage.set(Some(Stage::Failed(error.to_string())));
                return;
            }
        };
        self.stage.set(Some(Stage::Sending));
        let task = runtime.spawn(async move {
            ai_preview::send_preview(
                &reviewed.context,
                &reviewed.repository.workspace_id,
                &reviewed.task,
                reviewed.language.clone(),
                reviewed.preview.id,
            )
            .await
        });
        crate::ui::spawn_for(self.owner, async move {
            let result = task.await;
            if self.is_current(request, &target) {
                self.stage.set(Some(match result {
                    Ok(Ok(AiReply::Text(text))) => Stage::Reply(text),
                    Ok(Ok(AiReply::Generation(reply))) => Stage::Reply(reply.text),
                    Ok(Ok(AiReply::Pr(reply))) => Stage::PullRequest(reply),
                    Ok(Ok(AiReply::Intent(intent))) => Stage::Intent(intent),
                    Ok(Err(error)) => Stage::Failed(error.to_string()),
                    Err(error) => Stage::Failed(error.to_string()),
                }));
            }
        });
    }

    pub(crate) fn panel(self) -> impl IntoElement {
        self.render_panel(false, None::<fn()>)
    }

    pub(crate) fn prompt_dialog_panel(self) -> impl IntoElement {
        self.render_panel(true, None::<fn()>)
    }

    pub(crate) fn commit_explanation_panel(
        self,
        regenerate: impl Fn() + 'static,
    ) -> impl IntoElement {
        self.render_panel(true, Some(regenerate))
    }

    fn render_panel(
        self,
        dialog_layout: bool,
        regenerate: Option<impl Fn() + 'static>,
    ) -> impl IntoElement {
        let explains_commit = regenerate.is_some();
        view()
            .gap_3()
            .child(
                explains_commit
                    .then(|| crate::ui::dialog_description(|| t!("commits.explain.description"))),
            )
            .child(dynamic(move || {
                self.stage.get().map(|stage| match stage {
                    Stage::Preparing => text(|| t!("ai.preview.loading")).into_element(),
                    Stage::Reviewing(reviewed) if dialog_layout => {
                        dialog_prompt_messages(&reviewed.preview).into_element()
                    }
                    Stage::Reviewing(reviewed) => prompt_messages(&reviewed.preview).into_element(),
                    Stage::Sending => text(|| t!("ai.preview.sending")).into_element(),
                    Stage::Reply(reply) if explains_commit => {
                        dialog_message(t!("commits.header.explain"), reply).into_element()
                    }
                    Stage::Reply(reply) => scroll()
                        .max_h(px(420.0))
                        .child(text(reply).select_text())
                        .into_element(),
                    Stage::PullRequest(reply) => scroll()
                        .max_h(px(420.0))
                        .child(
                            view()
                                .gap_2()
                                .child(text(reply.title).select_text())
                                .child(text(reply.body).select_text()),
                        )
                        .into_element(),
                    Stage::Intent(intent) => palette_intent(intent).into_element(),
                    Stage::Failed(error) => crate::ui::dialog_error(error).into_element(),
                })
            }))
            .child(
                crate::ui::dialog_actions()
                    .child((!explains_commit).then(|| {
                        let label = if dialog_layout {
                            "common.cancel"
                        } else {
                            "ai.preview.back"
                        };
                        crate::ui::dialog_secondary()
                            .child(text(move || t!(label)))
                            .on_press(move || self.close())
                    }))
                    .child(regenerate.map(|regenerate| {
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("commits.action.regenerate")))
                            .disabled(move || {
                                self.stage.with(|stage| {
                                    matches!(stage, Some(Stage::Preparing | Stage::Sending))
                                })
                            })
                            .on_press(regenerate)
                    }))
                    .child(dynamic(move || {
                        self.reply().map(|reply| {
                            crate::ui::dialog_secondary()
                                .child(text(|| t!("commits.action.copy")))
                                .on_press(move || {
                                    drop(nsh_core::element::set_clipboard(reply.clone()));
                                })
                        })
                    }))
                    .child(dynamic(move || {
                        self.stage
                            .with(|stage| matches!(stage, Some(Stage::Reviewing(_))))
                            .then(|| {
                                crate::ui::dialog_primary()
                                    .child(text(|| t!("ai.preview.send")))
                                    .on_press(move || self.send())
                            })
                    }))
                    .child(
                        explains_commit
                            .then(|| crate::ui::dialog_cancel().on_press(move || self.close())),
                    ),
            )
    }
}

fn palette_intent(intent: PaletteIntent) -> impl IntoElement {
    let key = format!("palette.action.{}", intent.action);
    scroll().max_h(px(380.0)).child(
        view()
            .gap_2()
            .child(text(move || t!(&key)))
            .child((!intent.explanation.is_empty()).then(|| text(intent.explanation)))
            .children(
                ["sha", "name", "from", "message"]
                    .into_iter()
                    .filter_map(|field| {
                        let value = intent.params.get(field)?.as_str()?;
                        (!value.trim().is_empty())
                            .then(|| text(format!("{field} = {value}")).select_text())
                    }),
            )
            .child(
                intent
                    .requires_confirm
                    .then(|| text(|| t!("palette.runAction"))),
            ),
    )
}

fn prepare(context: AppContext, repository: RepoRef, task: AiTask) -> Result<Reviewed> {
    let stored = context
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(REPLY_LANGUAGE_KEY)?
        .and_then(|json| serde_json::from_str::<String>(&json).ok());
    let language = Some(
        sanitize_ai_language(stored.as_deref())
            .unwrap_or("en")
            .to_owned(),
    );
    let preview = ai_preview::preview(
        &context,
        &repository.workspace_id,
        &task,
        language.clone(),
        Some(&repository.id),
    )?;
    Ok(Reviewed {
        context,
        repository,
        task,
        language,
        preview,
    })
}

fn prompt_messages(preview: &Preview) -> impl IntoElement {
    let counts = preview.prompt.counts.clone();
    view()
        .gap_2()
        .child(text(|| t!("ai.preview.description")))
        .child(text(move || {
            t!(
                "ai.preview.counts",
                emails = counts.emails,
                phones = counts.phones,
                secret_lines = counts.secret_lines
            )
        }))
        .child(
            scroll().max_h(px(360.0)).child(
                view()
                    .gap_2()
                    .child(text(|| t!("ai.preview.system")))
                    .child(text(preview.prompt.system.clone()).select_text())
                    .child(text(|| t!("ai.preview.user")))
                    .child(text(preview.prompt.user.clone()).select_text()),
            ),
        )
}

fn dialog_prompt_messages(preview: &Preview) -> impl IntoElement {
    let counts = preview.prompt.counts.clone();
    view()
        .gap_2()
        .child(crate::ui::dialog_description(|| {
            t!("ai.preview.description")
        }))
        .child(crate::ui::dialog_label(move || {
            t!(
                "ai.preview.counts",
                emails = counts.emails,
                phones = counts.phones,
                secret_lines = counts.secret_lines
            )
        }))
        .child(
            scroll()
                .max_h(move || px(nsh_core::element::window().height.0 * 0.52))
                .child(
                    view()
                        .gap_2()
                        .child(dialog_message(
                            t!("ai.preview.system"),
                            preview.prompt.system.clone(),
                        ))
                        .child(dialog_message(
                            t!("ai.preview.user"),
                            preview.prompt.user.clone(),
                        )),
                ),
        )
}

fn dialog_message(label: String, message: String) -> impl IntoElement {
    view().gap_1().child(crate::ui::dialog_label(label)).child(
        scroll()
            .max_h(px(160.0))
            .app_class("rounded-[6px] bg-background p-2")
            .child(text(message).select_text().app_class("text-xs leading-4")),
    )
}
