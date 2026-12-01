//! Sidebar tag list: jump to the tagged commit, and delete from the context menu.
use crate::{context_menu, history::icon, locale, status, ui};
use gitwave_core::{
    application::use_cases::{delete_tag_in_repo, list_tags_in_repo},
    infrastructure::git::tag::TagInfo,
};
use gpui_kit::{
    component::{WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};

#[derive(Clone, Copy)]
enum MenuAction {
    Delete,
}

pub(crate) fn tag_highlighted(selected: Option<&str>, sha: &str) -> bool {
    selected.is_some_and(|selected| !selected.is_empty() && selected == sha)
}

pub(crate) fn tags_collapsible(loaded: bool, failed: bool, count: usize) -> bool {
    loaded && !failed && count > 0
}

pub(crate) fn tag_selectable(sha: &str) -> bool {
    !sha.is_empty()
}

pub(crate) fn starts_collapsed() -> bool {
    true
}

struct TagMenu {
    name: String,
    popup: context_menu::Menu<1>,
}

struct DeletePrompt {
    name: String,
    deleting: bool,
    error: Option<String>,
    dismissed: bool,
    closing: bool,
    panel: WeakEntity<Panel>,
}

pub struct Panel {
    target: crate::history::Repository,
    owner: WeakEntity<crate::repository::RepoView>,
    history: Entity<crate::history::History>,
    entries: Vec<TagInfo>,
    expanded: bool,
    loaded: bool,
    load_error: Option<String>,
    menu: Option<TagMenu>,
    prompt: Option<Entity<DeletePrompt>>,
    dialog_open: bool,
    deleting: bool,
    generation: u64,
    delete_generation: u64,
    active: bool,
}

impl Panel {
    pub fn new(
        target: crate::history::Repository,
        owner: WeakEntity<crate::repository::RepoView>,
        history: Entity<crate::history::History>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        Self {
            target,
            owner,
            history,
            entries: Vec::new(),
            expanded: !starts_collapsed(),
            loaded: false,
            load_error: None,
            menu: None,
            prompt: None,
            dialog_open: false,
            deleting: false,
            generation: 0,
            delete_generation: 0,
            active: false,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.generation += 1;
        self.menu = None;
        // Leave an in-flight delete's generation alone so its result still
        // refreshes this repository. Close the confirmation so it cannot
        // delete a tag from the repository that just left the screen.
        if self.dialog_open {
            self.dialog_open = false;
            if let Some(prompt) = &self.prompt {
                prompt.update(cx, |prompt, cx| {
                    prompt.dismissed = true;
                    cx.notify();
                });
            }
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            list_tags_in_repo(&target.core, &target.workspace, &target.repo)
                .map_err(|error| locale::app_error(&error))
        });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                match result {
                    Ok(entries) => {
                        panel.entries = entries;
                        panel.load_error = None;
                        panel.loaded = true;
                    }
                    Err(error) => panel.load_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn clear_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    pub fn render_menu(&self, owner: WeakEntity<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let name = menu.name.clone();
        let label = name.clone();
        let close_owner = owner.clone();
        let close = move |window: &mut Window, cx: &mut App| {
            _ = close_owner.update(cx, |panel, cx| {
                panel.clear_menu(cx);
                window.prevent_default();
            });
        };
        let apply = move |action: MenuAction, window: &mut Window, cx: &mut App| {
            _ = owner.update(cx, |panel, cx| {
                panel.clear_menu(cx);
                if matches!(action, MenuAction::Delete) {
                    panel.confirm_delete(name.clone(), window, cx);
                }
            });
        };
        Some(menu.popup.render(
            "tag-context-menu",
            label.into(),
            [context_menu::Item {
                action: MenuAction::Delete,
                label: locale::tag_message("menu", "delete").into(),
                icon: "trash",
                enabled: true,
                dangerous: true,
                disabled_hint: None,
                separator_before: false,
            }],
            close,
            apply,
        ))
    }

    fn open_menu(
        &mut self,
        name: String,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |view, cx| {
                view.clear_file_context(cx);
                view.branch_panel()
                    .update(cx, |panel, cx| panel.clear_menu(cx));
                view.clear_remote_menu(cx);
                view.clear_history_menu(cx);
            });
        }
        self.menu = Some(TagMenu {
            name,
            popup: context_menu::Menu::open(origin, window, cx),
        });
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn confirm_delete(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open || window.has_active_dialog(cx) {
            return;
        }
        let panel = cx.weak_entity();
        let prompt = cx.new(|_| DeletePrompt {
            name: name.clone(),
            deleting: false,
            error: None,
            dismissed: false,
            closing: false,
            panel: panel.clone(),
        });
        self.prompt = Some(prompt.clone());
        self.dialog_open = true;
        let title = locale::tag_delete("title").to_owned();
        let dismiss = panel.clone();
        ui::open_dialog(window, cx, move |dialog, _, _| {
            let dismiss = dismiss.clone();
            dialog
                .centered()
                .width(px(420.))
                .rounded(px(12.))
                .bg(rgb(crate::palette::elevated()))
                .border_color(rgb(crate::palette::border()))
                .title(title.clone())
                .on_cancel(move |_, _, cx| {
                    if let Some(panel) = dismiss.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.dialog_open = false;
                            cx.notify();
                        });
                    }
                    true
                })
                .child(prompt.clone())
        });
    }

    fn delete_named(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.deleting {
            return;
        }
        let Some(prompt) = self.prompt.clone() else {
            return;
        };
        let name = prompt.read(cx).name.clone();
        self.deleting = true;
        self.delete_generation += 1;
        let generation = self.delete_generation;
        prompt.update(cx, |prompt, cx| {
            prompt.deleting = true;
            prompt.error = None;
            cx.notify();
        });
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            delete_tag_in_repo(&target.core, &target.workspace, &target.repo, &name)
                .map(|()| name)
                .map_err(|error| locale::app_error(&error))
        });
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            _ = panel.update_in(cx, |panel, window, cx| {
                if panel.delete_generation != generation {
                    return;
                }
                panel.deleting = false;
                match result {
                    Ok(name) => {
                        if panel.dialog_open {
                            panel.dialog_open = false;
                            window.close_dialog(cx);
                        }
                        let message = locale::interpolate(locale::tag_delete("deleted"), |key| {
                            (key == "name").then_some(name.as_str())
                        });
                        status::notice(message, true, cx);
                        panel.refresh_after_delete(cx);
                    }
                    Err(error) => {
                        if panel.dialog_open
                            && let Some(prompt) = &panel.prompt
                        {
                            prompt.update(cx, |prompt, cx| {
                                prompt.deleting = false;
                                prompt.error = Some(error);
                                cx.notify();
                            });
                        } else if panel.active {
                            ui::show_error(error, window, cx);
                        } else {
                            status::notice(error, false, cx);
                        }
                        panel.refresh_after_delete(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_after_delete(&self, cx: &mut Context<Self>) {
        let owner = self.owner.clone();
        cx.defer(move |cx| {
            if let Some(owner) = owner.upgrade() {
                owner.update(cx, |view, cx| view.note_tags_changed(cx));
            }
        });
    }

    fn jump(&self, sha: String, cx: &mut App) {
        if !tag_selectable(&sha) {
            return;
        }
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |view, cx| view.locate(sha, cx));
        }
    }
}

impl Render for DeletePrompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.dismissed && !self.closing {
            self.closing = true;
            cx.defer_in(window, |_, window, cx| {
                window.close_dialog(cx);
            });
        }
        let name = self.name.clone();
        let deleting = self.deleting;
        let description = locale::interpolate(locale::tag_delete("description"), |key| {
            (key == "name").then_some(name.as_str())
        });
        let panel = self.panel.clone();
        let dismiss = self.panel.clone();
        div()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(description)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(12.))
                    .bg(rgb(crate::palette::canvas()))
                    .child(
                        div()
                            .w(px(64.))
                            .text_size(px(13.))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(locale::tag_label("title")),
                    )
                    .child(icon("tag", 12.))
                    .child(div().min_w_0().truncate().child(name.clone())),
            )
            .when_some(self.error.clone(), |body, error| {
                body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0xc23d43))
                        .child(error),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().w(px(108.)).child(ui::button(
                        cx,
                        locale::common("cancel"),
                        true,
                        move |_, window, cx| {
                            if let Some(panel) = dismiss.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.dialog_open = false;
                                    cx.notify();
                                });
                            }
                            window.close_dialog(cx);
                        },
                    )))
                    .child(div().flex_1().child(ui::danger(
                        cx,
                        ui::button(
                            cx,
                            locale::common("delete"),
                            !deleting,
                            move |_, window, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |panel, cx| panel.delete_named(window, cx));
                                }
                            },
                        ),
                    ))),
            )
    }
}

impl Render for Panel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.entries.len();
        let failed = self.load_error.is_some();
        let collapsible = tags_collapsible(self.loaded, failed, count);
        let title = locale::tag_label("title");
        let header = if collapsible {
            crate::empty::disclosure(
                title,
                self.expanded,
                None,
                cx.listener(|panel, _, _, cx| {
                    panel.expanded = !panel.expanded;
                    cx.notify();
                }),
            )
            .into_any_element()
        } else {
            crate::empty::section_title(title).into_any_element()
        };
        let show_body = !collapsible || self.expanded;
        let selected = self.history.read(cx).selected_sha().map(str::to_owned);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(header)
            .when(show_body, |section| {
                section
                    .when_some(self.load_error.clone(), |section, error| {
                        section.child(
                            div()
                                .px_3()
                                .py_1()
                                .text_size(px(12.))
                                .text_color(rgb(0xc23d43))
                                .child(error),
                        )
                    })
                    .when(self.loaded && !failed && count == 0, |section| {
                        section.child(
                            div()
                                .px_3()
                                .py_1()
                                .text_size(px(12.))
                                .text_color(rgb(crate::palette::text_secondary()))
                                .child(locale::tag_label("empty")),
                        )
                    })
                    .when(self.loaded && !failed && count > 0, |section| {
                        let selected = selected.clone();
                        section.children(
                            self.entries
                                .iter()
                                .enumerate()
                                .map(|(index, tag)| tag_row(index, tag, selected.as_deref(), cx)),
                        )
                    })
            })
    }
}

fn tag_row(
    index: usize,
    tag: &TagInfo,
    selected: Option<&str>,
    cx: &mut Context<Panel>,
) -> AnyElement {
    let name = tag.name.clone();
    let sha = tag.sha.clone();
    let highlighted = tag_highlighted(selected, &sha);
    let tooltip = tag.annotation.clone().unwrap_or_else(|| name.clone());
    let short = sha.chars().take(7).collect::<String>();
    let menu_name = name.clone();
    let jump_sha = sha.clone();
    div()
        .id(("tag-row", index))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .h(px(28.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(highlighted, |row| row.bg(rgb(crate::palette::selection())))
        .hover(move |row| {
            row.bg(if highlighted {
                rgb(crate::palette::selection_hover())
            } else {
                rgb(crate::palette::elevated())
            })
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |panel, event: &MouseDownEvent, window, cx| {
                panel.open_menu(menu_name.clone(), event.position, window, cx);
            }),
        )
        .on_click(cx.listener(move |panel, _, _, cx| {
            panel.jump(jump_sha.clone(), cx);
        }))
        .child(icon("tag", 12.))
        .child(
            div()
                .id(("tag-name", index))
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(12.))
                .text_color(rgb(crate::palette::text_secondary()))
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .child(name),
        )
        .when(tag_selectable(&sha), |row| {
            row.child(
                div()
                    .flex_none()
                    .font_family("monospace")
                    .text_size(px(11.))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(format!("({short})")),
            )
        })
        .into_any_element()
}

#[cfg(test)]
#[path = "tag_panel_tests.rs"]
mod tests;
