//! History row and commit header actions.

use super::History;
use crate::{branch_metadata, branch_panel::DialogSource, context_menu, history::icon, locale};
use gpui_kit::{
    base::{Button, ElementExt},
    component::WindowExt,
    prelude::*,
    *,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
enum Action {
    NewBranch,
    Tag,
}

enum Popup {
    History(context_menu::Menu<2>),
    More(context_menu::Menu<1>),
}

pub(super) struct CommitMenu {
    sha: String,
    source: FocusHandle,
    popup: Popup,
}

impl History {
    fn menu_available(&self, window: &mut Window, cx: &mut App) -> bool {
        !window.has_active_dialog(cx)
            && self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).shows_history())
    }

    pub(super) fn open_row_menu(
        &mut self,
        sha: String,
        source: FocusHandle,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.menu_available(window, cx) {
            return;
        }
        self.select(sha.clone(), cx);
        let popup = Popup::History(context_menu::Menu::with_layout(
            origin,
            context_menu::MenuLayout::History,
            window,
            cx,
        ));
        self.show_menu(sha, source, popup, window, cx);
    }

    fn open_more_menu(
        &mut self,
        sha: String,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected.as_deref() != Some(sha.as_str()) || !self.menu_available(window, cx) {
            return;
        }
        let popup = Popup::More(context_menu::Menu::with_layout(
            anchor,
            context_menu::MenuLayout::Dropdown,
            window,
            cx,
        ));
        self.show_menu(sha, self.more_focus.clone(), popup, window, cx);
    }

    fn show_menu(
        &mut self,
        sha: String,
        source: FocusHandle,
        popup: Popup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        _ = self
            .owner
            .update(cx, |owner, cx| owner.clear_sidebar_menus(cx));
        self.commit_menu = Some(CommitMenu { sha, source, popup });
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn clear_commit_menu(&mut self, cx: &mut Context<Self>) {
        if self.commit_menu.take().is_some() {
            cx.notify();
        }
    }

    fn dismiss_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let menu = self.commit_menu.take()?;
        let source = if menu.source.is_rendered(window) {
            &menu.source
        } else {
            &self.list_focus
        };
        source.focus(window, cx);
        cx.notify();
        Some(menu.sha)
    }

    fn apply(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sha) = self.dismiss_menu(window, cx) else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if window.has_active_dialog(cx) || !owner.read(cx).shows_history() {
            return;
        }
        let branches = owner.read(cx).branch_panel();
        branches.update(cx, |panel, cx| match action {
            Action::Tag => panel.open_tags(sha, DialogSource::History, window, cx),
            Action::NewBranch => {
                let short = sha.chars().take(7).collect();
                panel.open_metadata(
                    branch_metadata::Kind::Create { tip: sha },
                    short,
                    DialogSource::History,
                    window,
                    cx,
                );
            }
        });
    }

    pub(crate) fn render_commit_menu(
        &self,
        owner: WeakEntity<Self>,
        can_write: bool,
    ) -> Option<AnyElement> {
        let menu = self.commit_menu.as_ref()?;
        let close_owner = owner.clone();
        let close = move |window: &mut Window, cx: &mut App| {
            _ = close_owner.update(cx, |history, cx| history.dismiss_menu(window, cx));
        };
        let apply = move |action, window: &mut Window, cx: &mut App| {
            _ = owner.update(cx, |history, cx| history.apply(action, window, cx));
        };
        let item = |action, section, key, icon| context_menu::Item {
            action,
            label: locale::commit_message(section, key),
            icon,
            enabled: can_write,
            dangerous: false,
            disabled_hint: None,
        };
        Some(match &menu.popup {
            Popup::History(popup) => popup.render(
                "history-commit-menu",
                menu.sha.clone().into(),
                [
                    item(Action::NewBranch, "menu", "newBranch", "git-branch"),
                    item(Action::Tag, "menu", "newTag", "tag"),
                ],
                close,
                apply,
            ),
            Popup::More(popup) => popup.render(
                "commit-more-menu",
                locale::commit_message("header", "moreActions").into(),
                [item(Action::Tag, "header", "tag", "tag")],
                close,
                apply,
            ),
        })
    }

    pub(super) fn more_actions(&self, sha: &str, cx: &Context<Self>) -> impl IntoElement + use<> {
        let label = locale::commit_message("header", "moreActions");
        let origin = Rc::new(Cell::new(Point::default()));
        let click_origin = origin.clone();
        let sha = sha.to_owned();
        div()
            .id("commit-more-trigger")
            .flex_none()
            .on_prepaint(move |bounds, _, _| origin.set(bounds.bottom_right()))
            .child(
                Button::new("commit-more-actions")
                    .track_focus(&self.more_focus)
                    .accessibility_label(label)
                    .aria_expanded(
                        self.commit_menu
                            .as_ref()
                            .is_some_and(|menu| matches!(menu.popup, Popup::More(_))),
                    )
                    .h(px(28.))
                    .px(px(8.))
                    .gap_2()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|button| button.bg(rgb(0xececee)))
                    .focus_visible(|button| button.border_1().border_color(rgb(0x0485f7)))
                    .child(label)
                    .child(icon("chevron-down", 12.))
                    .on_click(cx.listener(move |history, _, window, cx| {
                        history.open_more_menu(sha.clone(), click_origin.get(), window, cx);
                    })),
            )
    }
}
