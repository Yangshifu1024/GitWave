//! Native terminal and editor pickers in the workbench toolbar.
use crate::{locale, native_runtime, repository::RepoView, split::Layout, status};
use gitwave_core::{
    application::use_cases::selected_repo_path,
    infrastructure::external_tools::{self, DetectedTool},
};
use gpui_kit::{
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    prelude::*,
    *,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Terminal,
    Editor,
}

impl Kind {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Editor => "editor",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        [Self::Terminal, Self::Editor]
            .into_iter()
            .find(|kind| kind.key() == key)
    }

    fn message(self, key: &str) -> &'static str {
        let section = match self {
            Self::Terminal => "openTerminal",
            Self::Editor => "openEditor",
        };
        locale::workspace(&format!("{section}.{key}"))
    }

    fn detect(self) -> Vec<DetectedTool> {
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

pub(crate) struct Picker {
    kind: Kind,
    layout: Entity<Layout>,
    trigger_focus: FocusHandle,
    choices: Option<Vec<DetectedTool>>,
    scanning: bool,
    opening: bool,
}

impl Picker {
    pub(crate) fn new(kind: Kind, layout: Entity<Layout>, cx: &mut Context<Self>) -> Self {
        Self {
            kind,
            layout,
            trigger_focus: cx.focus_handle(),
            choices: None,
            scanning: false,
            opening: false,
        }
    }

    pub(crate) fn detect_initial(&mut self, cx: &mut Context<Self>) {
        if self.choices.is_none() {
            self.detect(cx);
        }
    }

    fn detect(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        let kind = self.kind;
        let task = cx.background_executor().spawn(async move { kind.detect() });
        cx.spawn(async move |picker, cx| {
            let choices = task.await;
            _ = picker.update(cx, |picker, cx| {
                picker.scanning = false;
                if picker.choices.as_ref() != Some(&choices) {
                    picker.choices = Some(choices);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open(&mut self, repo: &WeakEntity<RepoView>, id: String, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        let Some(target) = repo
            .upgrade()
            .and_then(|repo| repo.read(cx).active_target())
        else {
            return;
        };
        let runtime = match native_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                status::notice(error.to_string(), false, cx);
                return;
            }
        };
        self.opening = true;
        cx.notify();
        let repo = repo.clone();
        let tool = id.clone();
        let kind = self.kind;
        let task = runtime.spawn(async move {
            let path = tokio::task::spawn_blocking(move || {
                selected_repo_path(&target.core, &target.workspace, &target.repo)
                    .map_err(|error| locale::app_error(&error))
            })
            .await
            .map_err(|error| error.to_string())??;
            kind.launch(path, tool).await
        });
        cx.spawn(async move |picker, cx| {
            let result = task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            _ = picker.update(cx, |picker, cx| {
                picker.opening = false;
                match result {
                    Ok(()) => picker.layout.update(cx, |layout, _| {
                        layout.prefs.remember_external_tool(kind, id);
                    }),
                    Err(error) => {
                        if repo.upgrade().is_some_and(|repo| repo.read(cx).is_active()) {
                            status::notice(error, false, cx);
                        }
                        picker.detect(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render(
        entity: &Entity<Self>,
        repo: Option<&Entity<RepoView>>,
        cx: &App,
    ) -> Stateful<Div> {
        let picker = entity.read(cx);
        let kind = picker.kind;
        let preferred = picker.layout.read(cx).prefs.external_tool(kind);
        let current = direct_launch(picker.choices.as_deref(), preferred).cloned();
        let repo = repo.map(Entity::downgrade);
        let disabled = !picker_enabled(repo.is_some(), picker.opening);
        let label = kind.message("label");
        let id = entity.entity_id();
        let direct = repo.clone();
        let direct_owner = entity.downgrade();
        let menu_owner = entity.downgrade();
        let detect_owner = entity.downgrade();
        let trigger_focus = picker.trigger_focus.clone();
        let trigger_id = match &repo {
            Some(repo) => ElementId::from((kind.key(), repo.entity_id())),
            None => ElementId::from(("choose-tool", id)),
        };
        let trigger = Button::new(trigger_id)
            .small()
            .ghost()
            .disabled(disabled)
            .track_focus(&trigger_focus)
            .dropdown_caret(true)
            .accessibility_label(if current.is_some() {
                kind.message("choose")
            } else {
                label
            })
            .when(current.is_none(), |button| button.label(label))
            .when(current.is_some(), |button| {
                button
                    .px_1()
                    .border_l_1()
                    .border_color(rgb(crate::palette::border()))
            });
        let chooser = if disabled {
            trigger.into_any_element()
        } else {
            trigger
                .dropdown_menu(move |menu, window, cx| {
                    let menu = menu.action_context(trigger_focus.clone());
                    let Some(owner) = menu_owner.upgrade() else {
                        return menu;
                    };
                    let mut previous = owner.read(cx).menu_state(cx);
                    let menu = tool_menu(menu, &previous, kind, &menu_owner, repo.as_ref());
                    let pickers = menu_owner.clone();
                    let repo = repo.clone();
                    cx.observe_in(&owner, window, move |menu, owner, window, cx| {
                        let next = owner.read(cx).menu_state(cx);
                        if previous != next {
                            menu.rebuild(window, cx, |menu, _, _| {
                                tool_menu(menu, &next, kind, &pickers, repo.as_ref())
                            });
                            previous = next;
                        }
                    })
                    .detach();
                    menu
                })
                .on_open_change(move |open, _, cx| {
                    if *open {
                        _ = detect_owner.update(cx, |picker, cx| picker.detect(cx));
                    }
                })
                .into_any_element()
        };
        div()
            .id(("tool-picker", id))
            .role(Role::Group)
            .aria_label(label)
            .flex_none()
            .flex()
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(crate::palette::border()))
            .when_some(current, |group, tool| {
                group.child(
                    Button::new(("open-tool", id))
                        .small()
                        .ghost()
                        .max_w(px(144.))
                        .disabled(disabled)
                        .label(tool.name)
                        .on_click(move |_, _, cx| {
                            if let Some(repo) = &direct {
                                _ = direct_owner.update(cx, |picker, cx| {
                                    picker.open(repo, tool.id.clone(), cx);
                                });
                            }
                        }),
                )
            })
            .child(chooser)
    }

    fn menu_state(&self, cx: &App) -> MenuState {
        MenuState {
            choices: self.choices.clone(),
            preferred: self
                .layout
                .read(cx)
                .prefs
                .external_tool(self.kind)
                .map(str::to_owned),
        }
    }
}

#[derive(PartialEq, Eq)]
struct MenuState {
    choices: Option<Vec<DetectedTool>>,
    preferred: Option<String>,
}

fn tool_menu(
    mut menu: PopupMenu,
    state: &MenuState,
    kind: Kind,
    owner: &WeakEntity<Picker>,
    repo: Option<&WeakEntity<RepoView>>,
) -> PopupMenu {
    let choices = match state.choices.as_deref() {
        None => return menu.item(PopupMenuItem::new(locale::loading()).disabled(true)),
        Some([]) => {
            return menu.item(PopupMenuItem::new(kind.message("noneDetected")).disabled(true));
        }
        Some(choices) => choices,
    };
    for tool in choices {
        let id = tool.id.clone();
        let name = tool.name.clone();
        let current = state.preferred.as_deref() == Some(&id);
        let repo = repo.cloned();
        let owner = owner.clone();
        let item = if current {
            PopupMenuItem::element(move |_, _| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(name.clone())
                    .child(
                        div()
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(locale::workspace("toolCurrent")),
                    )
            })
        } else {
            PopupMenuItem::new(name)
        };
        menu = menu.item(item.on_click(move |_, _, cx| {
            if let Some(repo) = &repo {
                _ = owner.update(cx, |picker, cx| picker.open(repo, id.clone(), cx));
            }
        }));
    }
    menu
}

pub(crate) fn direct_launch<'a>(
    choices: Option<&'a [DetectedTool]>,
    preferred: Option<&str>,
) -> Option<&'a DetectedTool> {
    let preferred = preferred?;
    choices?.iter().find(|tool| tool.id == preferred)
}

pub(crate) fn picker_enabled(has_repo: bool, opening: bool) -> bool {
    has_repo && !opening
}

#[cfg(test)]
#[path = "external_tool_picker_tests.rs"]
mod tests;
