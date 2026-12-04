use gitwave_core::{
    application::{
        AppContext,
        ai_settings::{
            apply_base_url, apply_failover, apply_provider, apply_templates, key_provider,
            key_to_store, provider_choice,
        },
        clear_ai_api_key, get_ai_key_status, get_workspace, probe_ollama, set_ai_api_key,
        update_workspace_settings,
    },
    domain::{error::Result, workspace::WorkspaceSettings},
    infrastructure::desktop_runtime,
};
use nsh_base::{SelectItem, SelectValue, button, dialog};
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
    offline: bool,
    templates: [String; 5],
    fallback: Vec<FallbackDraft>,
}

#[derive(Clone, PartialEq, Eq)]
struct FallbackDraft {
    id: u64,
    provider: SharedString,
    model: String,
    base: String,
}

impl From<WorkspaceSettings> for ProviderDraft {
    fn from(settings: WorkspaceSettings) -> Self {
        Self {
            provider: provider_choice(settings.ai_provider.as_deref()).map(Into::into),
            model: settings.ai_model.unwrap_or_default(),
            base: settings.ai_base_url.unwrap_or_default(),
            offline: settings.ai_offline,
            templates: [
                settings.prompt_templates.commit,
                settings.prompt_templates.conflict,
                settings.prompt_templates.pr,
                settings.prompt_templates.reflog,
                settings.prompt_templates.health,
            ]
            .map(Option::unwrap_or_default),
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
    target: Signal<Option<(SharedString, String)>>,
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
        let settings = Self {
            owner: Owner::current(),
            context,
            notice,
            target: signal(None),
            draft: signal(None),
            key: signal(String::new()),
            has_key: signal(false),
            busy: signal(false),
            error: signal(None),
            session: signal(0),
            key_request: signal(0),
            page: signal(Page::Provider),
            models: signal(None),
        };
        effect(move || {
            let workspace = workspace.get();
            if settings.target.with_untracked(|current| {
                current
                    .as_ref()
                    .is_some_and(|(id, _)| Some(id) != workspace.as_ref())
            }) {
                settings.reset();
            }
        });
        settings
    }

    pub(crate) fn open(self, id: SharedString, name: String) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.target.with_untracked(Option::is_some) {
            return;
        }
        self.reset();
        let session = self.session.get_untracked();
        self.target.set(Some((id.clone(), name)));
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let workspace = id.to_string();
            let result = blocking(move || {
                get_workspace(&context, workspace).map(|workspace| workspace.settings)
            })
            .await;
            if !self.is_target(session, &id) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(settings)) => {
                    self.draft.set(Some(settings.into()));
                    self.query_key();
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_target(self, session: u64, id: &str) -> bool {
        session == self.session.get_untracked()
            && self.target.with_untracked(|target| {
                target
                    .as_ref()
                    .is_some_and(|(current, _)| current.as_ref() == id)
            })
    }

    fn reset(self) {
        self.target.set(None);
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

    fn close(self) {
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
        let (Some((id, _)), Some(provider)) = (
            self.target.get_untracked(),
            self.draft
                .with_untracked(|draft| key_provider(draft.as_ref()?.provider.as_deref())),
        ) else {
            return;
        };
        crate::ui::spawn_for(self.owner, async move {
            let workspace = id.to_string();
            let result = blocking(move || get_ai_key_status(workspace, provider.to_owned())).await;
            if request == self.key_request.get_untracked()
                && self.is_target(session, &id)
                && let Ok(Ok(status)) = result
            {
                self.has_key.set(status.has_key);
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
        let (Some(context), Some((id, _)), Some(draft)) = (
            self.context.get_untracked(),
            self.target.get_untracked(),
            self.draft.get_untracked(),
        ) else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let key = self
            .key
            .with_untracked(|raw| key_to_store(draft.provider.as_deref(), raw));
        let session = self.session.get_untracked();
        self.error.set(None);
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let workspace = id.to_string();
            let result = blocking(move || -> Result<ProviderDraft> {
                let mut settings = get_workspace(&context, workspace.clone())?.settings;
                apply_provider(
                    &mut settings,
                    draft.provider.as_deref(),
                    &draft.model,
                    draft.offline,
                );
                apply_base_url(&mut settings, &draft.base);
                apply_templates(
                    &mut settings,
                    draft.templates.each_ref().map(String::as_str),
                );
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
                if let Some((provider, key)) = key {
                    set_ai_api_key(workspace.clone(), provider.to_owned(), key)?;
                }
                update_workspace_settings(&context, workspace, settings.clone())?;
                Ok(settings.into())
            })
            .await;
            if !self.is_target(session, &id) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(draft)) => {
                    self.draft.set(Some(draft));
                    self.key.set(String::new());
                    self.query_key();
                    self.notice.set(t!("ai.saved").into());
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn clear_key(self) {
        let (Some((id, _)), Some(provider)) = (
            self.target.get_untracked(),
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
            let workspace = id.to_string();
            let result = blocking(move || clear_ai_api_key(workspace, provider.to_owned())).await;
            if !self.is_target(session, &id) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(())) => {
                    self.key.set(String::new());
                    self.query_key();
                    self.notice.set(t!("ai.apiKeyCleared").into());
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    pub(crate) fn dialog(self) -> impl IntoElement {
        dynamic(move || {
            self.target.get().map(|(_, name)| {
                dialog()
                    .label(|| t!("ai.title"))
                    .on_cancel(move || self.close())
                    .child(crate::ui::dialog_body(
                        view()
                            .p_4()
                            .gap_3()
                            .child(text(move || t!("ai.titleWithWorkspace", name = &name)))
                            .child(text(|| t!("ai.description")))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(
                                        button()
                                            .child(text(|| t!("ai.provider.label")))
                                            .on_press(move || self.page.set(Page::Provider)),
                                    )
                                    .child(
                                        button()
                                            .child(text(|| t!("ai.templates.title")))
                                            .disabled(move || self.unavailable())
                                            .on_press(move || self.page.set(Page::Templates)),
                                    )
                                    .child(
                                        button()
                                            .child(text(|| t!("ai.fallback.label")))
                                            .disabled(move || self.unavailable())
                                            .on_press(move || self.page.set(Page::Fallback)),
                                    ),
                            )
                            .child(dynamic(move || match self.page.get() {
                                Page::Provider => self.provider_fields().into_element(),
                                Page::Templates => self.template_fields().into_element(),
                                Page::Fallback => self.fallback_fields().into_element(),
                            }))
                            .child(dynamic(move || self.error.get().map(text)))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(
                                        button()
                                            .child(text(|| t!("ai.actions.save")))
                                            .disabled(move || self.unavailable())
                                            .on_press(move || self.save()),
                                    )
                                    .child(
                                        button()
                                            .child(text(|| t!("common.close")))
                                            .disabled(self.busy)
                                            .on_press(move || self.close()),
                                    ),
                            ),
                        540.0,
                    ))
            })
        })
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
                        draft.provider = provider
                            .as_deref()
                            .and_then(|provider| provider_choice(Some(provider)))
                            .map(Into::into)
                    });
                    self.query_key();
                }),
            )
            .child(
                view()
                    .gap_1()
                    .child(text(|| t!("ai.modelPlaceholder")))
                    .child(
                        input()
                            .label(|| t!("ai.modelPlaceholder"))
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
                            .label(|| t!("ai.baseUrlPlaceholder"))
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
            .child(
                crate::ui::checkbox(
                    || t!("ai.offlineMode"),
                    move || {
                        self.draft
                            .with(|draft| draft.as_ref().is_some_and(|draft| draft.offline))
                    },
                    move |checked| self.update(|draft| draft.offline = checked),
                )
                .disabled(move || self.unavailable()),
            )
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
                button()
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
        let (Some((id, _)), Some(draft)) =
            (self.target.get_untracked(), self.draft.get_untracked())
        else {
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
            if !self.is_target(session, &id) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(Ok(models)) => self.models.set(Some(models)),
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn template_fields(self) -> impl IntoElement {
        scroll().max_h(px(480.0)).child(view().gap_2().children(
            TEMPLATE_KEYS.into_iter().enumerate().map(|(index, label)| {
                view().gap_1().child(text(move || t!(label))).child(
                    input()
                        .label(move || t!(label))
                        .multiline(true)
                        .h(px(86.0))
                        .value(move || {
                            self.draft.with(|draft| {
                                draft
                                    .as_ref()
                                    .map(|draft| draft.templates[index].clone())
                                    .unwrap_or_default()
                            })
                        })
                        .readonly(move || self.unavailable())
                        .on_change(move |raw: &str| {
                            self.update(|draft| draft.templates[index] = raw.to_owned())
                        }),
                )
            }),
        ))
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
                button()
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
