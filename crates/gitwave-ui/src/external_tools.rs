use std::path::Path;

use gitwave_core::application::desktop_services::{
    self as external_tools, DetectedTool, task_runtime, tool_preferences,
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
    request: Signal<u64>,
}

/// Bundled SVG template + `(light, dark)` brand RGB colors for each supported tool id.
fn bundled_icon(id: &str) -> Option<(&'static str, u32, u32)> {
    const PWSH_SVG: &str = include_str!("../tool-icons/pwsh.svg");
    const KGX_SVG: &str = include_str!("../tool-icons/kgx.svg");

    let key = id
        .strip_prefix("env:")
        .and_then(|raw| Path::new(raw).file_name()?.to_str())
        .unwrap_or(id);
    Some(match key {
        "vscode" => (include_str!("../tool-icons/vscode.svg"), 0x007ACC, 0x3794FF),
        "zed" => (include_str!("../tool-icons/zed.svg"), 0x084CCF, 0x5C9CFF),
        "vscodium" => (
            include_str!("../tool-icons/vscodium.svg"),
            0x2F80ED,
            0x5FA4FF,
        ),
        "ghostty" => (
            include_str!("../tool-icons/ghostty.svg"),
            0x18181B,
            0xF4F4F5,
        ),
        "kitty" => (include_str!("../tool-icons/kitty.svg"), 0x27272A, 0xE4E4E7),
        "alacritty" => (
            include_str!("../tool-icons/alacritty.svg"),
            0xF46D01,
            0xFF8A2B,
        ),
        "wezterm" => (
            include_str!("../tool-icons/wezterm.svg"),
            0x4E49EE,
            0x818CF8,
        ),
        "iterm2" => (include_str!("../tool-icons/iterm2.svg"), 0x18181B, 0x4ADE80),
        "terminal" => (
            include_str!("../tool-icons/terminal.svg"),
            0x27272A,
            0xE4E4E7,
        ),
        "warp" => (include_str!("../tool-icons/warp.svg"), 0x01A4FF, 0x38BDF8),
        "wt" => (include_str!("../tool-icons/wt.svg"), 0x3F3F46, 0xE4E4E7),
        "pwsh" => (PWSH_SVG, 0x18181B, 0x60A5FA),
        "powershell" => (PWSH_SVG, 0x012456, 0x3B82F6),
        "cmd" => (include_str!("../tool-icons/cmd.svg"), 0x18181B, 0xE4E4E7),
        "git-bash" => (
            include_str!("../tool-icons/git-bash.svg"),
            0xF05032,
            0xF97316,
        ),
        "gnome-terminal" => (
            include_str!("../tool-icons/gnome-terminal.svg"),
            0x241F31,
            0xE4E4E7,
        ),
        "konsole" => (
            include_str!("../tool-icons/konsole.svg"),
            0x1D99F3,
            0x38BDF8,
        ),
        "xfce4-terminal" => (
            include_str!("../tool-icons/xfce4-terminal.svg"),
            0x2284F2,
            0x60A5FA,
        ),
        "kgx" => (KGX_SVG, 0x4A86CF, 0x60A5FA),
        "ptyxis" => (KGX_SVG, 0x3584E4, 0x60A5FA),
        "foot" => (include_str!("../tool-icons/foot.svg"), 0x27272A, 0xFBBF24),
        "tilix" => (include_str!("../tool-icons/tilix.svg"), 0x3F3F46, 0xE4E4E7),
        "xterm" => (include_str!("../tool-icons/xterm.svg"), 0xE05D24, 0xFB923C),
        _ => return None,
    })
}

fn tool_mark(tool: Tool, id: Option<&str>) -> nsh_core::element::AnyElement {
    use crate::chrome::{glyph, icon};
    use nsh_core::element::ImageSrc;
    if let Some((markup, light, dark)) = id.and_then(bundled_icon) {
        return svg(ImageSrc::svg_markup(markup))
            .size(px(16.0))
            .text_color(AdaptiveColor::new(
                Hsla::from(rgb(light)),
                Hsla::from(rgb(dark)),
            ))
            .flex_none()
            .into_element();
    }
    let fallback = match tool {
        Tool::Terminal => glyph::TERMINAL,
        Tool::Editor => glyph::CODE,
    };
    icon(fallback, 16.0).into_element()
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
                                self.preferred
                                    .with(|ids| tool_mark(tool, ids[tool.index()].as_deref()))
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

#[cfg(test)]
mod tests {
    use super::bundled_icon;

    #[test]
    fn bundled_icons_cover_all_supported_tools_and_env_prefix() {
        for id in [
            "vscode",
            "zed",
            "vscodium",
            "ghostty",
            "kitty",
            "alacritty",
            "wezterm",
            "iterm2",
            "terminal",
            "warp",
            "wt",
            "pwsh",
            "powershell",
            "cmd",
            "git-bash",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "kgx",
            "ptyxis",
            "foot",
            "tilix",
            "xterm",
            "env:kitty",
            "env:/usr/bin/kitty",
        ] {
            let (svg, light, dark) =
                bundled_icon(id).unwrap_or_else(|| panic!("missing icon: {id}"));
            let lower = svg.to_ascii_lowercase();
            assert!(
                svg.contains("<svg")
                    && svg.contains("</svg>")
                    && svg.contains("viewBox=")
                    && svg.contains("currentColor"),
                "{id}"
            );
            assert!(
                !lower.contains("<script")
                    && !lower.contains("<foreignobject")
                    && !lower.contains("href=")
                    && !lower.contains("<!doctype"),
                "unsafe svg content in {id}"
            );
            assert!(light <= 0xFFFFFF && dark <= 0xFFFFFF, "{id}");
        }
        for unknown in ["unknown-tool", "", "env:", "env:/usr/bin/unknown"] {
            assert!(bundled_icon(unknown).is_none(), "{unknown}");
        }
    }
}
