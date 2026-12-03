//! Repository → Git hooks. Edits hook scripts and never executes them.
use crate::{Workbench, fonts, history::icon, locale, status, ui};
use gitwave_core::{
    application::use_cases::{get_hook, list_hooks, save_hook},
    domain::hooks::HookInfo,
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{InputEvent, Textarea, TextareaState},
    },
    prelude::*,
    *,
};
use std::cell::Cell;

actions!(hooks_dialog, [OpenHooks]);

const SAMPLE_PRE_COMMIT: &str = "#!/bin/sh
# GitWave sample pre-commit hook. Non-zero exit aborts the commit.
# Example: block commits to main with TODO markers
# if git diff --cached | grep -q TODO; then
#   echo \"TODO markers found in staged changes\" >&2
#   exit 1
# fi
";

pub(crate) fn from_menu(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let view = owner.read(cx);
    let Some(repo) = current_repo(view) else {
        return;
    };
    let Some(index) = view.workspace else {
        return;
    };
    let workspace = view.catalog.workspaces[index].id.clone();
    let core = view.catalog.context.clone();
    open(core, workspace, repo, owner.downgrade(), window, cx);
}

fn current_repo(view: &Workbench) -> Option<String> {
    let workspace = view.catalog.workspaces.get(view.workspace?)?;
    Some(workspace.repos.get(view.active?)?.id.clone())
}

pub(crate) fn open(
    core: gitwave_core::application::AppContext,
    workspace: String,
    repo: String,
    bench: WeakEntity<Workbench>,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let panel = cx.new(|cx| Panel::new(core, workspace, repo, bench, window, cx));
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            let heading = panel.read(cx).heading.clone();
            heading.focus(window, cx);
        }
        let dismissed = panel.clone();
        let close = panel.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(|_, _, _| true)
                .on_close(move |_, _, cx| dismissed.update(cx, |panel, _| panel.closed = true)),
            window,
            locale::hooks("title"),
            0.9,
            720.,
            panel.clone(),
        )
        .title(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("hooks-title")
                        .role(Role::Heading)
                        .child(locale::hooks("title")),
                )
                .child(
                    gpui_kit::base::Button::new("close-hooks")
                        .accessibility_label(locale::commit_message("action", "close"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(crate::palette::secondary()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("x", 14.))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |panel, _| panel.closed = true);
                            window.close_dialog(cx);
                        }),
                ),
        )
    });
}

struct Panel {
    core: gitwave_core::application::AppContext,
    workspace: String,
    repo: String,
    hooks: Vec<HookInfo>,
    selected: Option<String>,
    baseline: String,
    script: Entity<TextareaState>,
    heading: FocusHandle,
    load_error: Option<String>,
    action_error: Option<String>,
    saving: bool,
    closed: bool,
    list_generation: u64,
    read_generation: u64,
}

impl Panel {
    fn new(
        core: gitwave_core::application::AppContext,
        workspace: String,
        repo: String,
        bench: WeakEntity<Workbench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let script = cx.new(|cx| TextareaState::new(window, cx));
        cx.subscribe_in(&script, window, |_panel, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        if let Some(bench) = bench.upgrade() {
            cx.observe_in(&bench, window, |panel, bench, window, cx| {
                let current = current_repo(bench.read(cx));
                if current.as_deref() != Some(panel.repo.as_str()) {
                    panel.switch_repo(current, window, cx);
                }
            })
            .detach();
        }
        let mut panel = Self {
            core,
            workspace,
            repo,
            hooks: Vec::new(),
            selected: None,
            baseline: String::new(),
            script,
            heading: cx.focus_handle(),
            load_error: None,
            action_error: None,
            saving: false,
            closed: false,
            list_generation: 0,
            read_generation: 0,
        };
        panel.reload(cx);
        panel
    }

    fn switch_repo(&mut self, repo: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.repo = repo.unwrap_or_default();
        self.hooks.clear();
        self.selected = None;
        self.baseline.clear();
        self.action_error = None;
        self.load_error = None;
        self.read_generation += 1;
        self.set_script(String::new(), window, cx);
        if !self.repo.is_empty() {
            self.reload(cx);
        }
        cx.notify();
    }

    fn set_script(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.script
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn script_value(&self, cx: &App) -> String {
        self.script.read(cx).value().to_string()
    }

    fn dirty(&self, cx: &App) -> bool {
        self.script_value(cx) != self.baseline
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.list_generation += 1;
        let generation = self.list_generation;
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let task = cx
            .background_executor()
            .spawn(async move { list_hooks(&core, &workspace) });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.closed || panel.list_generation != generation {
                    return;
                }
                match result {
                    Ok(hooks) => {
                        panel.hooks = hooks;
                        panel.load_error = None;
                    }
                    Err(error) => panel.load_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.closed {
            return;
        }
        self.read_generation += 1;
        let generation = self.read_generation;
        self.selected = Some(name.clone());
        self.baseline.clear();
        self.action_error = None;
        self.set_script(String::new(), window, cx);
        cx.notify();
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let task = cx
            .background_executor()
            .spawn(async move { get_hook(&core, &workspace, &name) });
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            _ = panel.update_in(cx, |panel, window, cx| {
                if panel.closed || panel.read_generation != generation {
                    return;
                }
                match result {
                    Ok(text) => {
                        panel.baseline = text.clone();
                        panel.set_script(text, window, cx);
                    }
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn insert_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.selected.clone() else {
            return;
        };
        let Some(sample) = sample_script(&name) else {
            return;
        };
        if !self
            .script_value(cx)
            .trim_matches(locale::web_whitespace)
            .is_empty()
        {
            return;
        }
        self.set_script(sample.to_owned(), window, cx);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.selected.clone() else {
            return;
        };
        if !save_enabled(
            true,
            self.saving,
            self.dirty(cx),
            self.action_error.is_some(),
        ) {
            return;
        }
        self.saving = true;
        let content = self.script_value(cx);
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        cx.notify();
        let saved_name = name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { save_hook(&core, &workspace, &name, content) });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                panel.saving = false;
                if panel.closed {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(()) => {
                        panel.baseline = panel.script_value(cx);
                        panel.action_error = None;
                        status::notice(
                            locale::hooks("saved").replace("{{name}}", &saved_name),
                            true,
                            cx,
                        );
                        panel.reload(cx);
                    }
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub(crate) fn save_enabled(selected: bool, saving: bool, dirty: bool, has_error: bool) -> bool {
    selected && !saving && (dirty || has_error)
}

pub(crate) fn sample_script(name: &str) -> Option<&'static str> {
    (name == "pre-commit").then_some(SAMPLE_PRE_COMMIT)
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.layout(cx)
    }
}

impl Panel {
    fn layout(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected.clone();
        let dirty = self.dirty(cx);
        let can_save = save_enabled(
            selected.is_some(),
            self.saving,
            dirty,
            self.action_error.is_some(),
        );
        let save_label =
            locale::hooks("saveName").replace("{{name}}", selected.as_deref().unwrap_or(""));
        let show_sample = selected.is_some()
            && self
                .script_value(cx)
                .trim_matches(locale::web_whitespace)
                .is_empty();
        div()
            .id("hooks-editor")
            .track_focus(&self.heading)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::hooks("description")),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(self.hook_list(cx))
                    .child(self.editor(selected.clone(), show_sample, cx)),
            )
            .when_some(self.load_error.clone(), |body, error| {
                body.child(alert("hooks-load-error", error))
            })
            .when_some(self.action_error.clone(), |body, error| {
                body.child(alert("hooks-action-error", error))
            })
            .child(div().flex().justify_end().child(ui::primary(
                cx,
                ui::button(
                    cx,
                    save_label,
                    can_save,
                    cx.listener(|panel, _, _, cx| panel.save(cx)),
                ),
            )))
            .into_any_element()
    }

    fn hook_list(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .w(px(176.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(self.hooks.iter().enumerate().map(|(index, hook)| {
                let name = hook.name.clone();
                let selected = self.selected.as_deref() == Some(hook.name.as_str());
                gpui_kit::base::Button::new(("hook", index))
                    .disabled(self.saving)
                    .accessibility_label(hook.name.clone())
                    .w_full()
                    .h(px(28.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .when(selected, |button| {
                        button.bg(rgb(crate::palette::secondary()))
                    })
                    .hover(|button| button.bg(rgb(crate::palette::secondary())))
                    .child(
                        div()
                            .size(px(6.))
                            .flex_none()
                            .rounded_full()
                            .when(hook.exists, |dot| {
                                // Web `bg-success`. Light success stays #17c964
                                // under Tide.
                                dot.bg(rgb(0x17c964))
                            })
                            .when(!hook.exists, |dot| {
                                dot.border_1().border_color(rgb(crate::palette::border()))
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font(fonts::mono())
                            .text_size(px(fonts::mono_px(12.)))
                            .child(hook.name.clone()),
                    )
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.pick(name.clone(), window, cx);
                    }))
            }))
            .into_any_element()
    }

    fn editor(
        &self,
        selected: Option<String>,
        show_sample: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(name) = selected else {
            return div()
                .flex_1()
                .text_size(px(12.))
                .text_color(rgb(crate::palette::text_muted()))
                .child(locale::hooks("selectHint"))
                .into_any_element();
        };
        let path = self
            .hooks
            .iter()
            .find(|hook| hook.name == name)
            .map(|hook| hook.actual_path.clone())
            .unwrap_or_default();
        let placeholder = locale::hooks("scriptPlaceholder").replace("{{name}}", &name);
        div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font(fonts::mono())
                    .text_size(px(fonts::mono_px(11.)))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(locale::hooks("actualPath").replace("{{path}}", &path)),
            )
            .child(
                Textarea::new(&self.script)
                    .aria_label(placeholder)
                    .disabled(self.saving)
                    .h(px(280.))
                    .w_full()
                    .font(fonts::mono())
                    .text_size(px(fonts::mono_px(12.)))
                    .line_height(px(fonts::mono_px(20.))),
            )
            .when(show_sample, |column| {
                column.child(
                    ui::button(
                        cx,
                        locale::hooks("insertSample"),
                        !self.saving,
                        cx.listener(|panel, _, window, cx| panel.insert_sample(window, cx)),
                    )
                    .accessibility_label(locale::hooks("insertSampleTitle")),
                )
            })
            .into_any_element()
    }
}

fn alert(id: &'static str, text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Alert)
        .text_size(px(12.))
        .text_color(rgb(0xc23d43))
        .child(text.into())
}

#[cfg(test)]
#[path = "hooks_dialog_tests.rs"]
mod tests;
