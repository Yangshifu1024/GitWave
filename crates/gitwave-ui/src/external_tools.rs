use std::path::Path;

use gitwave_core::application::AppContext;
use gitwave_core::domain::workspace::RepoRef;
use gitwave_core::infrastructure::{
    desktop_runtime,
    external_tools::{self, DetectedTool},
    persistence::AppSettingsRepository,
};
use nsh_core::prelude::*;

use crate::ui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Terminal,
    Editor,
}

impl Tool {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Terminal => "gitwave.externalTool.terminal",
            Self::Editor => "gitwave.externalTool.editor",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Terminal => 0,
            Self::Editor => 1,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Terminal => "workspace.openTerminal.label",
            Self::Editor => "workspace.openEditor.label",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Terminal => "workspace.openTerminal.choose",
            Self::Editor => "workspace.openEditor.choose",
        }
    }

    fn choices(self) -> Vec<DetectedTool> {
        match self {
            Self::Terminal => external_tools::list_terminals(),
            Self::Editor => external_tools::list_editors(),
        }
    }

    async fn launch(self, path: String, id: String) -> Result<(), String> {
        match self {
            Self::Terminal => external_tools::open_in_terminal(path, Some(id)).await,
            Self::Editor => external_tools::open_in_editor(path, id).await,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ExternalTools {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    notice: Signal<SharedString>,
    busy: Signal<bool>,
    picker: Signal<Option<Tool>>,
    choices: Signal<Vec<DetectedTool>>,
    preferred: Signal<[Option<String>; 2]>,
    request: Signal<u64>,
}

impl ExternalTools {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        notice: Signal<SharedString>,
    ) -> Self {
        let tools = Self {
            owner: Owner::current(),
            context,
            repository,
            notice,
            busy: signal(false),
            picker: signal(None),
            choices: signal(Vec::new()),
            preferred: signal([None, None]),
            request: signal(0),
        };
        effect(move || {
            let _ = repository.get();
            tools.close();
        });
        effect(move || {
            let Some(context) = context.get() else { return };
            ui::spawn_for(tools.owner, async move {
                if let Ok(preferred) = blocking(move || {
                    let store = context
                        .app_settings
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    [Tool::Terminal, Tool::Editor].map(|tool| {
                        store
                            .get(tool.key())
                            .ok()
                            .flatten()
                            .and_then(|json| serde_json::from_str(&json).ok())
                    })
                })
                .await
                {
                    tools.preferred.set(preferred);
                }
            });
        });
        tools
    }

    pub(crate) fn controls(self) -> impl IntoElement {
        use crate::chrome::{glyph, icon, title_action};
        let disabled = move || self.busy.get() || self.repository.with(Option::is_none);
        view()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                title_action()
                    .child(icon(glyph::OPEN_FOLDER, 14.0))
                    .child(text(|| nsh_core::t!("workspace.openFileManager.label")))
                    .disabled(disabled)
                    .on_press(move || self.open_folder()),
            )
            .children([Tool::Terminal, Tool::Editor].map(|tool| {
                view()
                    .flex_row()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(move || nsh_base::theme().border)
                    .child(
                        title_action()
                            .child((tool == Tool::Terminal).then(|| icon(glyph::TERMINAL, 13.0)))
                            .child(text(move || nsh_core::t!(tool.label())))
                            .disabled(disabled)
                            .on_press(move || self.open_preferred(tool)),
                    )
                    .child(
                        title_action()
                            .w(px(23.0))
                            .px_0()
                            .justify_center()
                            .child(icon(glyph::CHEVRON, 12.0))
                            .accessibility_label(move || Some(nsh_core::t!(tool.title()).into()))
                            .disabled(disabled)
                            .on_press(move || self.choose(tool)),
                    )
            }))
            .child(dynamic(move || {
                self.picker.get().map(|tool| self.editor(tool))
            }))
    }

    pub(crate) fn open_folder(self) {
        let Some(target) = self.repository.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        ui::spawn_for(self.owner, async move {
            let result =
                blocking(move || external_tools::open_in_file_manager(Path::new(&target.path)))
                    .await;
            self.busy.set(false);
            if let Err(error) = result
                .map_err(|error| error.to_string())
                .and_then(|value| value)
            {
                self.notice.set(error.into());
            }
        });
    }

    fn open_preferred(self, tool: Tool) {
        if let Some(id) = self
            .preferred
            .with_untracked(|choices| choices[tool.index()].clone())
        {
            self.launch(tool, id);
        } else {
            self.choose(tool);
        }
    }

    pub(crate) fn choose(self, tool: Tool) {
        if self.busy.get_untracked() || self.repository.with_untracked(Option::is_none) {
            return;
        }
        let request = self.next_request();
        self.choices.set(Vec::new());
        self.picker.set(Some(tool));
        self.busy.set(true);
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || tool.choices()).await;
            self.busy.set(false);
            if self.request.get_untracked() != request {
                return;
            }
            match result {
                Ok(choices) => self.choices.set(choices),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn editor(self, tool: Tool) -> impl IntoElement {
        crate::ui::dialog()
            .label(move || nsh_core::t!(tool.title()))
            .on_cancel(move || self.close())
            .child(ui::dialog_body(
                view()
                    .p_4()
                    .gap_2()
                    .child(crate::ui::dialog_heading(
                        move || nsh_core::t!(tool.title()),
                        move || self.close(),
                    ))
                    .child(dynamic(move || {
                        if self.busy.get() {
                            Some(text(|| nsh_core::t!("workspace.detectingTools")))
                        } else {
                            self.choices.with(Vec::is_empty).then(|| {
                                text(move || match tool {
                                    Tool::Terminal => {
                                        nsh_core::t!("workspace.openTerminal.noneDetected")
                                    }
                                    Tool::Editor => {
                                        nsh_core::t!("workspace.openEditor.noneDetected")
                                    }
                                })
                            })
                        }
                    }))
                    .child(dynamic(move || {
                        self.choices
                            .get()
                            .into_iter()
                            .map(|choice| {
                                crate::ui::dialog_secondary()
                                    .child(text(choice.name))
                                    .on_press(move || self.launch(tool, choice.id.clone()))
                            })
                            .collect::<Vec<_>>()
                    }))
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| nsh_core::t!("common.close")))
                            .on_press(move || self.close()),
                    ),
                430.0,
            ))
    }

    fn next_request(self) -> u64 {
        let request = self.request.get_untracked().wrapping_add(1);
        self.request.set(request);
        request
    }

    fn close(self) {
        self.next_request();
        self.picker.set(None);
    }

    fn launch(self, tool: Tool, id: String) {
        let Some((target, context)) = self
            .repository
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let runtime = match desktop_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.notice.set(error.to_string().into());
                return;
            }
        };
        self.close();
        self.busy.set(true);
        let choice = id.clone();
        let process = runtime.spawn(tool.launch(target.path, choice));
        ui::spawn_for(self.owner, async move {
            let result = process
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            match result {
                Ok(()) => {
                    self.preferred
                        .update(|preferred| preferred[tool.index()] = Some(id.clone()));
                    let value = serde_json::Value::from(id).to_string();
                    let save = blocking(move || {
                        context
                            .app_settings
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .set(tool.key(), &value)
                    })
                    .await;
                    match save {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => self.notice.set(error.to_string().into()),
                        Err(error) => self.notice.set(error.to_string().into()),
                    }
                }
                Err(error) => self.notice.set(error.into()),
            }
            self.busy.set(false);
        });
    }
}
