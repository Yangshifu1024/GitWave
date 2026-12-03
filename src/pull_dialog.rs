//! Pull confirmation and remote-selection controls for one repository.
use crate::{history::Repository, locale, ui};
use gitwave_core::{
    application::use_cases::selected_repo_path,
    domain::{branch::BranchKind, working_copy::WorkingCopy},
    infrastructure::git::{history::list_branches, remote::list_remotes},
};
use gpui_kit::{
    component::{
        IndexPath, WindowExt,
        dialog::DialogButtonProps,
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    prelude::*,
    *,
};

#[derive(Clone)]
pub struct Request {
    pub remote: String,
    pub branch: String,
    pub destination: String,
    pub rebase: bool,
    pub stash: bool,
}

impl Request {
    fn from_working_copy(copy: &WorkingCopy) -> Self {
        let (remote, branch) = copy
            .upstream
            .as_deref()
            .and_then(|upstream| upstream.split_once('/'))
            .unwrap_or(("origin", &copy.branch));
        Self {
            remote: remote.to_owned(),
            branch: branch.to_owned(),
            destination: copy.branch.clone(),
            rebase: false,
            stash: false,
        }
    }
}

type Options = SelectState<SearchableVec<String>>;
type Submit = Box<dyn Fn(Request, &mut Window, &mut App)>;

pub fn open(
    target: Repository,
    copy: &WorkingCopy,
    window: &mut Window,
    cx: &mut App,
    submit: impl Fn(Request, &mut Window, &mut App) + 'static,
) {
    let heading = cx.focus_handle();
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let confirm = cx.focus_handle();
    let state = cx.new(|cx| {
        let request = Request::from_working_copy(copy);
        let remote = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec![request.remote.clone()]),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let branch = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec![format!("{}/{}", request.remote, request.branch)]),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        cx.subscribe_in(&remote, window, |v: &mut Form, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(remote)) = event {
                v.request.remote = remote.clone();
                v.update_branches(window, cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&branch, |v: &mut Form, _, event, _| {
            if let SelectEvent::Confirm(Some(branch)) = event
                && let Some(branch) = branch.strip_prefix(&format!("{}/", v.request.remote))
            {
                v.request.branch = branch.to_owned();
            }
        })
        .detach();
        Form {
            request,
            remotes: remote,
            branches: branch,
            remote_branches: Vec::new(),
            submit: Some(Box::new(submit)),
            cancel: cancel.clone(),
            confirm: confirm.clone(),
        }
    });
    let initial = heading.clone();
    let form = state.clone();
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let submitted = form.clone();
        let closed = form.clone();
        let (close, cancel, confirm) = (close.clone(), cancel.clone(), confirm.clone());
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .rounded(px(12.))
            .bg(rgb(crate::palette::elevated()))
            .border_color(rgb(crate::palette::border()))
            .close_button(false)
            .title(
                div()
                    .track_focus(&heading)
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("pull-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(locale::sync_dialog("pullTitle")),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if confirm.is_focused(window) {
                    submitted.update(cx, |v, cx| v.confirm(window, cx));
                    false
                } else {
                    close.is_focused(window) || cancel.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| {
                closed.update(cx, |v, _| {
                    v.submit = None;
                })
            })
            .child(form.clone())
    });
    initial.focus(window, cx);
    state.update(cx, |_, cx| {
        let options = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            let remotes = list_remotes(&repo)?;
            let branches = list_branches(&repo)?
                .into_iter()
                .filter(|branch| branch.kind == BranchKind::Remote)
                .map(|branch| branch.name)
                .collect::<Vec<_>>();
            Ok::<_, gitwave_core::domain::error::AppError>((remotes, branches))
        });
        cx.spawn_in(window, async move |owner, cx| {
            if let Ok((remotes, branches)) = options.await {
                _ = owner.update_in(cx, |v, window, cx| {
                    if v.submit.is_none() {
                        return;
                    }
                    if !remotes.is_empty() {
                        let selected = remotes
                            .iter()
                            .position(|r| r == &v.request.remote)
                            .unwrap_or(0);
                        v.request.remote = remotes[selected].clone();
                        v.remotes.update(cx, |remote, cx| {
                            remote.set_items(SearchableVec::new(remotes), window, cx);
                            remote.set_selected_index(Some(IndexPath::new(selected)), window, cx);
                        });
                    }
                    v.remote_branches = branches;
                    v.update_branches(window, cx);
                });
            }
        })
        .detach();
    });
}

struct Form {
    request: Request,
    remotes: Entity<Options>,
    branches: Entity<Options>,
    remote_branches: Vec<String>,
    submit: Option<Submit>,
    cancel: FocusHandle,
    confirm: FocusHandle,
}

impl Form {
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(submit) = self.submit.take() {
            window.close_dialog(cx);
            submit(self.request.clone(), window, cx);
        }
    }

    fn update_branches(&self, window: &mut Window, cx: &mut App) {
        let prefix = format!("{}/", self.request.remote);
        let current = format!("{prefix}{}", self.request.branch);
        let mut choices: Vec<_> = self
            .remote_branches
            .iter()
            .filter(|b| b.starts_with(&prefix))
            .cloned()
            .collect();
        let selected = choices
            .iter()
            .position(|b| b == &current)
            .unwrap_or_else(|| {
                choices.insert(0, current);
                0
            });
        self.branches.update(cx, |list, cx| {
            list.set_items(SearchableVec::new(choices), window, cx);
            list.set_selected_index(Some(IndexPath::new(selected)), window, cx);
        });
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = |label, content: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(content))
        };
        let select = |state: &Entity<Options>, label| {
            Select::new(state)
                .accessibility_label(label)
                .w_full()
                .h(px(36.))
                .rounded(px(6.))
                .bg(rgb(crate::palette::canvas()))
                .text_size(px(13.))
                .into_any_element()
        };
        let row = |name: &'static str| locale::sync_dialog(name);
        let checkboxes = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(12.))
            .bg(rgb(crate::palette::canvas()))
            .child(ui::checkbox(
                cx,
                "pull-rebase",
                row("rebaseInstead"),
                self.request.rebase,
                cx.listener(|v, checked: &bool, _, cx| {
                    v.request.rebase = *checked;
                    cx.notify();
                }),
            ))
            .child(ui::checkbox(
                cx,
                "pull-stash",
                row("stashAndReapply"),
                self.request.stash,
                cx.listener(|v, checked: &bool, _, cx| {
                    v.request.stash = *checked;
                    cx.notify();
                }),
            ));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(row("pullDescription")),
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
                    .child(field(row("remote"), select(&self.remotes, row("remote"))))
                    .child(field(row("branch"), select(&self.branches, row("branch"))))
                    .child(field(
                        row("into"),
                        div()
                            .h(px(20.))
                            .truncate()
                            .child(self.request.destination.clone())
                            .into_any_element(),
                    )),
            )
            .child(checkboxes)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt_3()
                    .child(
                        ui::button(
                            cx,
                            locale::auth_prompt("cancel"),
                            true,
                            cx.listener(|v, _, window, cx| {
                                v.submit = None;
                                window.close_dialog(cx);
                            }),
                        )
                        .track_focus(&self.cancel)
                        .w(relative(0.31))
                        .flex_none(),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                row("pull"),
                                true,
                                cx.listener(|v, _, window, cx| v.confirm(window, cx)),
                            ),
                        )
                        .track_focus(&self.confirm)
                        .flex_1(),
                    ),
            )
    }
}
