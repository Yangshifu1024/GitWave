//! Create a linked worktree from the repository selected when the form opens.
use crate::{
    Workbench, history::Repository, history::icon, locale, repository::RepoView, status, ui,
};
use gitwave_core::{
    application::use_cases::{add_worktree_in_repo, selected_repo_path},
    domain::branch::BranchKind,
    infrastructure::git::history::list_branches,
};
use gpui_kit::{
    component::{
        IndexPath, WindowExt,
        input::{Input, InputEvent, InputState},
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    prelude::*,
    *,
};
use std::cell::Cell;

actions!(worktree_dialog, [CreateWorktree]);

pub(crate) fn from_menu(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let Some(repo) = owner.read(cx).active_repo().cloned() else {
        return;
    };
    repo.update(cx, |view, cx| view.open_worktree(window, cx));
}

pub(crate) fn open(
    target: Repository,
    current_branch: Option<String>,
    owner: WeakEntity<RepoView>,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let form = cx.new(|cx| Form::new(target, current_branch, owner, window, cx));
    let focus = form.read(cx).name.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    let loaded = form.clone();
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let busy = form.read(cx).submitting;
        let cancel = form.clone();
        let dismissed = form.clone();
        let close = form.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).submitting)
                .on_close(move |_, _, cx| dismissed.update(cx, |form, _| form.closed = true)),
            window,
            text("createTitle"),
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
                        .id("create-worktree-title")
                        .role(Role::Heading)
                        .child(text("createTitle")),
                )
                .child(
                    gpui_kit::base::Button::new("close-create-worktree")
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
                            close.update(cx, |form, cx| form.cancel(window, cx))
                        }),
                ),
        )
    });
    loaded.update(cx, |form, cx| form.load_branches(window, cx));
}

fn text(key: &str) -> &'static str {
    locale::commit_message("worktree", key)
}

struct PickedPath {
    path: String,
    display: String,
}

impl PickedPath {
    fn new(path: &str) -> Self {
        let display = path
            .replace('\t', "\\t")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        Self {
            path: path.to_owned(),
            display,
        }
    }
}

type Starts = SelectState<SearchableVec<String>>;

struct Form {
    target: Repository,
    owner: WeakEntity<RepoView>,
    start: String,
    start_touched: bool,
    starts: Entity<Starts>,
    name: Entity<InputState>,
    location: Entity<InputState>,
    picked_path: Option<PickedPath>,
    browsing: bool,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

impl Form {
    fn new(
        target: Repository,
        current_branch: Option<String>,
        owner: WeakEntity<RepoView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let start = current_branch.unwrap_or_default();
        let initial = if start.is_empty() {
            vec!["HEAD".to_owned()]
        } else {
            vec![start.clone()]
        };
        let starts = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(initial),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        cx.subscribe(&starts, |form: &mut Form, _, event, cx| {
            if let SelectEvent::Confirm(Some(branch)) = event
                && !form.submitting
            {
                form.start = branch.clone();
                form.start_touched = true;
                form.error = None;
                cx.notify();
            }
        })
        .detach();
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("branchNamePlaceholder")));
        let location =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("locationPlaceholder")));
        cx.subscribe_in(&name, window, |form, _, event: &InputEvent, window, cx| {
            form.on_input(event, window, cx);
        })
        .detach();
        cx.subscribe_in(
            &location,
            window,
            |form, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    form.picked_path
                        .take_if(|picked| picked.display != value.as_str());
                }
                form.on_input(event, window, cx);
            },
        )
        .detach();
        Self {
            target,
            owner,
            start,
            start_touched: false,
            starts,
            name,
            location,
            picked_path: None,
            browsing: false,
            submitting: false,
            closed: false,
            error: None,
        }
    }

    fn on_input(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::PressEnter { .. } if self.can_submit(cx) => self.submit(window, cx),
            InputEvent::Change => {
                self.error = None;
                cx.notify();
            }
            _ => {}
        }
    }

    fn location_value(&self, value: &str) -> String {
        self.picked_path
            .as_ref()
            .filter(|picked| picked.display == value)
            .map_or_else(
                || value.trim_matches(locale::web_whitespace).to_owned(),
                |picked| picked.path.clone(),
            )
    }

    fn can_submit(&self, cx: &App) -> bool {
        !self.closed
            && !self.submitting
            && !self.browsing
            && !self
                .name
                .read(cx)
                .value()
                .trim_matches(locale::web_whitespace)
                .is_empty()
            && !self
                .location_value(&self.location.read(cx).value())
                .is_empty()
    }

    fn load_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.target.clone();
        let options = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            let head = repo
                .head()
                .ok()
                .and_then(|head| head.shorthand().ok().map(str::to_string))
                .filter(|name| !matches!(name.as_str(), "HEAD" | "(detached)" | "(unborn)"));
            let branches = list_branches(&repo)?
                .into_iter()
                .filter(|branch| branch.kind == BranchKind::Local)
                .map(|branch| branch.name)
                .collect::<Vec<_>>();
            Ok::<_, gitwave_core::domain::error::AppError>((branches, head))
        });
        cx.spawn_in(window, async move |form, cx| {
            if let Ok((branches, head)) = options.await {
                _ = form.update_in(cx, |form, window, cx| {
                    form.apply_branches(branches, head, window, cx);
                });
            }
        })
        .detach();
    }

    fn apply_branches(
        &mut self,
        mut choices: Vec<String>,
        head: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closed {
            return;
        }
        if !self.start_touched && self.start.is_empty() {
            self.start = head
                .filter(|name| choices.iter().any(|branch| branch == name))
                .or_else(|| choices.first().cloned())
                .unwrap_or_else(|| "HEAD".to_owned());
        }
        if self.start.is_empty() {
            self.start = "HEAD".to_owned();
        }
        if !choices.iter().any(|branch| branch == &self.start) {
            choices.insert(0, self.start.clone());
        }
        let selected = choices
            .iter()
            .position(|branch| branch == &self.start)
            .unwrap_or(0);
        self.starts.update(cx, |list, cx| {
            list.set_items(SearchableVec::new(choices), window, cx);
            list.set_selected_index(Some(IndexPath::new(selected)), window, cx);
        });
        cx.notify();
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
            prompt: Some(locale::menu("repository.worktreeNew.text").into()),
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
                        if let Some(path) = paths.first().and_then(|path| path.to_str()) {
                            let picked = PickedPath::new(path);
                            form.location.update(cx, |input, cx| {
                                input.set_value(picked.display.clone(), window, cx)
                            });
                            form.picked_path = Some(picked);
                        } else {
                            form.error = Some(
                                locale::label(
                                    "The selected folder path could not be read",
                                    "所选目录路径无法读取",
                                )
                                .into(),
                            );
                        }
                    }
                    Ok(None) => {}
                    Err(error) => form.error = Some(error),
                }
                form.location.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        let name = self
            .name
            .read(cx)
            .value()
            .trim_matches(locale::web_whitespace)
            .to_owned();
        let location = self.location_value(&self.location.read(cx).value());
        let start = self.start.trim();
        let start_point = if start.is_empty() {
            None
        } else {
            Some(start.to_owned())
        };
        self.submitting = true;
        self.error = None;
        cx.notify();
        let target = self.target.clone();
        let owner = self.owner.clone();
        let created_name = name.clone();
        let operation = cx.background_executor().spawn(async move {
            add_worktree_in_repo(
                &target.core,
                &target.workspace,
                &target.repo,
                name.clone(),
                location,
                name,
                true,
                start_point,
            )
        });
        cx.spawn_in(window, async move |form, cx| {
            let result = operation.await;
            _ = cx.update(|window, cx| match result {
                Ok(_) => {
                    status::notice(text("created").replace("{{name}}", &created_name), true, cx);
                    _ = owner.update(cx, |repo, cx| repo.note_worktree_created(cx));
                    _ = form.update(cx, |form, cx| form.close(window, cx));
                }
                Err(error) => {
                    _ = form.update(cx, |form, cx| {
                        form.submitting = false;
                        form.error = Some(locale::app_error(&error));
                        form.name.read(cx).focus_handle(cx).focus(window, cx);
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

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.can_submit(cx);
        let browse = locale::label("Browse for directory", "浏览目录");
        let field = |label: &'static str, content: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(label),
                )
                .child(content)
        };
        div()
            .id("create-worktree")
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(text("createDescription")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(12.))
                    .bg(rgb(crate::palette::canvas()))
                    .text_size(px(13.25))
                    .child(field(
                        text("startFrom"),
                        Select::new(&self.starts)
                            .accessibility_label(text("startFrom"))
                            .w_full()
                            .h(px(36.))
                            .rounded(px(6.))
                            .bg(rgb(crate::palette::elevated()))
                            .text_size(px(13.))
                            .into_any_element(),
                    ))
                    .child(field(
                        text("branchName"),
                        Input::new(&self.name)
                            .disabled(self.submitting)
                            .aria_label(text("branchName"))
                            .into_any_element(),
                    ))
                    .child(field(
                        locale::commit_message("repo", "location"),
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div().min_w_0().flex_1().child(
                                    Input::new(&self.location)
                                        .disabled(self.submitting)
                                        .aria_label(locale::commit_message("repo", "location")),
                                ),
                            )
                            .child(
                                gpui_kit::base::Button::new("browse-worktree-directory")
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
                            )
                            .into_any_element(),
                    )),
            )
            .when_some(self.error.clone(), |body, error| {
                body.child(
                    div()
                        .id("create-worktree-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error),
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
                            cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                        )
                        .w(relative(0.3)),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                locale::commit_message("action", "create"),
                                ready,
                                cx.listener(|form, _, window, cx| form.submit(window, cx)),
                            ),
                        )
                        .flex_1(),
                    ),
            )
    }
}
