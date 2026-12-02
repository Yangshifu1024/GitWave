//! Local preview and explicit sends for the selected conflict.
use super::{Panel, text};
use crate::{fonts, history::Repository, locale, native_runtime, status, ui};
use gitwave_core::application::{
    AppContext,
    use_cases::{
        ai_preview::{self, AiReply, AiTask, Preview},
        explain_conflict,
    },
};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogButtonProps,
        input::{Textarea, TextareaState},
    },
    prelude::*,
    *,
};
const PREVIEW_CONTEXT: &str = "GitWaveConflictPreview";
const PREVIEW_INPUT: &str = "GitWaveConflictPreview > Input";

actions!(conflict_preview, [FocusNext, FocusPrevious]);

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, Some(PREVIEW_CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(PREVIEW_CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(PREVIEW_INPUT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(PREVIEW_INPUT)),
        KeyBinding::new(
            "escape",
            Unbind("input::Escape".into()),
            Some(PREVIEW_INPUT),
        ),
    ]);
}

#[derive(Clone)]
struct Scope {
    target: Repository,
    path: String,
    request: u64,
}

impl Scope {
    fn task(&self) -> AiTask {
        AiTask::Conflict {
            path: self.path.clone(),
            repo_id: Some(self.target.repo.clone()),
        }
    }

    fn matches(&self, panel: &Panel) -> bool {
        panel.is_open()
            && panel.file_request == self.request
            && panel
                .selected
                .as_ref()
                .is_some_and(|file| file.path == self.path)
    }
}

struct PreviewHandle {
    core: AppContext,
    id: Option<u64>,
}

impl Drop for PreviewHandle {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            ai_preview::discard(&self.core, id);
        }
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Panel {
    fn explanation_scope(&self) -> Option<Scope> {
        let file = self.selected.as_ref()?;
        if !self.is_open() || self.file_busy() || file.source.is_none() {
            return None;
        }
        Some(Scope {
            target: self.target.clone(),
            path: file.path.clone(),
            request: self.file_request,
        })
    }

    pub(super) fn preview_explanation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx)
            && let Some(scope) = self.explanation_scope()
        {
            open_preview(cx.entity(), scope, window, cx);
        }
    }

    pub(super) fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx)
            && let Some(scope) = self.explanation_scope()
        {
            self.start_explanation(scope, None, cx);
        }
    }

    fn start_explanation(
        &mut self,
        scope: Scope,
        mut preview: Option<PreviewHandle>,
        cx: &mut Context<Self>,
    ) {
        if !scope.matches(self) || self.file_busy() {
            return;
        }
        let runtime = match native_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.error = None;
        self.explanation = None;
        let request = scope.clone();
        let response = runtime.spawn(async move {
            let target = &request.target;
            let language = Some(crate::preferences::ai_language().to_owned());
            if let Some(handle) = &mut preview {
                let id = handle.id.take().ok_or_else(|| {
                    locale::label(
                        "AI preview expired; open it again",
                        "AI 预览已失效，请重新打开",
                    )
                    .to_owned()
                })?;
                let response = ai_preview::send_preview(
                    &target.core,
                    &target.workspace,
                    &request.task(),
                    language,
                    id,
                )
                .await
                .map_err(|error| locale::app_error(&error))?;
                match response {
                    AiReply::Generation(result) => Ok(result),
                    _ => Err(locale::label("Unexpected AI reply", "收到意外的 AI 回复").into()),
                }
            } else {
                explain_conflict(
                    &target.core,
                    target.workspace.clone(),
                    Some(target.repo.clone()),
                    request.path,
                    language,
                )
                .await
                .map_err(|error| locale::app_error(&error))
            }
        });
        let cancel = AbortOnDrop(response.abort_handle());
        self.explain_task = Some(cx.spawn(async move |panel, cx| {
            let _cancel = cancel;
            let result = response
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            _ = panel.update(cx, |panel, cx| {
                if !scope.matches(panel) {
                    return;
                }
                panel.explain_task = None;
                match result {
                    Ok(result) => {
                        if result.used_fallback {
                            let message = text("explainFallback")
                                .replace("{{provider}}", &result.provider_used);
                            status::inform(message, cx);
                        }
                        panel.explanation = Some(result.text.into());
                    }
                    Err(error) => panel.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

struct Messages {
    counts: String,
    system: Entity<TextareaState>,
    user: Entity<TextareaState>,
    handle: PreviewHandle,
}

struct PreviewDialog {
    panel: WeakEntity<Panel>,
    scope: Scope,
    closed: bool,
    messages: Option<Messages>,
    error: Option<String>,
    close: FocusHandle,
    cancel: FocusHandle,
    send: FocusHandle,
}

fn open_preview(panel: Entity<Panel>, scope: Scope, window: &mut Window, cx: &mut App) {
    let heading = cx.focus_handle();
    let close = cx.focus_handle();
    let initial = heading.clone();
    let dialog = cx.new(|cx| {
        cx.observe_in(
            &panel,
            window,
            |dialog: &mut PreviewDialog, panel, window, cx| {
                if !dialog.closed && !dialog.scope.matches(panel.read(cx)) {
                    dialog.dismiss();
                    window.close_dialog(cx);
                }
            },
        )
        .detach();
        PreviewDialog {
            panel: panel.downgrade(),
            scope: scope.clone(),
            closed: false,
            messages: None,
            error: None,
            close: close.clone(),
            cancel: cx.focus_handle(),
            send: cx.focus_handle(),
        }
    });

    let title = locale::ai_preview("open");
    let view = dialog.clone();
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let keys = view.clone();
        let on_close = view.clone();
        let next_focus = view.clone();
        let previous_focus = view.clone();
        let close_on_enter = close.clone();
        ui::dialog_surface(cx, dialog, window, title, 0.9, 800., view.clone())
            .title(
                div()
                    .id("conflict-prompt-heading")
                    .key_context(PREVIEW_CONTEXT)
                    .role(Role::Group)
                    .aria_label(title)
                    .track_focus(&heading)
                    .on_action(move |_: &FocusNext, window, cx| {
                        let target = next_focus.read(cx).next_focus(false, window);
                        target.focus(window, cx);
                    })
                    .on_action(move |_: &FocusPrevious, window, cx| {
                        let target = previous_focus.read(cx).next_focus(true, window);
                        target.focus(window, cx);
                    })
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("conflict-prompt-title")
                            .role(Role::Heading)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .close_button(false)
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if keys.read(cx).send.is_focused(window) {
                    keys.update(cx, |dialog, cx| dialog.send(window, cx));
                    false
                } else {
                    close_on_enter.is_focused(window) || keys.read(cx).cancel.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| on_close.update(cx, |dialog, _| dialog.dismiss()))
    });
    initial.focus(window, cx);

    let task = cx.background_executor().spawn(async move {
        let target = &scope.target;
        let preview = ai_preview::preview(
            &target.core,
            &target.workspace,
            &scope.task(),
            Some(crate::preferences::ai_language().to_owned()),
            Some(&target.repo),
        )?;
        let handle = PreviewHandle {
            core: target.core.clone(),
            id: Some(preview.id),
        };
        Ok::<_, gitwave_core::domain::error::AppError>((preview, handle))
    });
    dialog.update(cx, |_, cx| {
        cx.spawn_in(window, async move |dialog, cx| {
            let result = task.await;
            _ = dialog.update_in(cx, |dialog, window, cx| {
                if dialog.closed {
                    return;
                }
                match result {
                    Ok((preview, handle)) => {
                        dialog.messages = Some(Messages::new(preview, handle, window, cx))
                    }
                    Err(error) => dialog.error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    });
}

impl Messages {
    fn new(
        preview: Preview,
        handle: PreviewHandle,
        window: &mut Window,
        cx: &mut Context<PreviewDialog>,
    ) -> Self {
        let counts = locale::ai_preview("counts")
            .replace("{{emails}}", &preview.prompt.counts.emails.to_string())
            .replace("{{phones}}", &preview.prompt.counts.phones.to_string())
            .replace(
                "{{secret_lines}}",
                &preview.prompt.counts.secret_lines.to_string(),
            );
        let mut field = |value: String| {
            cx.new(|cx| {
                let mut state = TextareaState::new(window, cx).auto_grow(1, 128);
                state.set_value(value, window, cx);
                state
            })
        };
        Self {
            counts,
            system: field(preview.prompt.system),
            user: field(preview.prompt.user),
            handle,
        }
    }

    fn message(label: &'static str, input: &Entity<TextareaState>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(label),
            )
            .child(
                div()
                    .rounded(px(6.))
                    .bg(rgb(crate::palette::canvas()))
                    .child(
                        Textarea::new(input)
                            .aria_label(label)
                            .readonly(true)
                            .tab_index(-1)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .font(fonts::mono())
                            .text_size(px(fonts::mono_px(12.)))
                            .text_color(rgb(crate::palette::text_muted()))
                            .line_height(px(fonts::mono_px(16.))),
                    ),
            )
    }
}

impl PreviewDialog {
    fn next_focus(&self, backward: bool, window: &Window) -> FocusHandle {
        let options = [&self.close, &self.cancel, &self.send];
        let count = if self.messages.is_some() { 3 } else { 2 };
        let current = options[..count]
            .iter()
            .position(|focus| focus.is_focused(window));
        let next = match (current, backward) {
            (Some(index), false) => (index + 1) % count,
            (Some(index), true) => (index + count - 1) % count,
            (None, false) => 0,
            (None, true) => count - 1,
        };
        options[next].clone()
    }

    fn dismiss(&mut self) {
        self.closed = true;
        self.messages = None;
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(messages) = self.messages.take() else {
            return;
        };
        self.closed = true;
        let panel = self.panel.clone();
        let scope = self.scope.clone();
        window.close_dialog(cx);
        _ = panel.update(cx, |panel, cx| {
            panel.start_explanation(scope, Some(messages.handle), cx)
        });
    }
}

impl Render for PreviewDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if let Some(messages) = &self.messages {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(messages.counts.clone()),
                )
                .child(
                    div()
                        .id("conflict-prompt-messages")
                        .max_h(window.viewport_size().height * 0.52)
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .pb_3()
                        .child(Messages::message(
                            locale::ai_preview("system"),
                            &messages.system,
                        ))
                        .child(Messages::message(
                            locale::ai_preview("user"),
                            &messages.user,
                        )),
                )
                .into_any_element()
        } else {
            div()
                .id("conflict-preview-status")
                .role(Role::Status)
                .text_color(rgb(if self.error.is_some() {
                    0xc53e51
                } else {
                    crate::palette::text_muted()
                }))
                .child(
                    self.error
                        .as_deref()
                        .unwrap_or_else(|| locale::ai_preview("loading"))
                        .to_owned(),
                )
                .into_any_element()
        };
        div()
            .key_context(PREVIEW_CONTEXT)
            .on_action(cx.listener(|dialog, _: &FocusNext, window, cx| {
                dialog.next_focus(false, window).focus(window, cx);
            }))
            .on_action(cx.listener(|dialog, _: &FocusPrevious, window, cx| {
                dialog.next_focus(true, window).focus(window, cx);
            }))
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(12.))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::ai_preview("description")),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        ui::button(
                            cx,
                            locale::label("Cancel", "取消"),
                            true,
                            cx.listener(|dialog, _, window, cx| {
                                dialog.dismiss();
                                window.close_dialog(cx);
                            }),
                        )
                        .track_focus(&self.cancel),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                locale::ai_preview("send"),
                                self.messages.is_some(),
                                cx.listener(|dialog, _, window, cx| dialog.send(window, cx)),
                            ),
                        )
                        .track_focus(&self.send),
                    ),
            )
    }
}
