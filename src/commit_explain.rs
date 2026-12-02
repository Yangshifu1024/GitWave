//! Local preview of a prompt. Closing the dialog discards the handle.
//! Nothing is sent.
use crate::{history::Repository, locale, ui};
use gitwave_core::application::use_cases::ai_preview::{self, AiTask};
use gpui_kit::{component::WindowExt, prelude::*, *};

pub(crate) fn open(target: Repository, sha: String, window: &mut Window, cx: &mut App) {
    open_task(target, AiTask::Commit { sha }, window, cx);
}

pub(crate) fn open_task(target: Repository, task: AiTask, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let panel = cx.new(|_| Prompt {
        core: target.core.clone(),
        preview: None,
        system: None,
        user: None,
        error: None,
        closed: false,
    });
    let prepared = cx.background_executor().spawn({
        let core = target.core.clone();
        let workspace = target.workspace.clone();
        let repo = target.repo.clone();
        async move {
            ai_preview::preview(
                &core,
                &workspace,
                &task,
                Some(crate::preferences::ai_language().to_owned()),
                Some(&repo),
            )
        }
    });
    let pending = std::sync::Arc::new(std::sync::Mutex::new(PendingPreview {
        core: target.core.clone(),
        id: None,
    }));
    panel.update(cx, |_, cx| {
        let pending = pending.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = prepared.await;
            if let Ok(preview) = &result {
                pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .id = Some(preview.id);
            }
            let holder = pending.clone();
            // The dialog can close, and its entity can drop, before this runs.
            // Drop discards any id the dialog did not keep.
            _ = cx.update(move |_, cx| {
                let stored = this.update(cx, |prompt, cx| {
                    if prompt.closed {
                        return false;
                    }
                    match result {
                        Ok(preview) => {
                            prompt.preview = Some(preview.id);
                            prompt.system = Some(preview.prompt.system);
                            prompt.user = Some(preview.prompt.user);
                        }
                        Err(error) => prompt.error = Some(locale::app_error(&error)),
                    }
                    cx.notify();
                    true
                });
                let mut pending = holder
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                pending.id = held_after_delivery(pending.id, matches!(stored, Ok(true)));
            });
        })
        .detach();
    });
    ui::open_dialog(window, cx, move |dialog, window, cx| {
        let dismissed = panel.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(|_, _, _| true)
                .on_close(move |_, _, cx| dismissed.update(cx, |prompt, _| prompt.dismiss())),
            window,
            locale::ai_preview("open"),
            0.9,
            720.,
            panel.clone(),
        )
    });
}

struct PendingPreview {
    core: gitwave_core::application::AppContext,
    id: Option<u64>,
}

impl Drop for PendingPreview {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            ai_preview::discard(&self.core, id);
        }
    }
}

fn held_after_delivery(id: Option<u64>, shown: bool) -> Option<u64> {
    if shown { None } else { id }
}

struct Prompt {
    core: gitwave_core::application::AppContext,
    preview: Option<u64>,
    system: Option<String>,
    user: Option<String>,
    error: Option<String>,
    closed: bool,
}

impl Prompt {
    fn dismiss(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(id) = self.preview.take() {
            ai_preview::discard(&self.core, id);
        }
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::ai_preview("description")),
            )
            .when(self.user.is_none() && self.error.is_none(), |column| {
                column.child(
                    div()
                        .id("commit-explain-loading")
                        .text_size(px(12.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(locale::ai_preview("loading")),
                )
            })
            .when_some(self.system.clone(), |column, text| {
                column.child(message(
                    "commit-explain-system",
                    locale::ai_preview("system"),
                    text,
                ))
            })
            .when_some(self.user.clone(), |column, text| {
                column.child(message(
                    "commit-explain-user",
                    locale::ai_preview("user"),
                    text,
                ))
            })
            .when_some(self.error.clone(), |column, error| {
                column.child(
                    div()
                        .id("commit-explain-error")
                        .text_size(px(12.))
                        .text_color(rgb(0xff383c))
                        .child(error),
                )
            })
            .child(div().flex().justify_end().child(ui::button(
                cx,
                locale::common("cancel"),
                true,
                cx.listener(|prompt, _, window, cx| {
                    prompt.dismiss();
                    window.close_dialog(cx);
                }),
            )))
    }
}

pub(crate) fn explain(
    target: Repository,
    sha: String,
    subject: String,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let title = explain_title(&subject, &sha);
    let panel = cx.new(|_| Explanation {
        target,
        sha,
        text: None,
        provider: None,
        error: None,
        pending: true,
        generation: 1,
    });
    panel.update(cx, |view, cx| view.start(window, cx));
    ui::open_dialog(window, cx, move |dialog, window, cx| {
        let dismissed = panel.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(|_, _, _| true)
                .on_close(move |_, _, cx| dismissed.update(cx, |view, _| view.dismiss())),
            window,
            title.clone(),
            0.9,
            720.,
            panel.clone(),
        )
    });
}

fn explain_title(subject: &str, sha: &str) -> String {
    let raw = if subject.trim().is_empty() {
        locale::commit_message("explain", "titleWithSha")
            .replace("{{sha}}", &sha.chars().take(7).collect::<String>())
    } else {
        locale::commit_message("explain", "titleWithSubject").replace("{{subject}}", subject.trim())
    };
    truncate_title(&raw)
}

fn truncate_title(title: &str) -> String {
    let mut chars = title.chars();
    let head: String = chars.by_ref().take(77).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        title.to_owned()
    }
}

fn accept_explanation(current: u64, delivered: u64) -> bool {
    current == delivered
}

struct Explanation {
    target: Repository,
    sha: String,
    text: Option<String>,
    provider: Option<String>,
    error: Option<String>,
    pending: bool,
    generation: u64,
}

impl Explanation {
    fn dismiss(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let generation = self.generation;
        let core = self.target.core.clone();
        let workspace = self.target.workspace.clone();
        let sha = self.sha.clone();
        // reqwest needs the process Tokio runtime. The GPUI worker has no reactor.
        let runtime = match crate::native_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.pending = false;
                self.error = Some(error.to_string());
                return;
            }
        };
        let response = runtime.spawn(async move {
            gitwave_core::application::use_cases::explain_commit(
                &core,
                workspace,
                sha,
                Some(crate::preferences::ai_language().to_owned()),
            )
            .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            _ = this.update(cx, |view, cx| match result {
                Ok(outcome) => view.deliver(generation, outcome, cx),
                Err(error) => {
                    if accept_explanation(view.generation, generation) {
                        view.pending = false;
                        view.error = Some(error.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn deliver(
        &mut self,
        generation: u64,
        result: Result<
            gitwave_core::application::use_cases::AiGenerateOutcome,
            gitwave_core::domain::error::AppError,
        >,
        cx: &mut Context<Self>,
    ) {
        if !accept_explanation(self.generation, generation) {
            return;
        }
        self.pending = false;
        match result {
            Ok(outcome) => {
                self.text = Some(outcome.text);
                self.provider = Some(outcome.provider_used);
                self.error = None;
            }
            Err(error) => {
                self.text = None;
                self.provider = None;
                self.error = Some(locale::app_error(&error));
            }
        }
        cx.notify();
    }

    fn regenerate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        self.pending = true;
        self.text = None;
        self.provider = None;
        self.error = None;
        self.start(window, cx);
        cx.notify();
    }
}

impl Render for Explanation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.text.clone().filter(|value| !value.trim().is_empty());
        let can_copy = text.is_some() && !self.pending;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::commit_message("explain", "description")),
            )
            .when(self.pending, |column| {
                column.child(
                    div()
                        .id("commit-explain-thinking")
                        .text_size(px(12.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(locale::commit_message("explain", "thinking")),
                )
            })
            .when_some(self.error.clone(), |column, error| {
                column.child(
                    div()
                        .id("commit-explain-result-error")
                        .text_size(px(12.))
                        .text_color(rgb(0xff383c))
                        .child(error),
                )
            })
            .when_some(text.clone(), |column, body| {
                column.child(message(
                    "commit-explain-result",
                    locale::commit_message("header", "explain"),
                    body,
                ))
            })
            .when_some(self.provider.clone(), |column, provider| {
                column.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(
                            locale::commit_message("explain", "generatedBy")
                                .replace("{{provider}}", &provider),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button(
                        cx,
                        locale::commit_message("action", "regenerate"),
                        !self.pending,
                        cx.listener(|view, _, window, cx| view.regenerate(window, cx)),
                    ))
                    .child(ui::button(
                        cx,
                        locale::commit_message("action", "copy"),
                        can_copy,
                        cx.listener(move |_, _, _, cx| {
                            if let Some(body) = text.clone() {
                                ui::copy_and_report(body, cx);
                            }
                        }),
                    ))
                    .child(ui::button(
                        cx,
                        locale::common("cancel"),
                        true,
                        cx.listener(|view, _, window, cx| {
                            view.dismiss();
                            window.close_dialog(cx);
                        }),
                    )),
            )
    }
}

fn message(id: &'static str, label: &'static str, text: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(crate::palette::text_secondary()))
                .child(label),
        )
        .child(
            div()
                .id(id)
                .max_h(px(160.))
                .overflow_y_scroll()
                .p_2()
                .rounded(px(6.))
                .bg(rgb(crate::palette::canvas()))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(crate::palette::text_primary()))
                .children(text.split('\n').map(|line| div().child(line.to_owned()))),
        )
}

#[cfg(test)]
mod tests {
    use super::{accept_explanation, held_after_delivery, truncate_title};

    #[test]
    fn a_closed_or_dropped_dialog_still_releases_the_prepared_prompt() {
        assert_eq!(held_after_delivery(Some(7), true), None);
        assert_eq!(held_after_delivery(Some(7), false), Some(7));
        assert_eq!(held_after_delivery(None, false), None);
    }

    #[test]
    fn a_newer_request_ignores_the_previous_explanation() {
        assert!(accept_explanation(2, 2));
        assert!(!accept_explanation(3, 2));
    }

    #[test]
    fn long_explain_titles_keep_the_dialog_heading_short() {
        let long = format!("Explain: {}", "a".repeat(80));
        let title = truncate_title(&long);
        assert!(title.chars().count() <= 80);
        assert!(title.ends_with('…'));
        assert_eq!(truncate_title("Explain: seed"), "Explain: seed");
    }
}
