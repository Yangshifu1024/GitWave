//! Edit one repository's ignore rules in the native workbench.
use crate::{
    fonts,
    history::{Repository, icon},
    locale,
    repository::RepoView,
    status, ui,
};
use gitwave_core::application::use_cases::{get_gitignore, write_gitignore};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogButtonProps,
        input::{Textarea, TextareaState},
    },
    prelude::*,
    *,
};

const FIELD_CONTEXT: &str = "GitWaveGitignoreEditor";

pub fn init(cx: &mut App) {
    let input = Some("GitWaveGitignoreEditor > Input");
    cx.bind_keys([
        KeyBinding::new("tab", Unbind("input::IndentInline".into()), input),
        KeyBinding::new("shift-tab", Unbind("input::OutdentInline".into()), input),
    ]);
}

pub fn open(repo: Repository, owner: WeakEntity<RepoView>, window: &mut Window, cx: &mut App) {
    let heading = cx.focus_handle();
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let save = cx.focus_handle();
    let editor = cx.new(|cx| {
        if let Some(view) = owner.upgrade() {
            cx.observe_in(&view, window, |editor: &mut Editor, view, window, cx| {
                if !editor.closed && !view.read(cx).is_editing_changes(cx) {
                    editor.closed = true;
                    window.close_dialog(cx);
                }
            })
            .detach();
        }
        Editor {
            input: cx.new(|cx| TextareaState::new(window, cx)),
            repo,
            owner,
            loaded: false,
            reading: true,
            saving: false,
            closed: false,
            height: px(298.),
            resize: None,
        }
    });
    editor.update(cx, |editor, cx| editor.load(window, cx));

    let initial = heading.clone();
    let title = locale::gitignore("title");
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let panel = editor.read(cx);
        let ready = panel.loaded && !panel.saving;
        let saving = panel.saving;
        let pointer_save = editor.clone();
        let enter_save = editor.clone();
        let cancel_editor = editor.clone();
        let close_editor = editor.clone();
        let keys = (close.clone(), cancel.clone(), save.clone());
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::gitignore("description")),
            )
            .child(editor.clone())
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::button(
                            cx,
                            locale::changes("action", "cancel"),
                            true,
                            move |_, window, cx| {
                                cancel_editor.update(cx, |editor, _| editor.closed = true);
                                window.close_dialog(cx);
                            },
                        )
                        .track_focus(&cancel),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                if saving {
                                    locale::gitignore("saving")
                                } else {
                                    locale::label("Save", "保存")
                                },
                                ready,
                                move |_, window, cx| {
                                    pointer_save.update(cx, |editor, cx| editor.save(window, cx))
                                },
                            ),
                        )
                        .track_focus(&save),
                    ),
            );
        ui::dialog_surface(cx, dialog, window, title, 0.9, 640., body)
            .close_button(false)
            .title(
                div()
                    .id("gitignore-editor-heading")
                    .role(Role::Group)
                    .aria_label(title)
                    .track_focus(&heading)
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("gitignore-editor-title")
                            .role(Role::Heading)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if keys.2.is_focused(window) {
                    enter_save.update(cx, |editor, cx| editor.save(window, cx));
                    false
                } else {
                    keys.0.is_focused(window) || keys.1.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| close_editor.update(cx, |editor, _| editor.closed = true))
    });
    initial.focus(window, cx);
}

struct Editor {
    input: Entity<TextareaState>,
    repo: Repository,
    owner: WeakEntity<RepoView>,
    loaded: bool,
    reading: bool,
    saving: bool,
    closed: bool,
    height: Pixels,
    resize: Option<(Pixels, Pixels)>,
}

impl Editor {
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repo = self.repo.clone();
        let task = cx
            .background_executor()
            .spawn(async move { get_gitignore(&repo.core, &repo.workspace, Some(&repo.repo)) });
        cx.spawn_in(window, async move |editor, cx| {
            let result = task.await;
            _ = editor.update_in(cx, |editor, window, cx| {
                if editor.closed
                    || !editor
                        .owner
                        .upgrade()
                        .is_some_and(|view| view.read(cx).is_editing_changes(cx))
                {
                    return;
                }
                editor.reading = false;
                match result {
                    Ok(text) => {
                        editor.loaded = true;
                        editor
                            .input
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                    }
                    Err(error) => status::notice(locale::app_error(&error), false, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.loaded
            || self.saving
            || self.closed
            || !self
                .owner
                .update(cx, |view, cx| view.begin_gitignore_edit(cx))
                .unwrap_or(false)
        {
            return;
        }
        self.saving = true;
        let text = self.input.read(cx).value().to_string();
        let repo = self.repo.clone();
        let owner = self.owner.clone();
        let task = cx.background_executor().spawn(async move {
            write_gitignore(&repo.core, &repo.workspace, Some(&repo.repo), &text)
        });
        cx.spawn_in(window, async move |editor, cx| {
            let result = task.await;
            _ = cx.update(|window, cx| {
                _ = owner.update(cx, |owner, cx| {
                    owner.finish_gitignore_edit(result.is_ok(), cx)
                });
                match result {
                    Ok(()) => {
                        status::notice(locale::gitignore("saved"), true, cx);
                        if editor
                            .upgrade()
                            .is_some_and(|editor| !editor.read(cx).closed)
                        {
                            window.close_dialog(cx);
                        }
                    }
                    Err(error) => {
                        status::notice(locale::app_error(&error), false, cx);
                        _ = editor.update(cx, |editor, cx| {
                            editor.saving = false;
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let max = (window.viewport_size().height - px(176.)).max(px(76.));
        let height = self.height.min(max);
        let view = cx.weak_entity();
        let resize = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let dragging = view.clone();
                let released = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if !phase.capture()
                        || !event.dragging()
                        || !dragging
                            .upgrade()
                            .is_some_and(|view| view.read(cx).resize.is_some())
                    {
                        return;
                    }
                    _ = dragging.update(cx, |editor, cx| {
                        if let Some((y, height)) = editor.resize {
                            editor.height = (height + event.position.y - y).clamp(px(76.), max);
                            cx.notify();
                        }
                    });
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        _ = released.update(cx, |editor, _| editor.resize = None);
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .p_3()
            .pb(px(16.))
            .rounded(px(12.))
            .bg(rgb(crate::palette::canvas()))
            .child(resize)
            .child(
                div()
                    .id("gitignore-editor-field")
                    .key_context(FIELD_CONTEXT)
                    .relative()
                    .child(
                        Textarea::new(&self.input)
                            .aria_label(locale::gitignore("title"))
                            .appearance(false)
                            .bordered(false)
                            .disabled(!self.loaded)
                            .readonly(self.saving)
                            .h(height)
                            .w_full()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(crate::palette::border_default()))
                            .px(px(10.))
                            .py_2()
                            .font(fonts::mono())
                            .text_size(px(fonts::mono_px(14.)))
                            .line_height(px(fonts::mono_px(20.)))
                            .bg(rgb(crate::palette::elevated())),
                    )
                    .when(self.reading, |field| {
                        field.child(
                            div()
                                .absolute()
                                .top_2()
                                .left(px(10.))
                                .text_size(px(14.))
                                .text_color(rgb(crate::palette::text_muted()))
                                .child(locale::label("Loading…", "正在加载…")),
                        )
                    })
                    .child(
                        div()
                            .id("resize-ignore-editor")
                            .absolute()
                            .bottom(px(2.))
                            .right(px(2.))
                            .size(px(14.))
                            .cursor(CursorStyle::ResizeUpRightDownLeft)
                            .child(div().opacity(0.65).child(icon("resize-corner", 10.)))
                            .capture_any_mouse_down(cx.listener(
                                move |editor, event: &MouseDownEvent, window, cx| {
                                    if event.button == MouseButton::Left {
                                        editor.resize = Some((event.position.y, height));
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    }
                                },
                            )),
                    ),
            )
    }
}
