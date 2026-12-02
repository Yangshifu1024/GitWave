//! Confirmation for sending one local branch to a configured remote.
use crate::{history::Repository, locale, repository::RepoView, ui};
use gitwave_core::{
    application::use_cases::selected_repo_path,
    domain::working_copy::WorkingCopy,
    infrastructure::git::remote::{ConfirmedPush, PushDestination, list_remotes, push_tip_tags},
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
    pub tags: bool,
    pub force: bool,
    pub confirmed: ConfirmedPush,
    pub destination: Option<PushDestination>,
}

type Submit = Box<dyn Fn(Request, &mut Window, &mut App)>;

struct BranchConfirmation {
    owner: WeakEntity<RepoView>,
    request: Option<Request>,
}

impl BranchConfirmation {
    fn can_submit(&self, cx: &App) -> bool {
        self.request.is_some()
            && self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).can_save_stash(cx))
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.request.take().is_some() {
            window.close_dialog(cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        if let Some(request) = self.request.take() {
            window.close_dialog(cx);
            _ = self
                .owner
                .update(cx, |view, cx| view.start_branch_push(request, window, cx));
        }
    }
}

pub(crate) fn open_branch(
    owner: Entity<RepoView>,
    request: Request,
    window: &mut Window,
    cx: &mut App,
) {
    let description = locale::branch_message(
        "push.confirmDescription",
        &[("name", &request.branch), ("remote", &request.remote)],
    );
    let heading = cx.focus_handle();
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let push = cx.focus_handle();
    let initial = heading.clone();
    let form = cx.new(|cx| {
        cx.observe_in(
            &owner,
            window,
            |form: &mut BranchConfirmation, owner, window, cx| {
                if !owner.read(cx).is_active() {
                    form.dismiss(window, cx);
                }
                cx.notify();
            },
        )
        .detach();
        BranchConfirmation {
            owner: owner.downgrade(),
            request: Some(request),
        }
    });
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let keyboard = form.clone();
        let closed = form.clone();
        let cancelled = form.clone();
        let accepted = form.clone();
        let (close_focus, cancel_focus, push_focus) = (close.clone(), cancel.clone(), push.clone());
        let enabled = form.read(cx).can_submit(cx);
        ui::ref_dialog_shell(cx, dialog, window)
            .title(ui::ref_dialog_heading(
                cx,
                "sidebar-push-title",
                locale::sync_dialog("pushTitle"),
                &heading,
                &close,
            ))
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if push_focus.is_focused(window) {
                    keyboard.update(cx, |form, cx| form.submit(window, cx));
                    false
                } else {
                    close_focus.is_focused(window) || cancel_focus.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| closed.update(cx, |form, _| form.request = None))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(description.clone()),
            )
            .footer(ui::ref_dialog_footer(
                ui::button(
                    cx,
                    locale::branches("cancel"),
                    true,
                    move |_, window, cx| {
                        cancelled.update(cx, |form, cx| form.dismiss(window, cx));
                    },
                )
                .track_focus(&cancel),
                ui::primary(
                    cx,
                    ui::button(
                        cx,
                        locale::sync_dialog("push"),
                        enabled,
                        move |_, window, cx| {
                            accepted.update(cx, |form, cx| form.submit(window, cx));
                        },
                    ),
                )
                .track_focus(&push),
            ))
    });
    initial.focus(window, cx);
}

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
    let remote = copy
        .upstream
        .as_deref()
        .and_then(|name| name.split_once('/'))
        .map(|(remote, _)| remote)
        .unwrap_or("origin")
        .to_owned();
    let state = cx.new(|cx| {
        let remotes = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec![remote.clone()]),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        cx.subscribe(&remotes, |form: &mut Form, _, event, cx| {
            if let SelectEvent::Confirm(Some(remote)) = event {
                form.request.remote = remote.clone();
                cx.notify();
            }
        })
        .detach();
        Form {
            request: Request {
                remote,
                branch: copy.branch.clone(),
                tags: false,
                force: false,
                confirmed: ConfirmedPush {
                    tip: copy.sha.clone(),
                    tags: Vec::new(),
                },
                destination: None,
            },
            remotes,
            submit: Some(Box::new(submit)),
            cancel: cancel.clone(),
            confirm: confirm.clone(),
        }
    });
    let initial = heading.clone();
    let form = state.clone();
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let accepted = form.clone();
        let dismissed = form.clone();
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
                            .id("push-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(locale::sync_dialog("pushTitle")),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if confirm.is_focused(window) {
                    accepted.update(cx, |form, cx| form.confirm(window, cx));
                    false
                } else {
                    close.is_focused(window) || cancel.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| {
                dismissed.update(cx, |form, _| {
                    form.submit = None;
                })
            })
            .child(form.clone())
    });
    initial.focus(window, cx);
    let tip = copy.sha.clone();
    state.update(cx, |_, cx| {
        let options = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            let remotes = list_remotes(&repo).unwrap_or_default();
            let tags = push_tip_tags(&repo, &tip).unwrap_or_default();
            Ok::<_, gitwave_core::domain::error::AppError>((remotes, tags))
        });
        cx.spawn_in(window, async move |owner, cx| {
            if let Ok((remotes, tags)) = options.await {
                _ = owner.update_in(cx, |form, window, cx| {
                    if form.submit.is_none() {
                        return;
                    }
                    if !remotes.is_empty() {
                        let index = remotes
                            .iter()
                            .position(|name| name == &form.request.remote)
                            .unwrap_or(0);
                        form.request.remote = remotes[index].clone();
                        form.remotes.update(cx, |state, cx| {
                            state.set_items(SearchableVec::new(remotes), window, cx);
                            state.set_selected_index(Some(IndexPath::new(index)), window, cx);
                        });
                    }
                    form.request.confirmed.tags = tags;
                    cx.notify();
                });
            }
        })
        .detach();
    });
}

struct Form {
    request: Request,
    remotes: Entity<SelectState<SearchableVec<String>>>,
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
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = locale::sync_dialog;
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
        let tip_tags = &self.request.confirmed.tags;
        let tags = if tip_tags.is_empty() {
            text("pushCommitTags").to_owned()
        } else {
            let names: Vec<&str> = tip_tags.iter().map(|tag| tag.name.as_str()).collect();
            text("pushCommitTagsWithTip").replace("{{tag}}", &names.join(", "))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(text("pushDescription")),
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
                        text("remote"),
                        Select::new(&self.remotes)
                            .accessibility_label(text("remote"))
                            .w_full()
                            .h(px(36.))
                            .rounded(px(6.))
                            .bg(rgb(crate::palette::canvas()))
                            .text_size(px(13.))
                            .into_any_element(),
                    ))
                    .child(field(
                        text("branch"),
                        div()
                            .h(px(20.))
                            .truncate()
                            .child(self.request.branch.clone())
                            .into_any_element(),
                    ))
                    .child(field(
                        text("to"),
                        div()
                            .h(px(20.))
                            .truncate()
                            .child(format!("{}/{}", self.request.remote, self.request.branch))
                            .into_any_element(),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(12.))
                    .bg(rgb(crate::palette::canvas()))
                    .child(
                        ui::checkbox(
                            cx,
                            "push-tags",
                            tags,
                            self.request.tags,
                            cx.listener(|form, checked: &bool, _, cx| {
                                form.request.tags = *checked;
                                cx.notify();
                            }),
                        )
                        .disabled(tip_tags.is_empty())
                        .when(tip_tags.is_empty(), |checkbox| checkbox.opacity(0.45)),
                    )
                    .child(ui::checkbox(
                        cx,
                        "force-push",
                        text("forcePush"),
                        self.request.force,
                        cx.listener(|form, checked: &bool, _, cx| {
                            form.request.force = *checked;
                            cx.notify();
                        }),
                    )),
            )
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
                            cx.listener(|form, _, window, cx| {
                                form.submit = None;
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
                                locale::sync_dialog("push"),
                                true,
                                cx.listener(|form, _, window, cx| form.confirm(window, cx)),
                            ),
                        )
                        .track_focus(&self.confirm)
                        .flex_1(),
                    ),
            )
    }
}
