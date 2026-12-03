use crate::{branch_panel::Panel, locale::branches, ui};
use gitwave_core::application::branch_checkout::{CheckoutChoice, CheckoutPlan};
use gpui_kit::{
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};

const HEADER_CONTEXT: &str = "GitWaveBranchSwitchHeader";

pub(super) fn init(cx: &mut App) {
    if cfg!(target_os = "linux") {
        // Match the Linux release at the start of the dialog and on Close.
        cx.bind_keys([KeyBinding::new(
            "shift-tab",
            Unbind("root::TabPrev".into()),
            Some(HEADER_CONTEXT),
        )]);
    }
}

pub fn open(
    panel: Entity<Panel>,
    plan: CheckoutPlan,
    requested: String,
    window: &mut Window,
    cx: &mut App,
) {
    let heading = branches("switch.dirtyTitle").replace("{{name}}", plan.local_name());
    let count = plan.change_count();
    let description = branches(if count == 1 {
        "switch.dirtyDescription_one"
    } else {
        "switch.dirtyDescription_other"
    })
    .replace("{{count}}", &count.to_string());
    let focus: [FocusHandle; 5] = std::array::from_fn(|_| cx.focus_handle());
    let [header, close, cancel, discard, stash] = focus.clone();
    let initial = header.clone();
    let form = cx.new(|cx| {
        cx.observe_in(&panel, window, move |form: &mut Form, panel, window, cx| {
            if !panel.read(cx).is_active() && form.pending.take().is_some() {
                let next_focus = window.focused(cx).filter(|handle| !focus.contains(handle));
                window.close_dialog(cx);
                if let Some(handle) = next_focus {
                    handle.focus(window, cx);
                }
            }
        })
        .detach();
        Form {
            panel,
            pending: Some((plan, requested)),
            cancel,
            discard,
            stash,
        }
    });
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let key_handler = form.clone();
        let dismissed = form.clone();
        let cancel_handler = form.clone();
        let close = close.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .bg(rgb(crate::palette::elevated()))
            .border_color(rgb(crate::palette::border()))
            .rounded(px(12.))
            .close_button(false)
            .title(
                div()
                    .id("branch-switch-header")
                    .role(Role::Group)
                    .aria_label(heading.clone())
                    .aria_description(description.clone())
                    .track_focus(&header)
                    .relative()
                    .min_h(px(24.))
                    .key_context(HEADER_CONTEXT)
                    .child(
                        div()
                            .id("branch-switch-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .pr_8()
                            .whitespace_normal()
                            .child(heading.clone()),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(
                DialogButtonProps::default()
                    .on_ok(move |_, window, cx| {
                        key_handler.update(cx, |form, cx| {
                            if close.is_focused(window) {
                                form.dismiss(window, cx);
                            } else {
                                form.enter(window, cx);
                            }
                        });
                        false
                    })
                    .on_cancel(move |_, window, cx| {
                        cancel_handler.update(cx, |form, cx| form.dismiss(window, cx));
                        false
                    }),
            )
            .on_close(move |_, _, cx| {
                dismissed.update(cx, |form, _| form.pending = None);
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(35.))
                    .child(
                        div()
                            .pt(px(3.))
                            .pr(px(24.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(description.clone()),
                    )
                    .child(form.clone()),
            )
    });
    initial.focus(window, cx);
}

struct Form {
    panel: Entity<Panel>,
    pending: Option<(CheckoutPlan, String)>,
    cancel: FocusHandle,
    discard: FocusHandle,
    stash: FocusHandle,
}

impl Form {
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.discard.is_focused(window) {
            self.choose(CheckoutChoice::Discard, window, cx);
        } else if self.stash.is_focused(window) {
            self.choose(CheckoutChoice::StashAndSwitch, window, cx);
        } else if self.cancel.is_focused(window) {
            self.dismiss(window, cx);
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.take().is_some() {
            window.close_dialog(cx);
        }
    }

    fn choose(&mut self, choice: CheckoutChoice, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((plan, requested)) = self.pending.take() {
            window.close_dialog(cx);
            self.panel.update(cx, |panel, cx| {
                panel.apply_checkout(plan, requested, Some(choice), cx);
            });
        }
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cancel = ui::button(
            cx,
            branches("cancel"),
            true,
            cx.listener(|form, _, window, cx| form.dismiss(window, cx)),
        )
        .border_color(transparent_black())
        .track_focus(&self.cancel);
        let discard = ui::button(
            cx,
            branches("switch.discard"),
            true,
            cx.listener(|form, _, window, cx| form.choose(CheckoutChoice::Discard, window, cx)),
        )
        .bg(rgb(0xff383c))
        .border_color(transparent_black())
        .text_color(white())
        .hover(|button| button.bg(rgb(0xff5655)))
        .track_focus(&self.discard);
        let stash = ui::primary(
            cx,
            ui::button(
                cx,
                branches("switch.stashAndSwitch"),
                true,
                cx.listener(|form, _, window, cx| {
                    form.choose(CheckoutChoice::StashAndSwitch, window, cx);
                }),
            ),
        )
        .track_focus(&self.stash);
        div()
            .flex()
            .gap_2()
            .children(
                [(cancel, 3.), (discard, 3.), (stash, 4.)].map(|(button, grow)| {
                    button
                        .min_w_0()
                        .flex_basis(px(0.))
                        .flex_grow(grow)
                        .focus_visible(|button| button.border_color(transparent_black()))
                }),
            )
    }
}
