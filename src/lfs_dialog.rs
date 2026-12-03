//! Repository → Git LFS. Installs local filters and edits `.gitattributes` patterns.
use crate::{Workbench, history::icon, locale, repository::RepoView, status, ui};
use gitwave_core::{
    application::use_cases::{lfs_install, lfs_status, lfs_track, lfs_untrack},
    domain::lfs::LfsStatus,
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::cell::Cell;

actions!(lfs_dialog, [OpenLfs]);

pub(crate) fn from_menu(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let view = owner.read(cx);
    let Some(repo) = view.active_repo().cloned() else {
        return;
    };
    let Some(index) = view.workspace else {
        return;
    };
    let workspace = view.catalog.workspaces[index].id.clone();
    let core = view.catalog.context.clone();
    open(core, workspace, repo.downgrade(), window, cx);
}

pub(crate) fn open(
    core: gitwave_core::application::AppContext,
    workspace: String,
    owner: WeakEntity<RepoView>,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let panel = cx.new(|cx| Panel::new(core, workspace, owner, window, cx));
    let focus = panel.read(cx).pattern.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let busy = panel.read(cx).busy;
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
            locale::lfs("title"),
            0.9,
            480.,
            panel.clone(),
        )
        .title(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("lfs-title")
                        .role(Role::Heading)
                        .child(locale::lfs("title")),
                )
                .child(
                    gpui_kit::base::Button::new("close-lfs")
                        .disabled(busy)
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
    owner: WeakEntity<RepoView>,
    status: Option<LfsStatus>,
    load_error: Option<String>,
    action_error: Option<String>,
    pattern: Entity<InputState>,
    busy: bool,
    closed: bool,
    generation: u64,
}

impl Panel {
    fn new(
        core: gitwave_core::application::AppContext,
        workspace: String,
        owner: WeakEntity<RepoView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pattern =
            cx.new(|cx| InputState::new(window, cx).placeholder(locale::lfs("patternPlaceholder")));
        cx.subscribe_in(
            &pattern,
            window,
            |panel, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    panel.track(window, cx);
                } else if matches!(event, InputEvent::Change) {
                    panel.action_error = None;
                    cx.notify();
                }
            },
        )
        .detach();
        let mut panel = Self {
            core,
            workspace,
            owner,
            status: None,
            load_error: None,
            action_error: None,
            pattern,
            busy: false,
            closed: false,
            generation: 0,
        };
        panel.reload(cx);
        panel
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let task = cx
            .background_executor()
            .spawn(async move { lfs_status(&core, &workspace) });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.closed || panel.generation != generation {
                    return;
                }
                match result {
                    Ok(status) => {
                        panel.status = Some(status);
                        panel.load_error = None;
                    }
                    Err(error) => panel.load_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.closed {
            return;
        }
        self.busy = true;
        self.action_error = None;
        cx.notify();
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let task = cx
            .background_executor()
            .spawn(async move { lfs_install(&core, &workspace) });
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                panel.busy = false;
                if panel.closed {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(_) => {
                        status::notice(locale::lfs("installDone"), true, cx);
                        panel.reload(cx);
                        _ = owner.update(cx, |view, cx| view.note_lfs_changed(cx));
                    }
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn track(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.closed {
            return;
        }
        let Some(pattern) = pattern_to_track(&self.pattern.read(cx).value()) else {
            self.action_error = Some(locale::lfs("patternRequired").into());
            cx.notify();
            return;
        };
        self.busy = true;
        self.action_error = None;
        cx.notify();
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let task = cx
            .background_executor()
            .spawn(async move { lfs_track(&core, &workspace, pattern) });
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            _ = panel.update_in(cx, |panel, window, cx| {
                panel.busy = false;
                if panel.closed {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(()) => {
                        panel
                            .pattern
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        panel.reload(cx);
                        _ = owner.update(cx, |view, cx| view.note_lfs_changed(cx));
                    }
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn untrack(&mut self, pattern: String, cx: &mut Context<Self>) {
        if self.busy || self.closed {
            return;
        }
        self.busy = true;
        self.action_error = None;
        cx.notify();
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let task = cx
            .background_executor()
            .spawn(async move { lfs_untrack(&core, &workspace, &pattern) });
        let owner = self.owner.clone();
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                panel.busy = false;
                if panel.closed {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(()) => {
                        panel.reload(cx);
                        _ = owner.update(cx, |view, cx| view.note_lfs_changed(cx));
                    }
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub(crate) fn pattern_to_track(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(locale::web_whitespace).to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

pub(crate) fn missing_binary_message() -> String {
    format!(
        "git lfs {}https://git-lfs.com{}",
        locale::lfs("notFoundBefore"),
        locale::lfs("notFoundAfter")
    )
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.layout(cx)
    }
}

impl Panel {
    fn layout(&self, cx: &mut Context<Self>) -> AnyElement {
        let ready = pattern_to_track(&self.pattern.read(cx).value()).is_some();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::lfs("description")),
            )
            .children(self.status_line(cx))
            .child(self.patterns(cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.pattern)
                                .disabled(self.busy)
                                .aria_label(locale::lfs("patternPlaceholder")),
                        ),
                    )
                    .child(ui::button(
                        cx,
                        locale::lfs("track"),
                        ready && !self.busy,
                        cx.listener(|panel, _, window, cx| panel.track(window, cx)),
                    )),
            )
            .when_some(self.load_error.clone(), |body, error| {
                body.child(alert("lfs-load-error", error))
            })
            .when_some(self.action_error.clone(), |body, error| {
                body.child(alert("lfs-action-error", error))
            })
            .into_any_element()
    }

    fn status_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let status = self.status.as_ref()?;
        if !status.available {
            return Some(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .p_2()
                    .rounded(px(8.))
                    .bg(rgb(crate::palette::canvas()))
                    .text_size(px(12.))
                    .child(icon("circle-alert", 14.))
                    .child(missing_binary_message())
                    .into_any_element(),
            );
        }
        if status.installed {
            return Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    // Web `text-success`. Light success stays #17c964
                    // under Tide.
                    .text_color(rgb(0x17c964))
                    .child(icon("check", 14.))
                    .child(locale::lfs("installedNote"))
                    .into_any_element(),
            );
        }
        Some(
            ui::button(
                cx,
                locale::lfs("installButton"),
                !self.busy,
                cx.listener(|panel, _, window, cx| panel.install(window, cx)),
            )
            .into_any_element(),
        )
    }

    fn patterns(&self, cx: &mut Context<Self>) -> AnyElement {
        let patterns = self
            .status
            .as_ref()
            .map(|status| status.patterns.clone())
            .unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(12.))
            .bg(rgb(crate::palette::canvas()))
            .child(if patterns.is_empty() {
                hint(locale::lfs("noPatterns")).into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(patterns.into_iter().enumerate().map(|(index, pattern)| {
                        let label =
                            locale::lfs("stopTrackingName").replace("{{pattern}}", &pattern);
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(crate::palette::border()))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_family("Roboto Mono")
                                    .text_size(px(12.))
                                    .child(pattern.clone()),
                            )
                            .child(
                                gpui_kit::base::Button::new(("untrack-lfs", index))
                                    .disabled(self.busy)
                                    .accessibility_label(label)
                                    .size(px(24.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("x", 13.))
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        panel.untrack(pattern.clone(), cx);
                                    })),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }
}

fn hint(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(crate::palette::text_muted()))
        .italic()
        .child(text.into())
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
#[path = "lfs_dialog_tests.rs"]
mod tests;
