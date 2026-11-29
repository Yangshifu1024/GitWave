//! One-time credential recovery for a remote that challenged a Fetch.
use crate::{locale::auth_prompt as text, ui};
use gitwave_core::infrastructure::git::credentials::InlineAuth;
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogButtonProps,
        input::{Input, InputContentType, InputEvent, InputState},
    },
    prelude::*,
    *,
};

type ResultHandler = Box<dyn Fn(Option<InlineAuth>, &mut Window, &mut App)>;

pub fn open(
    remote: &str,
    window: &mut Window,
    cx: &mut App,
    on_result: impl Fn(Option<InlineAuth>, &mut Window, &mut App) + 'static,
) {
    let description = text("description").replace("{{remote}}", remote);
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let save = cx.focus_handle();
    let form = cx.new(|cx| {
        let username = cx.new(|cx| InputState::new(window, cx).placeholder(text("username")));
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("token"))
                .masked(true)
        });
        for input in [&username, &token] {
            cx.subscribe(input, |_: &mut Form, _, event: &InputEvent, cx| {
                if matches!(
                    event,
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur
                ) {
                    cx.notify();
                }
            })
            .detach();
        }
        Form {
            username,
            token,
            remember: true,
            description,
            cancel: cancel.clone(),
            save: save.clone(),
            on_result: Some(Box::new(on_result)),
        }
    });
    let initial = form.read(cx).username.read(cx).focus_handle(cx);
    let title = text("title");
    window.open_dialog(cx, move |dialog, window, _| {
        let submit = form.clone();
        let dismissed = form.clone();
        let (close_focus, cancel_focus, save_focus) = (close.clone(), cancel.clone(), save.clone());
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .rounded(px(12.))
            .bg(rgb(0xf4f4f5))
            .border_color(rgb(0xdbdbdd))
            .close_button(false)
            .title(
                div()
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("fetch-auth-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(title),
                    )
                    .child(ui::dialog_close(&close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if save_focus.is_focused(window) {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                    false
                } else {
                    close_focus.is_focused(window) || cancel_focus.is_focused(window)
                }
            }))
            .on_close(move |_, window, cx| {
                dismissed.update(cx, |form, cx| form.finish(None, false, window, cx));
            })
            .child(form.clone())
    });
    initial.focus(window, cx);
}

struct Form {
    username: Entity<InputState>,
    token: Entity<InputState>,
    remember: bool,
    description: String,
    cancel: FocusHandle,
    save: FocusHandle,
    on_result: Option<ResultHandler>,
}

impl Form {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let username = self.username.read(cx).value().trim().to_owned();
        let token = self.token.read(cx).value();
        if username.is_empty() || token.is_empty() {
            return;
        }
        let auth = InlineAuth::new(username, token.to_string(), self.remember);
        self.finish(Some(auth), true, window, cx);
    }

    fn finish(
        &mut self,
        auth: Option<InlineAuth>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(on_result) = self.on_result.take() {
            self.token
                .update(cx, |token, cx| token.set_value("", window, cx));
            if close {
                window.close_dialog(cx);
            }
            on_result(auth, window, cx);
        }
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let valid = !self.username.read(cx).value().trim().is_empty()
            && self.token.read(cx).text().len() > 0;
        let form = cx.weak_entity();
        let field = |input: &Entity<InputState>, label: &'static str, role: InputContentType| {
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            Input::new(input)
                .aria_label(label)
                .content_type(role)
                .focus_bordered(false)
                .h(px(34.))
                .px(px(12.))
                .rounded(px(6.))
                .border_color(rgb(if focused { 0x0485f7 } else { 0xdbdbdd }))
                .when(focused, |input| {
                    input.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), rgb(0x0485f7).into()).spread_radius(px(1.)),
                    ])
                })
                .bg(rgb(0xf4f4f5))
                .text_size(px(14.))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(0x535359))
                    .child(self.description.clone()),
            )
            .child(
                div()
                    .rounded(px(12.))
                    .bg(rgb(0xececee))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field(
                        &self.username,
                        text("username"),
                        InputContentType::Username,
                    ))
                    .child(field(
                        &self.token,
                        text("token"),
                        InputContentType::Password,
                    ))
                    .child(
                        gpui_kit::base::Checkbox::new("fetch-auth-remember")
                            .accessibility_label(text("remember"))
                            .checked(self.remember)
                            .flex()
                            .items_center()
                            .gap_2()
                            .h(px(20.))
                            .text_size(px(13.25))
                            .cursor_pointer()
                            .child(
                                div()
                                    .size(px(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(if self.remember {
                                        0x0485f7
                                    } else {
                                        0xdbdbdd
                                    }))
                                    .bg(rgb(if self.remember { 0x0485f7 } else { 0xf4f4f5 }))
                                    .when(self.remember, |mark| {
                                        mark.child(
                                            svg()
                                                .path("icons/check.svg")
                                                .size(px(12.))
                                                .text_color(white()),
                                        )
                                    }),
                            )
                            .child(text("remember"))
                            .on_change(move |state, _, _, cx| {
                                _ = form.update(cx, |form, cx| {
                                    form.remember = state == gpui_kit::base::CheckboxState::Checked;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt_3()
                    .child(
                        ui::button(
                            text("cancel"),
                            true,
                            cx.listener(|form, _, window, cx| form.finish(None, true, window, cx)),
                        )
                        .track_focus(&self.cancel)
                        .w(relative(0.31))
                        .flex_none(),
                    )
                    .child(
                        ui::primary(ui::button(
                            text("submit"),
                            valid,
                            cx.listener(|form, _, window, cx| form.submit(window, cx)),
                        ))
                        .track_focus(&self.save)
                        .flex_1()
                        .when(!valid, |button| button.opacity(1.).bg(rgb(0x78b9ee))),
                    ),
            )
    }
}
