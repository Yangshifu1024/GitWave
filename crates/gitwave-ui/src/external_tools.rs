use std::path::Path;
use std::sync::Arc;

use gitwave_core::application::desktop_services::{
    self as external_tools, DetectedTool, ToolIcon, task_runtime, tool_preferences,
};
use gitwave_core::application::{
    AppContext,
    desktop_preferences::{EDITOR_KEY, TERMINAL_KEY},
};
use gitwave_core::domain::workspace::RepoRef;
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
            Self::Terminal => TERMINAL_KEY,
            Self::Editor => EDITOR_KEY,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Terminal => 0,
            Self::Editor => 1,
        }
    }

    fn open_label(self) -> &'static str {
        match self {
            Self::Terminal => "menu.repository.openTerminal",
            Self::Editor => "menu.repository.openEditor",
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

#[derive(Clone, PartialEq)]
enum ShownIcon {
    Rgba {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
    },
    Svg(Arc<str>),
}

#[derive(Clone, Copy)]
pub(crate) struct ExternalTools {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    notice: Signal<SharedString>,
    busy: Signal<bool>,
    picker: Signal<Option<Tool>>,
    choices: Signal<Option<Vec<DetectedTool>>>,
    preferred: Signal<[Option<String>; 2]>,
    icons: Signal<[Option<ShownIcon>; 2]>,
    icon_epoch: Signal<u64>,
    request: Signal<u64>,
}

fn shown_icon(icon: ToolIcon) -> Option<ShownIcon> {
    match icon {
        ToolIcon::Rgba {
            width,
            height,
            pixels,
        } => {
            let expected = (width as usize)
                .checked_mul(height as usize)?
                .checked_mul(4)?;
            if width == 0 || height == 0 || pixels.len() != expected {
                return None;
            }
            Some(ShownIcon::Rgba {
                width,
                height,
                pixels: Arc::from(pixels),
            })
        }
        ToolIcon::Svg(markup) if !markup.is_empty() => Some(ShownIcon::Svg(Arc::from(markup))),
        ToolIcon::Svg(_) => None,
    }
}

fn tool_mark(tool: Tool, icon_image: Option<ShownIcon>) -> nsh_core::element::AnyElement {
    use crate::chrome::{glyph, icon};
    use nsh_core::element::ImageSrc;
    let fallback = match tool {
        Tool::Terminal => glyph::TERMINAL,
        Tool::Editor => glyph::CODE,
    };
    match icon_image {
        Some(ShownIcon::Rgba {
            width,
            height,
            pixels,
        }) => image(ImageSrc::rgba(width, height, pixels))
            .w(px(16.0))
            .h(px(16.0))
            .object_fit(nsh_core::ResizeMode::Contain)
            .flex_none()
            .into_element(),
        Some(ShownIcon::Svg(markup)) => image(ImageSrc::svg_markup(&markup))
            .w(px(16.0))
            .h(px(16.0))
            .object_fit(nsh_core::ResizeMode::Contain)
            .flex_none()
            .into_element(),
        None => icon(fallback, 16.0).into_element(),
    }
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
            choices: signal(None),
            preferred: signal([None, None]),
            icons: signal([None, None]),
            icon_epoch: signal(0),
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
                    tool_preferences(&context, [Tool::Terminal.key(), Tool::Editor.key()])
                })
                .await
                {
                    tools.preferred.set(preferred);
                }
            });
        });
        effect(move || {
            let ids = tools.preferred.get();
            let epoch = tools.icon_epoch.get_untracked().wrapping_add(1);
            tools.icon_epoch.set(epoch);
            ui::spawn_for(tools.owner, async move {
                let loaded = blocking(move || {
                    [
                        ids[0]
                            .as_deref()
                            .and_then(external_tools::terminal_icon)
                            .and_then(shown_icon),
                        ids[1]
                            .as_deref()
                            .and_then(external_tools::editor_icon)
                            .and_then(shown_icon),
                    ]
                })
                .await
                .unwrap_or([None, None]);
                if tools.icon_epoch.get_untracked() == epoch {
                    tools.icons.set(loaded);
                }
            });
        });
        tools
    }

    pub(crate) fn controls(self) -> impl IntoElement {
        use crate::chrome::{
            glyph, icon, popup_menu, toolbar_button, tooltip_label, workbench_title_action,
        };
        let disabled = move || self.busy.get() || self.repository.with(Option::is_none);
        view()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                toolbar_button(|| true, || true)
                    .child(icon(glyph::OPEN_FOLDER, 14.0))
                    .accessibility_label(|| Some(nsh_core::t!("menu.repository.openFolder").into()))
                    .tooltip(tooltip_label(|| nsh_core::t!("menu.repository.openFolder")))
                    .disabled(disabled)
                    .on_press(move || self.open_folder()),
            )
            .children([Tool::Terminal, Tool::Editor].map(|tool| {
                view()
                    .flex_row()
                    .app_class(crate::ui::glass_class(
                        "rounded-md border border-border",
                        "rounded-md border border-workbench-glass-border bg-workbench-glass-control",
                    ))
                    .child(
                        toolbar_button(|| true, || true)
                            .child(dynamic(move || {
                                tool_mark(tool, self.icons.get()[tool.index()].clone())
                            }))
                            .accessibility_label(move || {
                                Some(nsh_core::t!(tool.open_label()).into())
                            })
                            .tooltip(tooltip_label(move || nsh_core::t!(tool.open_label())))
                            .disabled(disabled)
                            .on_press(move || self.open_preferred(tool)),
                    )
                    .child(
                        popup_menu()
                            .open(move || Some(self.picker.get() == Some(tool)))
                            .on_open_change(move |event: &nsh_base::MenuEvent| {
                                let nsh_base::MenuEvent::OpenChange(open, _) = event else {
                                    return;
                                };
                                if *open {
                                    self.choose(tool);
                                } else if self.picker.get_untracked() == Some(tool) {
                                    self.close();
                                }
                            })
                            .trigger(
                                workbench_title_action()
                                    .w(px(18.0))
                                    .px_0()
                                    .justify_center()
                                    .child(icon(glyph::CHEVRON, 12.0))
                                    .accessibility_label(move || {
                                        Some(nsh_core::t!(tool.title()).into())
                                    })
                                    .disabled(disabled),
                            )
                            .child(dynamic(move || self.menu_items(tool))),
                    )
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
        if self.busy.get_untracked()
            || self.repository.with_untracked(Option::is_none)
            || self.picker.get_untracked() == Some(tool)
        {
            return;
        }
        let request = self.next_request();
        self.choices.set(None);
        self.picker.set(Some(tool));
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || tool.choices()).await;
            if self.request.get_untracked() != request {
                return;
            }
            match result {
                Ok(choices) => self.choices.set(Some(choices)),
                Err(error) => {
                    self.choices.set(Some(Vec::new()));
                    self.notice.set(error.to_string().into());
                }
            }
        });
    }

    fn menu_items(self, tool: Tool) -> Vec<nsh_base::MenuItemElement> {
        use crate::chrome::row_menu_item;

        let choices = self.choices.get();
        let status = match choices.as_deref() {
            None => Some("workspace.detectingTools"),
            Some([]) => Some(match tool {
                Tool::Terminal => "workspace.openTerminal.noneDetected",
                Tool::Editor => "workspace.openEditor.noneDetected",
            }),
            Some(_) => None,
        };
        if let Some(status) = status {
            return vec![
                row_menu_item()
                    .disabled(true)
                    .child(text(move || nsh_core::t!(status)).app_class("text-muted-foreground")),
            ];
        }
        choices
            .into_iter()
            .flatten()
            .map(|choice| {
                let current_id = choice.id.clone();
                row_menu_item()
                    .disabled(move || self.busy.get() || self.repository.with(Option::is_none))
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(text(choice.name))
                            .child(dynamic(move || {
                                self.preferred
                                    .with(|preferred| {
                                        preferred[tool.index()].as_ref() == Some(&current_id)
                                    })
                                    .then(|| {
                                        text(|| nsh_core::t!("workspace.toolCurrent"))
                                            .app_class("text-xs opacity-70")
                                    })
                            })),
                    )
                    .on_select(move || self.launch(tool, choice.id.clone()))
            })
            .collect()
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
        let runtime = match task_runtime() {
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
                    let save = blocking(move || context.set_app_setting(tool.key(), &value)).await;
                    match save {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => {
                            self.notice.set(crate::locale::error_message(&error).into())
                        }
                        Err(error) => self.notice.set(error.to_string().into()),
                    }
                }
                Err(error) => self.notice.set(error.into()),
            }
            self.busy.set(false);
        });
    }
}
