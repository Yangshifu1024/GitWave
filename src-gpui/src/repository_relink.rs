//! Repair a missing repository reference in the selected workspace.
use crate::{Workbench, history::icon, locale, repository_add::PickedPath, status, ui};
use gitwave_core::{
    application::{AppContext, use_cases::relink_repo},
    domain::workspace::RepoStatus,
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

pub(crate) fn open(
    owner: &Entity<Workbench>,
    workspace_id: &str,
    repo_id: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    if !view.catalog.editable {
        return;
    }
    let Some(workspace) = view
        .workspace
        .map(|index| &view.catalog.workspaces[index])
        .filter(|workspace| workspace.id == workspace_id)
    else {
        return;
    };
    let Some(repo) = workspace
        .repos
        .iter()
        .find(|repo| repo.id == repo_id && repo.status == RepoStatus::Missing)
    else {
        return;
    };
    let original = PickedPath::new(&repo.path);
    let title = locale::workspace("relink.title").replace("{{path}}", &original.display);
    let core = view.catalog.context.clone();
    let input = cx.new(|cx| {
        let mut input =
            InputState::new(window, cx).placeholder(locale::workspace("relink.pathPlaceholder"));
        input.set_value(original.display.clone(), window, cx);
        input
    });
    let focus = input.read(cx).focus_handle(cx);
    let form = cx.new(|cx| {
        cx.subscribe_in(
            &input,
            window,
            |form: &mut Form, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } => form.submit(window, cx),
                InputEvent::Change => {
                    form.picked
                        .take_if(|picked| picked.display != input.read(cx).value().as_str());
                    form.error = None;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        Form {
            owner: owner.downgrade(),
            core,
            workspace: workspace_id.to_owned(),
            repo: repo_id.to_owned(),
            input,
            picked: Some(original),
            browsing: false,
            submitting: false,
            closed: false,
            error: None,
        }
    });
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let busy = form.read(cx).submitting;
        let cancel = form.clone();
        let dismiss = form.clone();
        let close = form.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).submitting)
                .on_close(move |_, _, cx| dismiss.update(cx, |form, _| form.closed = true)),
            window,
            title.clone(),
            0.9,
            480.,
            form.clone(),
        )
        .title(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("relink-repository-heading")
                        .role(Role::Heading)
                        .child(title.clone()),
                )
                .child(
                    gpui_kit::base::Button::new("close-relink-repository")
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
                            close.update(cx, |form, cx| form.cancel(window, cx));
                        }),
                ),
        )
    });
}

struct Form {
    owner: WeakEntity<Workbench>,
    core: AppContext,
    workspace: String,
    repo: String,
    input: Entity<InputState>,
    picked: Option<PickedPath>,
    browsing: bool,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

impl Form {
    fn path(&self, cx: &App) -> String {
        let value = self.input.read(cx).value();
        self.picked
            .as_ref()
            .filter(|picked| picked.display == value.as_str())
            .map_or_else(
                || value.trim_matches(locale::web_whitespace).to_owned(),
                |picked| picked.path.clone(),
            )
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.submitting && !self.closed {
            self.closed = true;
            window.close_dialog(cx);
        }
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.browsing || self.submitting {
            return;
        }
        self.browsing = true;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(locale::workspace("relink.submit").into()),
        });
        cx.spawn_in(window, async move |form, cx| {
            let selected = picker
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            _ = form.update_in(cx, |form, window, cx| {
                form.browsing = false;
                if form.closed {
                    return;
                }
                match selected {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first() {
                            if let Some(path) = path.to_str() {
                                let picked = PickedPath::new(path);
                                form.input.update(cx, |input, cx| {
                                    input.set_value(picked.display.clone(), window, cx)
                                });
                                form.picked = Some(picked);
                                form.error = None;
                            } else {
                                form.error = Some(
                                    locale::label(
                                        "The folder path could not be read",
                                        "无法读取目录路径",
                                    )
                                    .into(),
                                );
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => form.error = Some(error),
                }
                form.input.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path(cx);
        if self.closed || self.browsing || self.submitting || path.is_empty() {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let pending = owner
            .read(cx)
            .sessions
            .get(&self.repo)
            .is_some_and(|view| view.read(cx).has_pending_index_write());
        if pending || !status::begin_quiet_write(cx) {
            self.error = Some(
                locale::label(
                    "Wait for the current Git operation to finish, then retry.",
                    "请等待当前 Git 操作完成后重试。",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let repo = self.repo.clone();
        let operation = cx.background_executor().spawn(async move {
            relink_repo(&core, workspace, repo, path.clone())?;
            Ok::<_, gitwave_core::domain::error::AppError>(path)
        });
        cx.spawn_in(window, async move |form, cx| {
            let result = operation.await;
            _ = cx.update(|window, cx| {
                status::end_sync(cx);
                _ = form.update(cx, |form, cx| {
                    form.submitting = false;
                    match result {
                        Ok(path) => {
                            owner.update(cx, |view, cx| {
                                view.repository_relinked(&form.workspace, &form.repo, path, cx)
                            });
                            form.cancel(window, cx);
                        }
                        Err(error) => {
                            form.error = Some(locale::app_error(&error));
                            cx.notify();
                        }
                    }
                });
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.browsing || self.submitting;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .aria_label(locale::workspace("relink.pathPlaceholder"))
                                .disabled(busy),
                        ),
                    )
                    .child(
                        gpui_kit::base::Button::new("browse-relink-directory")
                            .disabled(busy)
                            .accessibility_label(locale::label("Browse for directory", "浏览目录"))
                            .size(px(30.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("folder-open", 14.))
                            .on_click(cx.listener(|form, _, window, cx| form.browse(window, cx))),
                    ),
            )
            .when_some(self.error.as_ref(), |dialog, error| {
                dialog.child(
                    div()
                        .id("relink-repository-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error.clone()),
                )
            })
            .child(ui::ref_dialog_footer(
                ui::button(
                    cx,
                    locale::common("cancel"),
                    !self.submitting,
                    cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                ),
                ui::primary(
                    cx,
                    ui::button(
                        cx,
                        locale::workspace("relink.submit"),
                        !busy && !self.path(cx).is_empty(),
                        cx.listener(|form, _, window, cx| form.submit(window, cx)),
                    ),
                ),
            ))
    }
}
