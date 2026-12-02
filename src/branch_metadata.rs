//! Local branch metadata dialogs, tied to the branch selected in the sidebar.
use crate::{branch_panel::Panel, history::Repository, locale, status, ui};
use gitwave_core::{
    application::{
        branch_create::{CreatePlan, create_prepared, prepare_create},
        branch_delete::{
            BranchRemoteDeletePlans, DeletePlan, delete_prepared, prepare_branch_remote_deletions,
            prepare_delete,
        },
        branch_rename::{RenamePlan, prepare_rename, rename_prepared},
        branch_tracking::{TrackingPlan, keep_tracking, prepare_tracking, set_tracking},
    },
    domain::error::{AppError, Result},
    infrastructure::git::{credentials::CredentialStorageOutcome, remote::CancelFlag},
};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogButtonProps,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::sync::{Arc, atomic::Ordering};

mod delete;
mod remote_batch;
mod upstreams;
use upstreams::{Choice, Upstreams};

pub fn init(cx: &mut App) {
    upstreams::init(cx);
}

pub enum Kind {
    Create { tip: String },
    Rename,
    Tracking,
    Delete,
}

pub enum Plan {
    Name(NamePlan),
    Tracking(TrackingPlan),
    Delete(Arc<Deletion>),
}

pub struct Deletion {
    local: DeletePlan,
    remote: Option<BranchRemoteDeletePlans>,
}

impl Deletion {
    fn can_delete_all(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(BranchRemoteDeletePlans::can_delete_all)
    }
}

pub enum NamePlan {
    Create { plan: CreatePlan, base: String },
    Rename(RenamePlan),
}

impl NamePlan {
    fn title(&self) -> String {
        match self {
            Self::Create { base, .. } => {
                locale::branch_message("newBranch.title", &[("name", base)])
            }
            Self::Rename(_) => locale::branches("rename.title").to_owned(),
        }
    }
}

impl Kind {
    pub fn prepare(self, target: &Repository, name: &str) -> Result<Plan> {
        let Repository {
            core,
            workspace,
            repo,
        } = target;
        match self {
            Self::Create { tip } => prepare_create(core, workspace, repo, &tip).map(|plan| {
                Plan::Name(NamePlan::Create {
                    plan,
                    base: name.into(),
                })
            }),
            Self::Rename => prepare_rename(core, workspace, repo, name)
                .map(|plan| Plan::Name(NamePlan::Rename(plan))),
            Self::Tracking => prepare_tracking(core, workspace, repo, name).map(Plan::Tracking),
            Self::Delete => {
                let local = prepare_delete(core, workspace, repo, name)?;
                let remote = prepare_branch_remote_deletions(core, &local).ok();
                Ok(Plan::Delete(Arc::new(Deletion { local, remote })))
            }
        }
    }
}

#[derive(Clone)]
pub(crate) enum Request {
    Name(Arc<NamePlan>, String),
    Tracking(Arc<TrackingPlan>, Choice),
    Delete(Arc<Deletion>, bool),
}

#[derive(Default)]
pub(crate) struct WriteOutcome {
    remote_deleted: bool,
    remote_cancelled: bool,
    remote_error: Option<AppError>,
    credential_storage: Option<CredentialStorageOutcome>,
}

impl WriteOutcome {
    pub fn is_partial(&self) -> bool {
        self.remote_cancelled || self.remote_error.is_some()
    }
}

impl Request {
    pub fn apply(&self, target: &Repository) -> Result<WriteOutcome> {
        match self {
            Self::Name(plan, name) => match plan.as_ref() {
                NamePlan::Create { plan, .. } => create_prepared(&target.core, plan, name),
                NamePlan::Rename(plan) => rename_prepared(&target.core, plan, name),
            },
            Self::Tracking(plan, Choice::Keep) => keep_tracking(&target.core, plan),
            Self::Tracking(plan, Choice::Clear) => set_tracking(&target.core, plan, None),
            Self::Tracking(plan, Choice::Remote(name)) => {
                set_tracking(&target.core, plan, Some(name))
            }
            Self::Delete(plan, _) => delete_prepared(&target.core, &plan.local),
        }
        .map(|()| WriteOutcome::default())
    }

    pub fn renamed(&self) -> Option<(&str, &str)> {
        if let Self::Name(plan, name) = self
            && let NamePlan::Rename(plan) = plan.as_ref()
        {
            return Some((plan.local_name(), name));
        }
        None
    }

    pub fn deleted(&self) -> Option<&str> {
        match self {
            Self::Delete(plan, _) => Some(plan.local.local_name()),
            _ => None,
        }
    }

    fn success(&self, outcome: &WriteOutcome) -> String {
        match self {
            Self::Name(plan, name) => match plan.as_ref() {
                NamePlan::Create { base, .. } => {
                    locale::branch_message("newBranch.created", &[("name", name), ("base", base)])
                }
                NamePlan::Rename(plan) => locale::branch_message(
                    "rename.done",
                    &[("old", plan.local_name()), ("name", name)],
                ),
            },
            Self::Tracking(plan, choice) => match choice {
                Choice::Keep => Self::tracked(plan, plan.current_upstream().unwrap_or_default()),
                Choice::Remote(upstream) => Self::tracked(plan, upstream),
                Choice::Clear => {
                    locale::branches("tracking.cleared").replace("{{name}}", plan.local_name())
                }
            },
            Self::Delete(plan, _) => locale::branch_message(
                if outcome.remote_deleted && outcome.remote_error.is_none() {
                    "deleteDialog.deletedWithRemote"
                } else {
                    "deleteDialog.deleted"
                },
                &[("name", plan.local.local_name())],
            ),
        }
    }

    fn tracked(plan: &TrackingPlan, upstream: &str) -> String {
        locale::branch_message(
            "tracking.done",
            &[("name", plan.local_name()), ("upstream", upstream)],
        )
    }
}

enum Field {
    Name {
        plan: Arc<NamePlan>,
        input: Entity<InputState>,
    },
    Tracking {
        plan: Arc<TrackingPlan>,
        upstreams: Entity<Upstreams>,
    },
    Delete {
        plan: Arc<Deletion>,
        checked: bool,
        checkbox: FocusHandle,
    },
}

struct Form {
    panel: WeakEntity<Panel>,
    field: Field,
    scope: FocusHandle,
    heading: FocusHandle,
    close: FocusHandle,
    cancel: FocusHandle,
    confirm: FocusHandle,
    open: bool,
    writing: bool,
    authentication: Option<crate::fetch_auth::Prompt>,
    remote_cancel: Option<CancelFlag>,
    error: Option<String>,
}

pub fn open(panel: &Entity<Panel>, plan: Plan, window: &mut Window, cx: &mut App) {
    let title = match &plan {
        Plan::Name(plan) => plan.title(),
        Plan::Tracking(plan) => {
            locale::branches("tracking.title").replace("{{name}}", plan.local_name())
        }
        Plan::Delete(_) => locale::branches("deleteDialog.title").to_owned(),
    };
    let heading = cx.focus_handle();
    let close = cx.focus_handle();
    let form = cx.new(|cx| {
        let field = match plan {
            Plan::Name(plan) => {
                let input = cx.new(|cx| {
                    let input = InputState::new(window, cx);
                    match &plan {
                        NamePlan::Create { .. } => {
                            input.placeholder(locale::branches("newBranch.placeholder"))
                        }
                        NamePlan::Rename(plan) => input.default_value(plan.local_name().to_owned()),
                    }
                });
                cx.subscribe_in(
                    &input,
                    window,
                    |form: &mut Form, _, event, window, cx| match event {
                        InputEvent::PressEnter { .. } => form.submit(window, cx),
                        InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
                    },
                )
                .detach();
                Field::Name {
                    plan: Arc::new(plan),
                    input,
                }
            }
            Plan::Tracking(plan) => {
                let upstreams = cx.new(|cx| {
                    Upstreams::new(
                        plan.remote_branches().map(str::to_owned),
                        plan.current_upstream(),
                        plan.current_is_remote(),
                        cx,
                    )
                });
                Field::Tracking {
                    plan: Arc::new(plan),
                    upstreams,
                }
            }
            Plan::Delete(plan) => {
                let checkbox = cx.focus_handle();
                cx.on_focus(&checkbox, window, |_: &mut Form, _, cx| cx.notify())
                    .detach();
                cx.on_blur(&checkbox, window, |_: &mut Form, _, cx| cx.notify())
                    .detach();
                Field::Delete {
                    plan,
                    checked: false,
                    checkbox,
                }
            }
        };
        cx.observe_in(panel, window, |form: &mut Form, panel, window, cx| {
            if form.open && !panel.read(cx).is_active() {
                let switched = window.focused(cx).filter(|focus| {
                    form.authentication.is_none()
                        && !form.scope.contains_focused(window, cx)
                        && *focus != form.close
                        && *focus != form.heading
                });
                form.close(window, cx);
                if let Some(focus) = switched {
                    focus.focus(window, cx);
                }
            }
        })
        .detach();
        Form {
            panel: panel.downgrade(),
            field,
            scope: cx.focus_handle(),
            heading: heading.clone(),
            close: close.clone(),
            cancel: cx.focus_handle(),
            confirm: cx.focus_handle(),
            open: true,
            writing: false,
            authentication: None,
            remote_cancel: None,
            error: None,
        }
    });
    let initial = match &form.read(cx).field {
        Field::Name { input, .. } => input.read(cx).focus_handle(cx),
        Field::Tracking { .. } | Field::Delete { .. } => heading.clone(),
    };
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let enter = form.clone();
        let dismissed = form.clone();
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
                    .min_h(px(24.))
                    .child(
                        div()
                            .id("branch-metadata-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .pr(px(40.))
                            .child(title.clone()),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                enter.update(cx, |form, cx| {
                    if form.confirm.is_focused(window) && form.can_confirm(cx) {
                        form.submit(window, cx);
                    }
                    form.cancel.is_focused(window) || form.close.is_focused(window)
                })
            }))
            .on_close(move |_, _, cx| {
                dismissed.update(cx, |form, _| {
                    form.cancel_remote_work();
                    form.open = false;
                });
            })
            .child(form.clone())
    });
    initial.focus(window, cx);
}

impl Form {
    fn cancel_remote_work(&self) {
        if let Some(cancel) = &self.remote_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        if let Some(prompt) = self.authentication.take() {
            window.defer(cx, move |window, cx| {
                prompt.cancel(window, cx);
                window.close_dialog(cx);
            });
        } else {
            window.close_dialog(cx);
        }
    }

    fn can_confirm(&self, cx: &App) -> bool {
        !self.writing
            && match &self.field {
                Field::Name { plan, input } => {
                    let value = input.read(cx).value();
                    let name = value.trim_matches(locale::web_whitespace);
                    !name.is_empty()
                        && !matches!(
                            plan.as_ref(), NamePlan::Rename(rename) if name == rename.local_name()
                        )
                }
                Field::Tracking { .. } | Field::Delete { .. } => true,
            }
    }

    fn set_picker_disabled(&self, disabled: bool, cx: &mut App) {
        if let Field::Tracking { upstreams, .. } = &self.field {
            upstreams.update(cx, |picker, cx| picker.set_disabled(disabled, cx));
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing || !self.open {
            return;
        }
        let request = match &self.field {
            Field::Name { plan, input } => {
                let value = input.read(cx).value();
                let name = value.trim_matches(locale::web_whitespace);
                if name.is_empty() {
                    return;
                }
                Request::Name(plan.clone(), name.to_owned())
            }
            Field::Tracking { plan, upstreams } => {
                Request::Tracking(plan.clone(), upstreams.read(cx).choice())
            }
            Field::Delete { plan, checked, .. } => {
                Request::Delete(plan.clone(), *checked && plan.can_delete_all())
            }
        };
        let Some((target, task)) = self
            .panel
            .update(cx, |panel, cx| {
                panel.start_metadata_write(request.clone(), cx)
            })
            .ok()
            .flatten()
        else {
            return;
        };
        self.writing = true;
        self.error = None;
        self.set_picker_disabled(true, cx);
        cx.notify();
        let delete_remote = matches!(request, Request::Delete(_, true));
        let cancel = if delete_remote {
            status::begin_sync(locale::sync("deletingBranch").into(), cx)
        } else {
            None
        };
        self.remote_cancel = cancel.clone();

        let panel = self.panel.clone();
        cx.spawn_in(window, async move |owner, cx| {
            let mut result = task.await;
            if let Some(cancel) = cancel {
                if let Ok(outcome) = &mut result {
                    remote_batch::execute(&target, &request, outcome, &cancel, &owner, cx).await;
                }
                _ = cx.update(|_, cx| status::end_sync(cx));
            } else if delete_remote && let Ok(outcome) = &mut result {
                outcome.remote_cancelled = true;
            }
            let notice = match &result {
                Ok(outcome) => {
                    let mut parts = vec![request.success(outcome)];
                    if outcome.remote_cancelled {
                        parts.push(locale::sync("cancelled").to_owned());
                    }
                    if let Some(error) = &outcome.remote_error {
                        parts.push(locale::app_error(error));
                    }
                    let credential_notice = match outcome.credential_storage {
                        Some(CredentialStorageOutcome::Fallback) => Some("credentialFallback"),
                        Some(CredentialStorageOutcome::Failed) => Some("credentialSaveFailed"),
                        _ => None,
                    };
                    if let Some(key) = credential_notice {
                        parts.push(locale::sync(key).to_owned());
                    }
                    let success = outcome.remote_error.is_none()
                        && !matches!(
                            outcome.credential_storage,
                            Some(CredentialStorageOutcome::Failed)
                        );
                    Some((
                        parts.join(" · "),
                        success,
                        outcome.remote_cancelled && success,
                    ))
                }
                Err(error) if matches!(request, Request::Tracking(..) | Request::Delete(..)) => {
                    Some((locale::app_error(error), false, false))
                }
                Err(_) => None,
            };
            _ = owner.update_in(cx, |form, window, cx| {
                form.writing = false;
                form.remote_cancel = None;
                form.set_picker_disabled(false, cx);
                if form.open {
                    match &result {
                        Ok(_) => form.close(window, cx),
                        Err(error)
                            if matches!(request, Request::Name(..) | Request::Delete(..)) =>
                        {
                            form.error = Some(locale::app_error(error));
                        }
                        Err(_) => {}
                    }
                }
                cx.notify();
            });
            _ = cx.update(|window, cx| {
                _ = panel.update(cx, |panel, cx| {
                    panel.finish_metadata_write(&request, &result, window, cx);
                    if panel.is_active()
                        && let Some((message, success, cancelled)) = notice
                    {
                        if cancelled {
                            status::inform(message, cx);
                        } else {
                            status::notice(message, success, cx);
                        }
                    }
                });
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controls = div()
            .rounded(px(12.))
            .bg(rgb(crate::palette::canvas()))
            .p_3();
        let mut body = div().track_focus(&self.scope).flex().flex_col().pt(px(3.));
        let confirm = match &self.field {
            Field::Name { plan, input } => {
                let (label, confirm) = match plan.as_ref() {
                    NamePlan::Create { .. } => {
                        body = body.child(description(
                            locale::branches("newBranch.description").into(),
                        ));
                        ("newBranch.placeholder", "newBranch.create")
                    }
                    NamePlan::Rename(_) => ("rename.title", "rename.confirm"),
                };
                let focused = input.read(cx).focus_handle(cx).is_focused(window);
                let border = if self.error.is_some() {
                    0xff383c
                } else if focused {
                    crate::palette::accent()
                } else {
                    crate::palette::border_default()
                };
                let input = Input::new(input)
                    .aria_label(locale::branches(label))
                    .focus_bordered(false)
                    .h(px(33.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .border_color(rgb(border))
                    .when(focused, |input| {
                        input.shadow(vec![
                            BoxShadow::new(px(0.), px(0.), rgb(border).into())
                                .spread_radius(px(1.)),
                        ])
                    })
                    .bg(rgb(crate::palette::elevated()))
                    .text_size(px(14.));
                body = body.child(controls.flex().flex_col().gap_1().child(input).when_some(
                    self.error.clone(),
                    |outer, error| {
                        outer.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(rgb(0xff383c))
                                .child(error),
                        )
                    },
                ));
                locale::branches(confirm)
            }
            Field::Tracking { plan, upstreams } => {
                let text = locale::branches("tracking.description").replace(
                    "{{upstream}}",
                    plan.current_upstream()
                        .unwrap_or_else(|| locale::branches("tracking.none")),
                );
                body = body
                    .child(description(text.into()))
                    .child(controls.h(px(60.)).child(upstreams.clone()));
                locale::branches("tracking.confirm")
            }
            Field::Delete {
                plan,
                checked,
                checkbox,
            } => {
                body = body
                    .child(
                        description(locale::branches("deleteDialog.description").into())
                            .text_size(px(13.25)),
                    )
                    .child(delete::branch(controls, plan.local.local_name()))
                    .child(delete::remote(
                        checkbox,
                        *checked,
                        plan.can_delete_all() && !self.writing,
                        checkbox.is_focused(window) && window.last_input_was_keyboard(),
                        cx.listener(|form, checked, _, cx| {
                            if let Field::Delete { checked: state, .. } = &mut form.field {
                                *state = *checked;
                                cx.notify();
                            }
                        }),
                    ))
                    .when_some(self.error.clone(), |body, error| {
                        body.child(
                            div()
                                .mt_2()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(rgb(0xff383c))
                                .child(error),
                        )
                    });
                locale::branches("delete")
            }
        };
        let enabled = self.can_confirm(cx);
        let destructive = matches!(self.field, Field::Delete { .. });
        let submit = ui::button(
            cx,
            confirm,
            enabled,
            cx.listener(|form, _, window, cx| form.submit(window, cx)),
        )
        .track_focus(&self.confirm)
        .flex_1();
        body.child(
            div()
                .flex()
                .gap_2()
                .mt(px(23.))
                .child(
                    ui::button(
                        cx,
                        locale::branches("cancel"),
                        true,
                        cx.listener(|form, _, window, cx| {
                            form.cancel_remote_work();
                            form.close(window, cx);
                        }),
                    )
                    .track_focus(&self.cancel)
                    .w(relative(if destructive { 0.3125 } else { 0.31 }))
                    .flex_none(),
                )
                .child(if destructive {
                    ui::danger(cx, submit)
                } else {
                    ui::primary(cx, submit).when(!enabled, |button| {
                        button
                            .opacity(1.)
                            .bg(rgb(crate::palette::accent_disabled()))
                    })
                }),
        )
    }
}

fn description(text: SharedString) -> Div {
    div()
        .mb(px(12.))
        .pr(px(40.))
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(rgb(crate::palette::text_secondary()))
        .child(text)
}
