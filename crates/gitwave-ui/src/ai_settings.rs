use gitwave_core::{
    application::{
        AppContext,
        ai_settings::{
            GlobalAiSettings, apply_base_url, apply_failover, apply_provider, clear_global_key,
            get_global_settings, key_provider, key_to_store, provider_choice, save_global_settings,
            save_workspace_preferences,
        },
        get_workspace, probe_ollama,
    },
    domain::{
        error::{AppError, Result},
        error_codes::usecases::AI_SETTINGS_CHANGED,
        workspace::Workspace,
    },
    infrastructure::desktop_runtime,
};
use nsh_base::{SelectItem, SelectValue, button};
use nsh_core::{
    element::{input, scroll},
    prelude::*,
    t,
};

const TEMPLATE_KEYS: [&str; 5] = [
    "ai.templates.commitLabel",
    "ai.templates.conflictLabel",
    "ai.templates.prLabel",
    "ai.templates.reflogLabel",
    "ai.templates.healthLabel",
];
const FIELD_CLASS: &str = "h-8 rounded-md border border-input bg-background px-2 focus:border-ring";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Provider,
    Templates,
    Fallback,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct ProviderDraft {
    provider: Option<SharedString>,
    model: String,
    base: String,
    fallback: Vec<FallbackDraft>,
    workspace: Option<WorkspaceDraft>,
    migration_source: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct WorkspaceDraft {
    id: String,
    name: String,
    offline: bool,
    templates: [String; 5],
}

impl From<Workspace> for WorkspaceDraft {
    fn from(workspace: Workspace) -> Self {
        let settings = workspace.settings;
        Self {
            id: workspace.id,
            name: workspace.name,
            offline: settings.ai_offline,
            templates: [
                settings.prompt_templates.commit,
                settings.prompt_templates.conflict,
                settings.prompt_templates.pr,
                settings.prompt_templates.reflog,
                settings.prompt_templates.health,
            ]
            .map(Option::unwrap_or_default),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct FallbackDraft {
    id: u64,
    provider: SharedString,
    model: String,
    base: String,
}

impl ProviderDraft {
    fn new(settings: GlobalAiSettings, workspace: Option<WorkspaceDraft>) -> Self {
        Self {
            provider: provider_choice(settings.ai_provider.as_deref()).map(Into::into),
            model: settings.ai_model.unwrap_or_default(),
            base: settings.ai_base_url.unwrap_or_default(),
            workspace,
            migration_source: settings.migration_source,
            fallback: settings
                .ai_failover
                .into_iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    Some(FallbackDraft {
                        id: index as u64,
                        provider: provider_choice(Some(&item.provider))?.into(),
                        model: item.model.unwrap_or_default(),
                        base: item.base_url.unwrap_or_default(),
                    })
                })
                .collect(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AiSettings {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    notice: Signal<SharedString>,
    workspace: Signal<Option<SharedString>>,
    opened: Signal<bool>,
    saved_settings: Signal<Option<GlobalAiSettings>>,
    draft: Signal<Option<ProviderDraft>>,
    key: Signal<String>,
    has_key: Signal<bool>,
    busy: Signal<bool>,
    error: Signal<Option<SharedString>>,
    session: Signal<u64>,
    key_request: Signal<u64>,
    page: Signal<Page>,
    models: Signal<Option<Vec<String>>>,
}

impl AiSettings {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        workspace: Signal<Option<SharedString>>,
        notice: Signal<SharedString>,
    ) -> Self {
        Self {
            owner: Owner::current(),
            context,
            notice,
            workspace,
            opened: signal(false),
            saved_settings: signal(None),
            draft: signal(None),
            key: signal(String::new()),
            has_key: signal(false),
            busy: signal(false),
            error: signal(None),
            session: signal(0),
            key_request: signal(0),
            page: signal(Page::Provider),
            models: signal(None),
        }
    }

    pub(crate) fn open(self) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.opened.get_untracked() {
            return;
        }
        self.reset();
        let session = self.session.get_untracked();
        let workspace = self.workspace.get_untracked();
        self.opened.set(true);
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || -> Result<(ProviderDraft, GlobalAiSettings)> {
                let settings = get_global_settings(&context)?;
                let workspace = workspace
                    .and_then(|id| get_workspace(&context, id.to_string()).ok())
                    .map(WorkspaceDraft::from);
                Ok((ProviderDraft::new(settings.clone(), workspace), settings))
            })
            .await;
            if !self.is_session(session) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok((draft, settings))) => {
                    self.saved_settings.set(Some(settings));
                    self.draft.set(Some(draft));
                    self.query_key();
                }
                Ok(Err(error)) => self.report_error(error),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_session(self, session: u64) -> bool {
        session == self.session.get_untracked() && self.opened.get_untracked()
    }

    fn report_error(self, error: AppError) {
        let message = if error.code() == AI_SETTINGS_CHANGED {
            t!("errors.usecases.ai.settings_changed")
        } else {
            error.to_string()
        };
        self.error.set(Some(message.into()));
    }

    fn reset(self) {
        self.opened.set(false);
        self.saved_settings.set(None);
        self.draft.set(None);
        self.key.set(String::new());
        self.has_key.set(false);
        self.error.set(None);
        self.busy.set(false);
        self.page.set(Page::Provider);
        self.models.set(None);
        self.session
            .update(|session| *session = session.wrapping_add(1));
        self.key_request
            .update(|request| *request = request.wrapping_add(1));
    }

    pub(crate) fn close(self) {
        if !self.busy.get_untracked() {
            self.reset();
        }
    }

    fn query_key(self) {
        self.has_key.set(false);
        self.key_request
            .update(|request| *request = request.wrapping_add(1));
        let request = self.key_request.get_untracked();
        let session = self.session.get_untracked();
        let (Some(context), Some(provider)) = (
            self.context.get_untracked(),
            self.draft
                .with_untracked(|draft| key_provider(draft.as_ref()?.provider.as_deref())),
        ) else {
            return;
        };
        crate::ui::spawn_for(self.owner, async move {
            let result =
                blocking(move || get_global_settings(&context)?.has_key(&context, provider)).await;
            if request == self.key_request.get_untracked()
                && self.is_session(session)
                && let Ok(Ok(has_key)) = result
            {
                self.has_key.set(has_key);
            }
        });
    }

    fn update(self, update: impl FnOnce(&mut ProviderDraft)) {
        self.draft.update(|draft| {
            if let Some(draft) = draft {
                update(draft);
            }
        });
    }

    fn unavailable(self) -> bool {
        self.busy.get() || self.draft.with(Option::is_none)
    }

    fn save(self) {
        let (Some(context), Some(draft), Some(loaded)) = (
            self.context.get_untracked(),
            self.draft.get_untracked(),
            self.saved_settings.get_untracked(),
        ) else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let workspace_page = self.page.get_untracked() == Page::Templates;
        if workspace_page && !self.editing_workspace_untracked(&draft) {
            return;
        }
        let key = self
            .key
            .with_untracked(|raw| key_to_store(draft.provider.as_deref(), raw));
        let session = self.session.get_untracked();
        self.error.set(None);
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(
                move || -> Result<(ProviderDraft, Option<GlobalAiSettings>)> {
                    if workspace_page {
                        if let Some(workspace) = &draft.workspace {
                            save_workspace_preferences(
                                &context,
                                &workspace.id,
                                workspace.offline,
                                workspace.templates.each_ref().map(String::as_str),
                            )?;
                        }
                        return Ok((draft, None));
                    }

                    let mut settings = GlobalAiSettings::default();
                    apply_provider(&mut settings, draft.provider.as_deref(), &draft.model);
                    apply_base_url(&mut settings, &draft.base);
                    let fallback = draft
                        .fallback
                        .iter()
                        .map(|row| {
                            (
                                row.provider.as_ref(),
                                row.model.as_str(),
                                Some(row.base.as_str()),
                            )
                        })
                        .collect::<Vec<_>>();
                    apply_failover(&mut settings, &fallback);
                    let key = key
                        .as_ref()
                        .map(|(provider, key)| (*provider, key.as_str()));
                    let settings = save_global_settings(&context, &loaded, settings, key)?;
                    Ok((
                        ProviderDraft::new(settings.clone(), draft.workspace),
                        Some(settings),
                    ))
                },
            )
            .await;
            if !self.is_session(session) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok((draft, settings))) => {
                    self.draft.set(Some(draft));
                    if let Some(settings) = settings {
                        self.saved_settings.set(Some(settings));
                        self.key.set(String::new());
                        self.query_key();
                    }
                    self.notice.set(
                        (if workspace_page {
                            t!("ai.workspaceSaved")
                        } else {
                            t!("ai.saved")
                        })
                        .into(),
                    );
                }
                Ok(Err(error)) => self.report_error(error),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn editing_workspace_untracked(self, draft: &ProviderDraft) -> bool {
        self.workspace.with_untracked(|active| {
            draft
                .workspace
                .as_ref()
                .is_some_and(|draft| active.as_deref() == Some(draft.id.as_str()))
        })
    }

    fn can_edit_workspace(self) -> bool {
        let active = self.workspace.get();
        self.draft.with(|draft| {
            draft
                .as_ref()
                .and_then(|draft| draft.workspace.as_ref())
                .is_some_and(|workspace| active.as_deref() == Some(workspace.id.as_str()))
        })
    }

    fn clear_key(self) {
        let (Some(context), Some(loaded), Some(provider)) = (
            self.context.get_untracked(),
            self.saved_settings.get_untracked(),
            self.draft
                .with_untracked(|draft| key_provider(draft.as_ref()?.provider.as_deref())),
        ) else {
            return;
        };
        if self.busy.get_untracked() || !self.has_key.get_untracked() {
            return;
        }
        let session = self.session.get_untracked();
        self.busy.set(true);
        self.error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || clear_global_key(&context, &loaded, provider)).await;
            if !self.is_session(session) {
                return;
            }
            self.busy.set(false);
            self.query_key();
            match result {
                Ok(Ok((settings, cleanup))) => {
                    self.saved_settings.set(Some(settings));
                    self.key.set(String::new());
                    if let Some(error) = cleanup {
                        self.report_error(error);
                    } else {
                        self.notice.set(t!("ai.apiKeyCleared").into());
                    }
                }
                Ok(Err(error)) => self.report_error(error),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    pub(crate) fn busy(self) -> bool {
        self.busy.get()
    }

    pub(crate) fn panel(self) -> impl IntoElement {
        view()
            .gap_3()
            .child(text(|| t!("ai.description")))
            .child(dynamic(move || {
                let name = self
                    .draft
                    .with(|draft| draft.as_ref()?.migration_source.clone())?;
                Some(text(move || t!("ai.migrationSource", name = &name)))
            }))
            .child(
                view()
                    .flex_row()
                    .gap_1()
                    .app_class("rounded-md border border-border bg-popover p-0.5 self-start")
                    .children([
                        (Page::Provider, "ai.provider.label"),
                        (Page::Fallback, "ai.fallback.label"),
                        (Page::Templates, "ai.workspaceSettings"),
                    ].into_iter().map(move |(page, label)| {
                        button()
                            .app_class("h-7 flex-row items-center justify-center rounded-sm px-3 hover:bg-background selected:bg-sidebar-selection focus-visible:border-ring disabled:opacity-40")
                            .selected(move || self.page.get() == page)
                            .child(text(move || t!(label)))
                            .disabled(move || self.unavailable() || (page == Page::Templates && !self.can_edit_workspace()))
                            .on_press(move || self.page.set(page))
                    })),
            )
            .child(dynamic(move || match self.page.get() {
                Page::Provider => self.provider_fields().into_element(),
                Page::Templates => self.template_fields().into_element(),
                Page::Fallback => self.fallback_fields().into_element(),
            }))
            .child(dynamic(move || self.error.get().map(text)))
            .child(dynamic(move || {
                (self.page.get() != Page::Provider || self.has_provider() || self.saved_settings.with(|settings| settings.as_ref().is_some_and(|settings| settings.ai_provider.is_some())))
                    .then(|| view().flex_row().child(
                    crate::chrome::panel_action()
                        .child(text(|| t!("ai.actions.save")))
                        .disabled(move || {
                            self.unavailable()
                                || (self.page.get() == Page::Templates
                                    && !self.can_edit_workspace())
                        })
                        .on_press(move || self.save()),
                ))
            }))
    }

    fn has_provider(self) -> bool {
        self.draft
            .with(|draft| draft.as_ref().is_some_and(|draft| draft.provider.is_some()))
    }

    fn provider_fields(self) -> impl IntoElement {
        view()
            .gap_3()
            .child(
                crate::ui::select("Provider", move || {
                    self.draft.with(|draft| {
                        draft
                            .as_ref()
                            .map(|draft| provider_label(draft.provider.as_deref()).into())
                    })
                })
                .accessibility_label(|| Some(t!("ai.provider.label").into()))
                .items(|| {
                    ["none", "openai", "anthropic", "ollama"]
                        .map(|provider| SelectItem::new(provider, provider_label(Some(provider))))
                        .to_vec()
                })
                .value(move || {
                    SelectValue::from(self.draft.with(|draft| {
                        draft
                            .as_ref()
                            .map(|draft| draft.provider.clone().unwrap_or_else(|| "none".into()))
                    }))
                })
                .disabled(move || self.unavailable())
                .on_change(move |provider: &Option<SharedString>| {
                    self.key.set(String::new());
                    self.models.set(None);
                    self.update(|draft| {
                        let choice = provider
                            .as_deref()
                            .and_then(|provider| provider_choice(Some(provider)))
                            .map(Into::into);
                        if draft.provider != choice {
                            draft.model.clear();
                            draft.base.clear();
                            draft.provider = choice;
                        }
                    });
                    self.query_key();
                }),
            )
            .child(dynamic(move || {
                self.has_provider().then(|| self.provider_details())
            }))
    }

    fn provider_details(self) -> impl IntoElement {
        view()
            .gap_3()
            .child(
                view()
                    .gap_1()
                    .child(text(|| t!("ai.modelPlaceholder")))
                    .child(
                        input()
                            .app_class(FIELD_CLASS)
                            .label(|| t!("ai.modelPlaceholder"))
                            .placeholder(|| t!("ai.defaultModel"))
                            .value(move || {
                                self.draft.with(|draft| {
                                    draft
                                        .as_ref()
                                        .map(|draft| draft.model.clone())
                                        .unwrap_or_default()
                                })
                            })
                            .readonly(move || self.unavailable())
                            .on_change(move |raw: &str| {
                                self.update(|draft| draft.model = raw.to_owned())
                            }),
                    ),
            )
            .child(
                view()
                    .gap_1()
                    .child(text(|| t!("ai.baseUrlPlaceholder")))
                    .child(
                        input()
                            .app_class(FIELD_CLASS)
                            .label(|| t!("ai.baseUrlPlaceholder"))
                            .placeholder(|| t!("ai.defaultEndpoint"))
                            .value(move || {
                                self.draft.with(|draft| {
                                    draft
                                        .as_ref()
                                        .map(|draft| draft.base.clone())
                                        .unwrap_or_default()
                                })
                            })
                            .readonly(move || self.unavailable())
                            .on_change(move |raw: &str| {
                                self.models.set(None);
                                self.update(|draft| draft.base = raw.to_owned());
                            }),
                    ),
            )
            .child(dynamic(move || {
                self.draft
                    .with(|draft| {
                        draft.as_ref().and_then(|draft| draft.provider.as_deref()) == Some("ollama")
                    })
                    .then(|| self.ollama_controls())
            }))
            .child(dynamic(move || {
                self.draft
                    .with(|draft| key_provider(draft.as_ref()?.provider.as_deref()))
                    .map(|_| self.key_fields())
            }))
    }

    fn ollama_controls(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(
                crate::chrome::panel_action()
                    .child(text(|| t!("ai.detectOllama")))
                    .disabled(move || self.unavailable())
                    .on_press(move || self.detect_models()),
            )
            .child(dynamic(move || {
                self.models.get().map(|models| {
                    if models.is_empty() {
                        text(|| t!("ai.ollamaNoModels")).into_element()
                    } else {
                        let count = models.len();
                        view()
                            .gap_1()
                            .child(text(move || t!("ai.ollamaFound", num = count)))
                            .child(
                                crate::ui::select("Model", move || {
                                    self.draft.with(|draft| {
                                        let model = &draft.as_ref()?.model;
                                        (!model.is_empty()).then(|| model.clone().into())
                                    })
                                })
                                .items(
                                    models
                                        .into_iter()
                                        .map(|model| SelectItem::new(model.clone(), model))
                                        .collect::<Vec<_>>(),
                                )
                                .value(move || {
                                    SelectValue::from(self.draft.with(|draft| {
                                        draft.as_ref().map(|draft| draft.model.clone().into())
                                    }))
                                })
                                .disabled(move || self.unavailable())
                                .on_change(
                                    move |model: &Option<SharedString>| {
                                        if let Some(model) = model {
                                            self.update(|draft| draft.model = model.to_string());
                                        }
                                    },
                                ),
                            )
                            .into_element()
                    }
                })
            }))
    }

    fn detect_models(self) {
        let Some(draft) = self.draft.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || draft.provider.as_deref() != Some("ollama") {
            return;
        }
        let runtime = match desktop_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.error.set(Some(error.to_string().into()));
                return;
            }
        };
        let base = draft.base.trim();
        let base = (!base.is_empty()).then(|| base.to_owned());
        let session = self.session.get_untracked();
        self.error.set(None);
        self.models.set(None);
        self.busy.set(true);
        let task = runtime.spawn(probe_ollama(base));
        crate::ui::spawn_for(self.owner, async move {
            let result = task.await;
            if !self.is_session(session) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(models)) => self.models.set(Some(models)),
                Ok(Err(error)) => self.report_error(error),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn template_fields(self) -> impl IntoElement {
        scroll().max_h(px(480.0)).child(
            view()
                .gap_2()
                .child(dynamic(move || {
                    let name = self.draft.with(|draft| {
                        draft
                            .as_ref()?
                            .workspace
                            .as_ref()
                            .map(|workspace| workspace.name.clone())
                    })?;
                    Some(text(move || t!("ai.titleWithWorkspace", name = &name)))
                }))
                .child(
                    crate::ui::checkbox(
                        || t!("ai.offlineMode"),
                        move || {
                            self.draft.with(|draft| {
                                draft
                                    .as_ref()
                                    .and_then(|draft| draft.workspace.as_ref())
                                    .is_some_and(|workspace| workspace.offline)
                            })
                        },
                        move |checked| {
                            self.update(|draft| {
                                if let Some(workspace) = &mut draft.workspace {
                                    workspace.offline = checked;
                                }
                            })
                        },
                    )
                    .disabled(move || self.unavailable() || !self.can_edit_workspace()),
                )
                .child(text(|| t!("ai.templates.title")))
                .children(TEMPLATE_KEYS.into_iter().enumerate().map(|(index, label)| {
                    view().gap_1().child(text(move || t!(label))).child(
                        input()
                            .label(move || t!(label))
                            .multiline(true)
                            .h(px(86.0))
                            .value(move || {
                                self.draft.with(|draft| {
                                    draft
                                        .as_ref()
                                        .and_then(|draft| draft.workspace.as_ref())
                                        .map(|workspace| workspace.templates[index].clone())
                                        .unwrap_or_default()
                                })
                            })
                            .readonly(move || self.unavailable() || !self.can_edit_workspace())
                            .on_change(move |raw: &str| {
                                self.update(|draft| {
                                    if let Some(workspace) = &mut draft.workspace {
                                        workspace.templates[index] = raw.to_owned();
                                    }
                                })
                            }),
                    )
                })),
        )
    }

    fn fallback_fields(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(text(|| t!("ai.fallback.hint")))
            .child(scroll().max_h(px(385.0)).child(view().gap_3().child(each(
                move || {
                    self.draft.with(|draft| {
                        draft
                            .as_ref()
                            .map(|draft| draft.fallback.clone())
                            .unwrap_or_default()
                    })
                },
                |row| row.id,
                move |row, index| self.fallback_row(row, index),
            ))))
            .child(
                button()
                    .child(text(|| t!("ai.fallback.add")))
                    .disabled(move || self.unavailable())
                    .on_press(move || {
                        self.update(|draft| {
                            let id = draft
                                .fallback
                                .iter()
                                .map(|row| row.id + 1)
                                .max()
                                .unwrap_or(0);
                            draft.fallback.push(FallbackDraft {
                                id,
                                provider: "ollama".into(),
                                model: String::new(),
                                base: String::new(),
                            });
                        });
                    }),
            )
    }

    fn fallback_row(
        self,
        row: ReadSignal<FallbackDraft>,
        index: ReadSignal<usize>,
    ) -> impl IntoElement {
        let id = row.with_untracked(|row| row.id);
        view()
            .gap_1()
            .child(text(move || {
                t!("ai.fallback.ariaLabel", num = index.get() + 1)
            }))
            .child(
                crate::ui::select("Fallback provider", move || {
                    Some(row.with(|row| provider_label(Some(&row.provider))).into())
                })
                .accessibility_label(move || {
                    Some(t!("ai.fallback.ariaLabel", num = index.get() + 1).into())
                })
                .items(|| {
                    ["openai", "anthropic", "ollama"]
                        .map(|provider| SelectItem::new(provider, provider_label(Some(provider))))
                        .to_vec()
                })
                .value(move || SelectValue::from(Some(row.with(|row| row.provider.clone()))))
                .disabled(move || self.unavailable())
                .on_change(move |provider: &Option<SharedString>| {
                    if let Some(provider) = provider {
                        self.update_fallback(id, |row| row.provider = provider.clone());
                    }
                }),
            )
            .child(
                input()
                    .app_class(FIELD_CLASS)
                    .label(|| t!("ai.fallback.modelPlaceholder"))
                    .placeholder(|| t!("ai.fallback.modelPlaceholder"))
                    .value(move || row.with(|row| row.model.clone()))
                    .readonly(move || self.unavailable())
                    .on_change(move |value: &str| {
                        self.update_fallback(id, |row| row.model = value.to_owned())
                    }),
            )
            .child(
                input()
                    .app_class(FIELD_CLASS)
                    .label(|| t!("ai.baseUrlPlaceholder"))
                    .placeholder(|| t!("ai.baseUrlPlaceholder"))
                    .value(move || row.with(|row| row.base.clone()))
                    .readonly(move || self.unavailable())
                    .on_change(move |value: &str| {
                        self.update_fallback(id, |row| row.base = value.to_owned())
                    }),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(
                        button()
                            .child(text(|| t!("ai.fallback.moveUp")))
                            .disabled(move || self.unavailable() || index.get() == 0)
                            .on_press(move || self.move_fallback(id, -1)),
                    )
                    .child(
                        button()
                            .child(text(|| t!("ai.fallback.moveDown")))
                            .disabled(move || {
                                self.unavailable()
                                    || self.draft.with(|draft| {
                                        index.get() + 1
                                            >= draft
                                                .as_ref()
                                                .map_or(0, |draft| draft.fallback.len())
                                    })
                            })
                            .on_press(move || self.move_fallback(id, 1)),
                    )
                    .child(
                        button()
                            .child(text(|| t!("ai.fallback.remove")))
                            .disabled(move || self.unavailable())
                            .on_press(move || {
                                self.update(|draft| draft.fallback.retain(|row| row.id != id))
                            }),
                    ),
            )
    }

    fn update_fallback(self, id: u64, update: impl FnOnce(&mut FallbackDraft)) {
        self.update(|draft| {
            if let Some(row) = draft.fallback.iter_mut().find(|row| row.id == id) {
                update(row);
            }
        });
    }

    fn move_fallback(self, id: u64, offset: isize) {
        self.update(|draft| {
            if let Some(index) = draft.fallback.iter().position(|row| row.id == id)
                && let Some(to) = index.checked_add_signed(offset)
                && to < draft.fallback.len()
            {
                draft.fallback.swap(index, to);
            }
        });
    }

    fn key_fields(self) -> impl IntoElement {
        view()
            .gap_1()
            .child(text(|| t!("ai.apiKey")))
            .child(
                input()
                    .app_class(FIELD_CLASS)
                    .label(|| t!("ai.apiKey"))
                    .masked(true)
                    .value(self.key)
                    .readonly(self.busy)
                    .placeholder(move || {
                        if self.has_key.get() {
                            t!("ai.apiKeyKeep")
                        } else {
                            t!("ai.apiKey")
                        }
                    })
                    .on_change(move |key: &str| self.key.set(key.to_owned())),
            )
            .child(
                crate::chrome::panel_action()
                    .child(text(|| t!("ai.clearStoredKey")))
                    .disabled(move || self.busy.get() || !self.has_key.get())
                    .on_press(move || self.clear_key()),
            )
    }
}

fn provider_label(provider: Option<&str>) -> String {
    match provider {
        Some("openai") => t!("ai.provider.openai"),
        Some("anthropic") => t!("ai.provider.anthropic"),
        Some("ollama") => t!("ai.provider.ollama"),
        _ => t!("ai.provider.unconfigured"),
    }
}
