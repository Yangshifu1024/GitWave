//! Confirm removal of a workspace or a repository reference.
use crate::{Workbench, history::icon, locale, ui};
use gitwave_core::{
    application::{AppContext, delete_workspace, use_cases::remove_repo},
    domain::error::Result,
};
use gpui_kit::{component::WindowExt, prelude::*, *};
use std::{cell::Cell, path::Path};

#[derive(Clone)]
enum Target {
    Workspace(String),
    Repository { workspace: String, repo: String },
}

impl Target {
    fn remove(self, core: &AppContext) -> Result<()> {
        match self {
            Self::Workspace(id) => delete_workspace(core, id),
            Self::Repository { workspace, repo } => remove_repo(core, workspace, repo),
        }
    }
}

struct Prompt {
    target: Target,
    title: String,
    body: Vec<SharedString>,
    button: &'static str,
}

pub(crate) fn open_workspace(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    let Some(index) = view.workspace.filter(|_| view.catalog.editable) else {
        return;
    };
    let workspace = &view.catalog.workspaces[index];
    let prompt = Prompt {
        target: Target::Workspace(workspace.id.clone()),
        title: locale::commit_message("workspace", "deleteTitle")
            .replace("{{name}}", &workspace.name),
        body: vec![locale::commit_message("workspace", "deleteDescription").into()],
        button: locale::commit_message("action", "delete"),
    };
    show(owner, prompt, window, cx);
}

pub(crate) fn open_repository(
    owner: &Entity<Workbench>,
    workspace: &str,
    id: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    let Some(index) = view.workspace.filter(|_| view.catalog.editable) else {
        return;
    };
    let current = &view.catalog.workspaces[index];
    if current.id != workspace {
        return;
    }
    let Some(repo) = current.repos.iter().find(|repo| repo.id == id) else {
        return;
    };
    let name = Path::new(&repo.path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&repo.path);
    let prompt = Prompt {
        target: Target::Repository {
            workspace: workspace.to_owned(),
            repo: id.to_owned(),
        },
        title: locale::workspace("remove.title").replace("{{name}}", name),
        body: vec![
            locale::workspace("remove.path")
                .replace("{{path}}", &repo.path)
                .into(),
            locale::workspace("remove.refNote").into(),
            locale::workspace("remove.localNote").into(),
        ],
        button: locale::common("remove"),
    };
    show(owner, prompt, window, cx);
}

fn show(owner: &Entity<Workbench>, prompt: Prompt, window: &mut Window, cx: &mut App) {
    let title = prompt.title.clone();
    let core = owner.read(cx).catalog.context.clone();
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));
    let confirmation = cx.new(|_| Confirmation {
        owner: owner.downgrade(),
        prompt,
        core,
        submitting: false,
        closed: false,
        error: None,
    });
    let focus = cx.focus_handle();
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let pending = confirmation.read(cx).submitting;
        let cancel = confirmation.clone();
        let dismissed = confirmation.clone();
        let close = confirmation.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).submitting)
                .on_close(move |_, _, cx| {
                    dismissed.update(cx, |confirmation, _| confirmation.closed = true)
                }),
            window,
            title.clone(),
            0.9,
            480.,
            confirmation.clone(),
        )
        .title(
            div()
                .id("catalog-removal-heading")
                .role(Role::Heading)
                .track_focus(&focus)
                .flex()
                .items_center()
                .justify_between()
                .child(title.clone())
                .child(
                    gpui_kit::base::Button::new("close-catalog-removal")
                        .disabled(pending)
                        .accessibility_label(locale::label("Close", "关闭"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(crate::palette::secondary()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("x", 14.))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |confirmation, cx| confirmation.cancel(window, cx));
                        }),
                ),
        )
    });
}

struct Confirmation {
    owner: WeakEntity<Workbench>,
    prompt: Prompt,
    core: AppContext,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

impl Confirmation {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.submitting {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();

        let core = self.core.clone();
        let target = self.prompt.target.clone();
        let pending = target.clone();
        let owner = self.owner.clone();
        let operation = cx
            .background_executor()
            .spawn(async move { pending.remove(&core) });
        cx.spawn_in(window, async move |confirmation, cx| {
            match operation.await {
                Ok(()) => {
                    _ = cx.update(|window, cx| {
                        let removed_repository = matches!(&target, Target::Repository { .. });
                        _ = owner.update(cx, |owner, cx| match target {
                            Target::Workspace(id) => owner.workspace_removed(&id, cx),
                            Target::Repository { workspace, repo } => {
                                owner.repository_removed(&workspace, &repo, cx)
                            }
                        });
                        _ = confirmation
                            .update(cx, |confirmation, cx| confirmation.close(window, cx));
                        if removed_repository {
                            window.on_next_frame(move |window, _| {
                                // The first frame callback precedes drawing. Inspect the
                                // focus tree after the tab and dialog have left it.
                                window.on_next_frame(move |window, cx| {
                                    if !window.has_active_dialog(cx)
                                        && !window
                                            .focused(cx)
                                            .is_some_and(|focus| focus.is_rendered(window))
                                        && let Some(owner) = owner.upgrade()
                                    {
                                        owner.update(cx, |owner, cx| {
                                            owner.menu.focus_trigger(window, cx)
                                        });
                                    }
                                });
                            });
                        }
                    });
                }
                Err(error) => {
                    _ = confirmation.update_in(cx, |confirmation, _, cx| {
                        confirmation.submitting = false;
                        confirmation.error = Some(locale::app_error(&error));
                        cx.notify();
                    });
                }
            }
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

impl Render for Confirmation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(
                self.prompt
                    .body
                    .iter()
                    .cloned()
                    .map(|line| div().child(line)),
            )
            .when_some(self.error.as_ref(), |dialog, error| {
                dialog.child(
                    div()
                        .id("catalog-removal-error")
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
                            cx,
                            locale::commit_message("action", "cancel"),
                            !self.submitting,
                            cx.listener(|dialog, _, window, cx| dialog.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::danger(
                            cx,
                            ui::button(
                                cx,
                                self.prompt.button,
                                !self.submitting,
                                cx.listener(|dialog, _, window, cx| dialog.submit(window, cx)),
                            ),
                        )
                        .flex_1(),
                    ),
            )
    }
}
