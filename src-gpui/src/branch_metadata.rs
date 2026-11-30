//! Local branch metadata dialogs, tied to the branch selected in the sidebar.
use crate::{branch_panel::Panel, history::Repository, locale, status, ui};
use gitwave_core::{
    application::{
        branch_rename::{RenamePlan, prepare_rename, rename_prepared},
        branch_tracking::{TrackingPlan, keep_tracking, prepare_tracking, set_tracking},
    },
    domain::error::Result,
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
use std::sync::Arc;

mod upstreams;
use upstreams::{Choice, Upstreams};

pub fn init(cx: &mut App) {
    upstreams::init(cx);
}

pub enum Kind {
    Rename,
    Tracking,
}

pub enum Plan {
    Rename(RenamePlan),
    Tracking(TrackingPlan),
}

impl Kind {
    pub fn prepare(self, target: &Repository, name: &str) -> Result<Plan> {
        let Repository {
            core,
            workspace,
            repo,
        } = target;
        match self {
            Self::Rename => prepare_rename(core, workspace, repo, name).map(Plan::Rename),
            Self::Tracking => prepare_tracking(core, workspace, repo, name).map(Plan::Tracking),
        }
    }
}

#[derive(Clone)]
pub(crate) enum Request {
    Rename(Arc<RenamePlan>, String),
    Tracking(Arc<TrackingPlan>, Choice),
}

impl Request {
    pub fn apply(&self, target: &Repository) -> Result<()> {
        match self {
            Self::Rename(plan, name) => rename_prepared(&target.core, plan, name),
            Self::Tracking(plan, Choice::Keep) => keep_tracking(&target.core, plan),
            Self::Tracking(plan, Choice::Clear) => set_tracking(&target.core, plan, None),
            Self::Tracking(plan, Choice::Remote(name)) => {
                set_tracking(&target.core, plan, Some(name))
            }
        }
    }

    pub fn renamed(&self) -> Option<(&str, &str)> {
        match self {
            Self::Rename(plan, name) => Some((plan.local_name(), name)),
            Self::Tracking(..) => None,
        }
    }

    fn success(&self) -> String {
        match self {
            Self::Rename(plan, name) => {
                locale::branch_message("rename.done", &[("old", plan.local_name()), ("name", name)])
            }
            Self::Tracking(plan, choice) => match choice {
                Choice::Keep => Self::tracked(plan, plan.current_upstream().unwrap_or_default()),
                Choice::Remote(upstream) => Self::tracked(plan, upstream),
                Choice::Clear => {
                    locale::branches("tracking.cleared").replace("{{name}}", plan.local_name())
                }
            },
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
    Rename {
        plan: Arc<RenamePlan>,
        input: Entity<InputState>,
    },
    Tracking {
        plan: Arc<TrackingPlan>,
        upstreams: Entity<Upstreams>,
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
    error: Option<String>,
}

pub fn open(panel: &Entity<Panel>, plan: Plan, window: &mut Window, cx: &mut App) {
    let title = match &plan {
        Plan::Rename(_) => locale::branches("rename.title").to_owned(),
        Plan::Tracking(plan) => {
            locale::branches("tracking.title").replace("{{name}}", plan.local_name())
        }
    };
    let heading = cx.focus_handle();
    let close = cx.focus_handle();
    let form = cx.new(|cx| {
        let field = match plan {
            Plan::Rename(plan) => {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).default_value(plan.local_name().to_owned())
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
                Field::Rename {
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
        };
        cx.observe_in(panel, window, |form: &mut Form, panel, window, cx| {
            if form.open && !panel.read(cx).is_active() {
                let switched = window.focused(cx).filter(|focus| {
                    !form.scope.contains_focused(window, cx)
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
            error: None,
        }
    });
    let initial = match &form.read(cx).field {
        Field::Rename { input, .. } => input.read(cx).focus_handle(cx),
        Field::Tracking { .. } => heading.clone(),
    };
    window.open_dialog(cx, move |dialog, window, _| {
        let enter = form.clone();
        let dismissed = form.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .rounded(px(12.))
            .bg(rgb(0xf4f4f5))
            .border_color(rgb(0xdbdbdd))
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
                    .child(ui::dialog_close(&close)),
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
                dismissed.update(cx, |form, _| form.open = false);
            })
            .child(form.clone())
    });
    initial.focus(window, cx);
}

impl Form {
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        window.close_dialog(cx);
    }

    fn can_confirm(&self, cx: &App) -> bool {
        !self.writing
            && match &self.field {
                Field::Rename { plan, input } => {
                    let value = input.read(cx).value();
                    let name = value.trim_matches(locale::web_whitespace);
                    !name.is_empty() && name != plan.local_name()
                }
                Field::Tracking { .. } => true,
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
            Field::Rename { plan, input } => {
                let value = input.read(cx).value();
                let name = value.trim_matches(locale::web_whitespace);
                if name.is_empty() {
                    return;
                }
                Request::Rename(plan.clone(), name.to_owned())
            }
            Field::Tracking { plan, upstreams } => {
                Request::Tracking(plan.clone(), upstreams.read(cx).choice())
            }
        };
        let Some(task) = self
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

        let panel = self.panel.clone();
        cx.spawn_in(window, async move |owner, cx| {
            let result = task.await;
            let active = panel
                .update(cx, |panel, cx| {
                    panel.finish_metadata_write(&request, result.is_ok(), cx);
                    panel.is_active()
                })
                .unwrap_or(false);
            let notice = match &result {
                Ok(()) => Some((request.success(), true)),
                Err(error) if matches!(request, Request::Tracking(..)) => {
                    Some((locale::app_error(error), false))
                }
                Err(_) => None,
            };
            _ = owner.update_in(cx, |form, window, cx| {
                form.writing = false;
                form.set_picker_disabled(false, cx);
                if form.open {
                    match result {
                        Ok(()) => form.close(window, cx),
                        Err(error) if matches!(request, Request::Rename(..)) => {
                            form.error = Some(locale::app_error(&error));
                        }
                        Err(_) => {}
                    }
                }
                cx.notify();
            });
            if active && let Some((message, success)) = notice {
                let _ = cx.update(|_, cx| status::notice(message, success, cx));
            }
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controls = div().rounded(px(12.)).bg(rgb(0xececee)).p_3();
        let mut body = div().track_focus(&self.scope).flex().flex_col().pt(px(3.));
        let confirm = match &self.field {
            Field::Rename { input, .. } => {
                let focused = input.read(cx).focus_handle(cx).is_focused(window);
                let border = if self.error.is_some() {
                    0xff383c
                } else if focused {
                    0x0485f7
                } else {
                    0xdbdbdd
                };
                let input = Input::new(input)
                    .aria_label(locale::branches("rename.title"))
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
                    .bg(rgb(0xf4f4f5))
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
                locale::branches("rename.confirm")
            }
            Field::Tracking { plan, upstreams } => {
                let description = locale::branches("tracking.description").replace(
                    "{{upstream}}",
                    plan.current_upstream()
                        .unwrap_or_else(|| locale::branches("tracking.none")),
                );
                body = body
                    .child(
                        div()
                            .mb(px(12.))
                            .pr(px(40.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(0x535359))
                            .child(description),
                    )
                    .child(controls.h(px(60.)).child(upstreams.clone()));
                locale::branches("tracking.confirm")
            }
        };
        let enabled = self.can_confirm(cx);
        body.child(
            div()
                .flex()
                .gap_2()
                .mt(px(23.))
                .child(
                    ui::button(
                        locale::branches("cancel"),
                        true,
                        cx.listener(|form, _, window, cx| form.close(window, cx)),
                    )
                    .track_focus(&self.cancel)
                    .w(relative(0.31))
                    .flex_none(),
                )
                .child(
                    ui::primary(ui::button(
                        confirm,
                        enabled,
                        cx.listener(|form, _, window, cx| form.submit(window, cx)),
                    ))
                    .when(!enabled, |button| button.opacity(1.).bg(rgb(0x7cbdf6)))
                    .track_focus(&self.confirm)
                    .flex_1(),
                ),
        )
    }
}
