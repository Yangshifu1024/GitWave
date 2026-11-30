//! Add local Git working trees to the selected private Workspace.
use crate::{Workbench, history::icon, locale, status, ui, workspace_edit};
use gitwave_core::{
    application::{AppContext, use_cases::add_local_repos},
    domain::workspace::AddReposSummary,
};
use gpui_kit::{
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::*,
    *,
};
use std::cell::Cell;

actions!(repository_add, [AddLocalRepositories]);

fn text(key: &str) -> &'static str {
    locale::commit_message("repo", key)
}

fn menu_title() -> &'static str {
    locale::menu("menus.repository")
}

pub(crate) fn native_menu(has_workspace: bool) -> Menu {
    Menu::new(menu_title()).items([workspace_edit::selected_workspace_item(
        "repository.add.label",
        AddLocalRepositories,
        has_workspace,
    )])
}

pub(crate) fn menu(focus: &FocusHandle, has_workspace: bool) -> impl IntoElement + use<> {
    let focus = focus.clone();
    Button::new("repository-application-menu")
        .small()
        .ghost()
        .track_focus(&focus)
        .label(menu_title())
        .dropdown_menu(move |menu, _, _| {
            menu.action_context(focus.clone()).item(
                PopupMenuItem::new(locale::menu("repository.add.label"))
                    .action(Box::new(AddLocalRepositories))
                    .disabled(!has_workspace),
            )
        })
}

pub(crate) fn open(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    let Some(workspace) = view.workspace.filter(|_| view.catalog.editable) else {
        return;
    };
    let id = view.catalog.workspaces[workspace].id.clone();
    let core = view.catalog.context.clone();
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));

    let form = cx.new(|cx| Form::new(owner.downgrade(), core, id, window, cx));
    let focus = form.read(cx).input.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let busy = form.read(cx).submitting;
        let cancel = form.clone();
        let dismissed = form.clone();
        let close = form.clone();
        ui::dialog_surface(
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).submitting)
                .on_close(move |_, _, cx| dismissed.update(cx, |form, _| form.closed = true)),
            window,
            text("addLocalTitle"),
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
                        .id("add-repositories-title")
                        .role(Role::Heading)
                        .child(text("addLocalTitle")),
                )
                .child(
                    gpui_kit::base::Button::new("close-add-repositories")
                        .disabled(busy)
                        .accessibility_label(locale::commit_message("action", "close"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(0xdfdfdf))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("x", 14.))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |form, cx| form.cancel(window, cx))
                        }),
                ),
        )
    });
}

struct Form {
    owner: WeakEntity<Workbench>,
    core: AppContext,
    workspace: String,
    input: Entity<InputState>,
    paths: Vec<String>,
    browsing: bool,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

fn new_path(paths: &[String], path: &str) -> bool {
    !path.is_empty() && !paths.iter().any(|existing| existing == path)
}

fn append_path(paths: &mut Vec<String>, path: &str) {
    if new_path(paths, path) {
        paths.push(path.to_owned());
    }
}

impl Form {
    fn new(
        owner: WeakEntity<Workbench>,
        core: AppContext,
        workspace: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("/Users/me/projects/existing"));
        cx.subscribe_in(
            &input,
            window,
            |form, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } if !form.closed && !form.submitting => {
                    let input_value = input.read(cx).value();
                    append_path(
                        &mut form.paths,
                        input_value.trim_matches(locale::web_whitespace),
                    );
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    cx.notify();
                }
                InputEvent::Change => {
                    form.error = None;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        Self {
            owner,
            core,
            workspace,
            input,
            paths: Vec::new(),
            browsing: false,
            submitting: false,
            closed: false,
            error: None,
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
            multiple: true,
            prompt: Some(locale::menu("repository.add.text").into()),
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
                        form.error = None;
                        for path in paths {
                            if let Some(path) = path.to_str() {
                                append_path(&mut form.paths, path);
                            } else {
                                form.error = Some(
                                    locale::label(
                                        "Some folder paths could not be read",
                                        "部分目录路径无法读取",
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
        if self.closed || self.submitting || self.browsing {
            return;
        }
        let mut paths = self.paths.clone();
        let input = self.input.read(cx).value();
        append_path(&mut paths, input.trim_matches(locale::web_whitespace));
        if paths.is_empty() {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let target = workspace.clone();
        let owner = self.owner.clone();
        let operation = cx
            .background_executor()
            .spawn(async move { add_local_repos(&core, &target, paths) });
        cx.spawn_in(window, async move |form, cx| {
            let result = operation.await;
            _ = cx.update(|window, cx| match result {
                Ok(summary) if !summary.added.is_empty() => {
                    inform_partial(&summary, cx);
                    _ = owner.update(cx, |owner, cx| {
                        owner.repositories_added(&workspace, summary.added, cx)
                    });
                    _ = form.update(cx, |form, cx| form.close(window, cx));
                }
                other => {
                    let message = match other {
                        Ok(summary) => {
                            if let Some(first) = summary.failed.first() {
                                text("addAllFailed")
                                    .replace("{{error}}", &locale::app_error(&first.error))
                            } else {
                                text("addAllSkipped")
                                    .replace("{{count}}", &summary.skipped.len().to_string())
                            }
                        }
                        Err(error) => locale::app_error(&error),
                    };
                    _ = form.update(cx, |form, cx| {
                        form.submitting = false;
                        form.error = Some(message);
                        form.input.read(cx).focus_handle(cx).focus(window, cx);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.submitting {
            self.close(window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            window.close_dialog(cx);
        }
    }
}

fn inform_partial(summary: &AddReposSummary, cx: &mut App) {
    if !summary.skipped.is_empty() || !summary.failed.is_empty() {
        let message = locale::status_message("repoAddedPartial")
            .replace("{{added}}", &summary.added.len().to_string())
            .replace("{{skipped}}", &summary.skipped.len().to_string())
            .replace("{{failed}}", &summary.failed.len().to_string());
        status::inform(message, cx);
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input.read(cx).value();
        let count = self.paths.len()
            + usize::from(new_path(
                &self.paths,
                input.trim_matches(locale::web_whitespace),
            ));
        let selected = text("addLocalSelected").replace("{{count}}", &self.paths.len().to_string());
        let confirm = locale::commit_message("action", "addRepositories")
            .replace("{{count}}", &count.to_string());
        let browse = locale::label("Browse for directory", "浏览目录");
        let list = div()
            .id("add-local-paths")
            .max_h(px(160.))
            .overflow_y_scroll()
            .children(self.paths.iter().enumerate().map(|(index, path)| {
                let path_for_removal = path.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .px_2()
                    .bg(rgb(0xeeeeef))
                    .child(div().min_w_0().flex_1().truncate().child(path.clone()))
                    .child(
                        gpui_kit::base::Button::new(("remove-add-repo-path", index))
                            .disabled(self.submitting)
                            .accessibility_label(locale::common("remove"))
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("x", 12.))
                            .on_click(cx.listener(move |form, _, _, cx| {
                                if !form.submitting {
                                    form.paths.retain(|path| path != &path_for_removal);
                                    form.error = None;
                                    cx.notify();
                                }
                            })),
                    )
            }));
        div()
            .id("add-local-repositories")
            .flex()
            .flex_col()
            .gap_3()
            .child(text("addLocalDescription"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(text("location"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div().min_w_0().flex_1().child(
                                    Input::new(&self.input)
                                        .disabled(self.submitting)
                                        .aria_label(text("location")),
                                ),
                            )
                            .child(
                                gpui_kit::base::Button::new("browse-add-repos")
                                    .disabled(self.submitting || self.browsing)
                                    .accessibility_label(browse)
                                    .size(px(30.))
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("folder-open", 14.))
                                    .on_click(
                                        cx.listener(|form, _, window, cx| form.browse(window, cx)),
                                    ),
                            ),
                    )
                    .when(self.paths.is_empty(), |body| {
                        body.child(text("addLocalEmptyHint"))
                    })
                    .when(!self.paths.is_empty(), |body| {
                        body.child(selected).child(list)
                    }),
            )
            .when_some(self.error.as_ref(), |body, error| {
                body.child(
                    div()
                        .id("add-local-repos-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        ui::button(
                            locale::commit_message("action", "cancel"),
                            !self.submitting,
                            cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::primary(ui::button(
                            confirm,
                            count != 0 && !self.submitting && !self.browsing,
                            cx.listener(|form, _, window, cx| form.submit(window, cx)),
                        ))
                        .flex_1(),
                    ),
            )
    }
}
