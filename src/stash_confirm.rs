use crate::{
    history::Repository,
    stash_panel::{Panel, text, title},
    ui,
};
use gitwave_core::{application::use_cases::get_stash_diff, domain::stash::StashEntry};
use gpui_kit::{
    base::Button,
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};

pub enum Kind {
    Dirty(usize),
    Delete(Repository),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Dirty,
    Delete,
    Error,
}

pub fn danger(button: Button) -> Button {
    button
        .bg(rgb(0xd42c46))
        .border_color(transparent_black())
        .text_color(white())
        .hover(|button| button.bg(rgb(0xb8213a)))
}

pub fn open(
    panel: Entity<Panel>,
    id: u64,
    entry: StashEntry,
    from_detail: bool,
    kind: Kind,
    window: &mut Window,
    cx: &mut App,
) {
    let cancel = cx.focus_handle();
    let confirm = cx.focus_handle();
    let close = cx.focus_handle();
    let header = cx.focus_handle();
    let stash = title(&entry);
    let (layout, heading, description) = match &kind {
        Kind::Dirty(count) => (
            Layout::Dirty,
            text("dirtyTitle").to_owned(),
            text(if *count == 1 {
                "dirtyDescription_one"
            } else {
                "dirtyDescription_other"
            })
            .replace("{{count}}", &count.to_string()),
        ),
        Kind::Delete(_) => (
            Layout::Delete,
            text("dropConfirmTitle").replace("{{label}}", &format!("stash@{{{}}}", entry.index)),
            stash.clone(),
        ),
        Kind::Error(message) => (Layout::Error, "Error".to_owned(), message.clone()),
    };
    let form = cx.new(|cx| {
        if !from_detail {
            cx.observe_in(&panel, window, |form: &mut Form, panel, window, cx| {
                if !form.closed && !panel.read(cx).prompt_open(form.id) {
                    form.closed = true;
                    window.close_dialog(cx);
                }
            })
            .detach();
        }
        Form {
            panel,
            id,
            layout,
            stash,
            excerpt: None,
            loading: layout == Layout::Delete,
            closed: false,
            cancel: cancel.clone(),
            confirm: confirm.clone(),
        }
    });
    if let Kind::Delete(target) = kind {
        let oid = entry.oid;
        form.update(cx, |_, cx| {
            cx.spawn(async move |form, cx| {
                let files = cx
                    .background_executor()
                    .spawn(async move {
                        get_stash_diff(
                            &target.core,
                            &target.workspace,
                            Some(&target.repo),
                            &oid,
                            None,
                        )
                        .ok()
                        .map(|diff| {
                            let count = diff.files.len();
                            excerpt(count, diff.files.into_iter().take(5).map(|file| file.path))
                        })
                    })
                    .await;
                _ = form.update(cx, |view, cx| {
                    if !view.closed {
                        view.loading = false;
                        view.excerpt = files;
                        cx.notify();
                    }
                });
            })
            .detach();
        });
    }
    let initial = if layout == Layout::Error {
        header.clone()
    } else {
        cancel.clone()
    };
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let cancel = cancel.clone();
        let confirm = confirm.clone();
        let close = close.clone();
        let approved = form.clone();
        let dismissed = form.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .bg(rgb(crate::palette::elevated()))
            .border_color(rgb(crate::palette::border()))
            .rounded(px(12.))
            .close_button(false)
            .title(
                div()
                    .track_focus(&header)
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("stash-confirm-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .pr_7()
                            .truncate()
                            .child(heading.clone()),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if confirm.is_focused(window) {
                    approved.update(cx, |form, cx| form.finish(true, window, cx));
                    false
                } else {
                    cancel.is_focused(window) || close.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| {
                dismissed.update(cx, |form, cx| form.dismiss(cx));
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(0x535359))
                            .pr_6()
                            .child(description.clone()),
                    )
                    .child(form.clone()),
            )
    });
    initial.focus(window, cx);
}

fn excerpt(count: usize, names: impl Iterator<Item = String>) -> String {
    let names: Vec<_> = names.collect();
    let mut label = text(if count == 1 {
        "dropConfirmFiles_one"
    } else {
        "dropConfirmFiles_other"
    })
    .replace("{{count}}", &count.to_string())
    .replace("{{names}}", &names.join(", "));
    let remaining = count - names.len();
    if remaining != 0 {
        label.push(' ');
        label.push_str(
            &text(if remaining == 1 {
                "dropConfirmMore_one"
            } else {
                "dropConfirmMore_other"
            })
            .replace("{{count}}", &remaining.to_string()),
        );
    }
    label
}

struct Form {
    panel: Entity<Panel>,
    id: u64,
    layout: Layout,
    stash: String,
    excerpt: Option<String>,
    loading: bool,
    closed: bool,
    cancel: FocusHandle,
    confirm: FocusHandle,
}

impl Form {
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            self.panel
                .update(cx, |panel, cx| panel.dismiss_prompt(self.id, cx));
        }
    }

    fn finish(&mut self, approved: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        if approved && self.layout != Layout::Error {
            if !self.panel.read(cx).confirming(self.id) {
                return;
            }
            self.closed = true;
            window.close_dialog(cx);
            self.panel
                .update(cx, |panel, cx| panel.execute(self.id, window, cx));
        } else {
            self.dismiss(cx);
            window.close_dialog(cx);
        }
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let submit = ui::button(
            cx,
            match self.layout {
                Layout::Dirty => text("dirtyContinue"),
                Layout::Delete => text("dropConfirm"),
                Layout::Error => "OK",
            },
            true,
            cx.listener(|form, _, window, cx| form.finish(true, window, cx)),
        )
        .track_focus(&self.confirm);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(14.))
            .text_color(rgb(0x535359))
            .when(self.layout == Layout::Dirty, |form| {
                form.child(self.stash.clone())
            })
            .when(self.layout == Layout::Delete, |form| {
                form.children(self.excerpt.clone())
                    .when(self.loading, |form| {
                        form.child(
                            div()
                                .text_size(px(12.))
                                .child(text("dropConfirmFilesLoading")),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(0xc53e51))
                            .child(text("dropConfirmIrreversible")),
                    )
            })
            .child(
                div()
                    .mt(px(14.))
                    .flex()
                    .justify_end()
                    .gap_2()
                    .when(self.layout != Layout::Error, |footer| {
                        footer.child(
                            ui::button(
                                cx,
                                text("dirtyCancel"),
                                true,
                                cx.listener(|form, _, window, cx| form.finish(false, window, cx)),
                            )
                            .track_focus(&self.cancel),
                        )
                    })
                    .child(if self.layout == Layout::Delete {
                        danger(submit)
                    } else {
                        ui::primary(cx, submit)
                    }),
            )
    }
}
