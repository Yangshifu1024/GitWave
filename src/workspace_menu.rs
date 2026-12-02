//! The sidebar workspace selector. GitWave's menu uses the document's
//! keyboard navigation and shows the active workspace independently of focus.
use crate::locale::matches_search_prefix as matches_query;
use crate::{Workbench, commit_header::chinese_ui, data, history::icon};
use gitwave_core::domain::workspace::Workspace;
use gpui_kit::{base::Popup, prelude::*, *};
use std::time::{Duration, Instant};

const MENU_CONTEXT: &str = "GitWaveWorkspaceMenu";
const MENU_HEADER_HEIGHT: f32 = 31.;
const MENU_ROW_HEIGHT: f32 = 38.;
/// Top padding, the taller bottom padding, and the top and bottom borders.
const MENU_CHROME_HEIGHT: f32 = 4. + 9. + 2.;

/// Painted height of the workspace menu. Matches the header, each row, the
/// padding, and the border, so the card does not grow a scrollbar while the
/// rows still fit.
fn menu_content_height(listed: usize) -> f32 {
    MENU_CHROME_HEIGHT + MENU_HEADER_HEIGHT + MENU_ROW_HEIGHT * listed.max(1) as f32
}
pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", Unbind("root::Tab".into()), Some(MENU_CONTEXT)),
        KeyBinding::new(
            "shift-tab",
            Unbind("root::TabPrev".into()),
            Some(MENU_CONTEXT),
        ),
    ]);
}

pub(super) struct WorkspaceMenu {
    trigger: FocusHandle,
    menu: FocusHandle,
    rows: Vec<(usize, FocusHandle)>,
    scroll: ScrollHandle,
    open: bool,
    focused: Option<usize>,
    typed: String,
    last_typed: Option<Instant>,
}

impl WorkspaceMenu {
    pub(super) fn new(count: usize, cx: &mut App) -> Self {
        Self {
            trigger: cx.focus_handle(),
            menu: cx.focus_handle(),
            rows: (0..count).map(|index| (index, cx.focus_handle())).collect(),
            scroll: ScrollHandle::new(),
            open: false,
            focused: None,
            typed: String::new(),
            last_typed: None,
        }
    }

    pub(super) fn add_workspace(&mut self, index: usize, position: usize, cx: &mut App) {
        self.rows.insert(position, (index, cx.focus_handle()));
    }

    pub(super) fn sort_by_last_update(&mut self, workspaces: &[Workspace]) {
        self.rows
            .sort_by_key(|(index, _)| std::cmp::Reverse(workspaces[*index].updated_at));
    }

    pub(super) fn remove_workspace(&mut self, removed: usize) {
        self.rows.retain_mut(|(index, _)| {
            if let Some(next) = data::workspace_index_after_removal(*index, removed) {
                *index = next;
                true
            } else {
                false
            }
        });
        self.focused = None;
    }

    pub(super) fn focus_trigger(&self, window: &mut Window, cx: &mut App) {
        self.trigger.focus(window, cx);
    }

    fn focus(&mut self, i: Option<usize>, window: &mut Window, cx: &mut App) {
        self.focused = i;
        if let Some(i) = i {
            self.rows[i].1.focus(window, cx);
            self.scroll.scroll_to_item(i + 1); // header is the first child
        } else {
            self.menu.focus(window, cx);
        }
    }
}

fn title() -> &'static str {
    if chinese_ui() {
        "工作区"
    } else {
        "Workspaces"
    }
}

impl Workbench {
    fn open_workspace_menu(
        &mut self,
        focused: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu.open = true;
        self.menu.typed.clear();
        self.menu.last_typed = None;
        self.menu.scroll.set_offset(Default::default());
        self.menu.focus(focused, w, cx);
        cx.notify();
    }

    pub(super) fn close_workspace_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.menu.open {
            return;
        }
        self.menu.open = false;
        self.menu.focused = None;
        self.menu.trigger.focus(w, cx);
        cx.notify();
    }

    fn menu_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let count = self.menu.rows.len();
        let first = (count > 0).then_some(0);
        let last = count.checked_sub(1);
        if !self.menu.open {
            let target = match key.key.as_str() {
                "up" => last,
                "down" | "enter" | "space" => first,
                _ => return,
            };
            self.open_workspace_menu(target, w, cx);
        } else {
            let now = Instant::now();
            if self
                .menu
                .last_typed
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1))
            {
                self.menu.typed.clear();
            }
            match key.key.as_str() {
                "escape" => self.close_workspace_menu(w, cx),
                // The reference menu keeps Tab and Shift+Tab on the focused entry.
                "tab" => {}
                "enter" | "space" if key.key == "enter" || self.menu.typed.is_empty() => {
                    if let Some(i) = self.menu.focused {
                        self.select_workspace(self.menu.rows[i].0, cx);
                        self.close_workspace_menu(w, cx);
                    }
                }
                // The reference scrolls the popover around the menu. Its list
                // delegate treats the menu itself as one page, even at 48 items.
                "pageup" | "pagedown" => {
                    if self.menu.focused.is_some() {
                        self.menu
                            .focus(if key.key == "pageup" { first } else { last }, w, cx);
                    }
                }
                "home" | "end" | "down" | "up" => {
                    let i = match key.key.as_str() {
                        "home" => first,
                        "end" => last,
                        "up" => self.menu.focused.and_then(|i| i.checked_sub(1)).or(last),
                        _ => self.menu.focused.map(|i| (i + 1) % count).or(first),
                    };
                    self.menu.focus(i, w, cx);
                }
                _ if !key.modifiers.control
                    && !key.modifiers.platform
                    && !key.modifiers.alt
                    && (key.key == "space"
                        || key.key_char.as_deref().unwrap_or(&key.key).chars().count() == 1) =>
                {
                    self.menu.last_typed = Some(now);
                    let character = if key.key == "space" {
                        " "
                    } else {
                        key.key_char.as_deref().unwrap_or(&key.key)
                    };
                    self.menu.typed.push_str(character);
                    let query: Vec<_> = self.menu.typed.encode_utf16().collect();
                    let start = self.menu.focused.unwrap_or(0);
                    let matched = (start..count).chain(0..start).find(|&i| {
                        matches_query(&self.catalog.workspaces[self.menu.rows[i].0].name, &query)
                    });
                    if let Some(i) = matched {
                        self.menu.focus(Some(i), w, cx);
                    } else if key.key != "space" {
                        self.menu.typed.clear();
                        self.menu.last_typed = None;
                        return;
                    }
                }
                _ => return,
            }
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn workspace_menu_backdrop(
        &self,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.menu.open.then(|| {
            div()
                .id("workspace-menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(|v, _, w, cx| {
                    v.close_workspace_menu(w, cx);
                    cx.stop_propagation();
                }))
        })
    }

    pub(super) fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Div {
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(crate::palette::canvas()))
            .child(
                div()
                    .flex_none()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(crate::palette::border()))
                    .child(self.workspace_menu(window, cx))
                    .when(self.workspace.is_some(), |sidebar| {
                        sidebar
                            .child(
                                crate::empty::section_title(crate::locale::label(
                                    "Repositories",
                                    "仓库",
                                ))
                                .px_1(),
                            )
                            .child(self.repository_list(cx))
                    }),
            )
    }

    fn workspace_menu(&self, w: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let workspace = self.workspace.map(|i| &self.catalog.workspaces[i]);
        let text = workspace.map_or(title(), |ws| ws.name.as_str()).to_owned();
        let count = workspace.map_or(0, |ws| ws.repos.len());
        let detail = if workspace.is_none() {
            crate::locale::label("Choose a workspace", "选择工作区").to_owned()
        } else if chinese_ui() {
            format!("{count} 个仓库")
        } else if count == 1 {
            "1 repository".to_owned()
        } else {
            format!("{count} repositories")
        };
        let open = self.menu.open;
        let trigger = div()
            .id("workspace-selector")
            .role(Role::ComboBox)
            .track_focus(&self.menu.trigger)
            .tab_stop(true)
            .aria_label(text.clone())
            .aria_expanded(open)
            .w_full()
            .h(px(44.))
            .px(px(6.))
            .gap(px(8.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .text_size(px(12.))
            .hover(|d| d.bg(rgb(crate::palette::row_hover())))
            .when(open, |d| d.bg(rgb(crate::palette::row_hover())))
            .focus_visible(|d| d.border_color(rgb(crate::palette::accent())))
            .child(
                div()
                    .flex_none()
                    .size(px(29.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(rgb(crate::palette::secondary()))
                    .child(icon("folder-git-2", 15.)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(10.))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .opacity(0.7)
                    .child(icon("chevrons-up-down", 12.)),
            )
            .capture_key_down(cx.listener(Self::menu_key))
            .on_click(cx.listener(|v, _, w, cx| {
                if v.menu.open {
                    v.close_workspace_menu(w, cx);
                } else {
                    v.open_workspace_menu(None, w, cx);
                }
            }));
        let popup = Popup::new("workspaces", trigger).offset(px(6.));
        if !open {
            return popup;
        }
        let listed = self.menu.rows.len().max(1);
        let max_height = (w.viewport_size().height - px(108.)).max(px(40.));
        // A scrolling flex column collapses to the first workspace and clips
        // the rest, so they cannot be selected. Size the menu to its rows.
        let full_height = px(menu_content_height(listed));
        let menu_height = full_height.min(max_height);
        let mut menu = div()
            .id("workspace-menu")
            .key_context(MENU_CONTEXT)
            .role(Role::Menu)
            .aria_label(text)
            .track_focus(&self.menu.menu)
            .when(full_height > max_height, |menu| {
                menu.overflow_y_scroll().track_scroll(&self.menu.scroll)
            })
            .occlude()
            .min_w(px(200.))
            .max_w(w.viewport_size().width - px(16.))
            .h(menu_height)
            .max_h(menu_height)
            .p(px(4.))
            .pb(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(crate::palette::border_default()))
            .bg(rgb(crate::palette::elevated()))
            .shadow_lg()
            .capture_key_down(cx.listener(Self::menu_key))
            .child(
                div()
                    .flex_none()
                    .h(px(31.))
                    .pt(px(4.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(title()),
            );
        if self.catalog.workspaces.is_empty() {
            let empty = if chinese_ui() {
                "暂无工作区"
            } else {
                "No workspaces"
            };
            menu = menu.child(
                gpui_kit::base::Button::new("no-workspaces")
                    .disabled(true)
                    .role(Role::MenuItem)
                    .accessibility_label(empty)
                    .flex_none()
                    .h(px(38.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .justify_start()
                    .text_size(px(14.))
                    .opacity(0.5)
                    .child(empty),
            );
        }
        for (i, (index, focus)) in self.menu.rows.iter().enumerate() {
            let index = *index;
            let ws = &self.catalog.workspaces[index];
            let row = div()
                .id(("workspace-item", index))
                .track_focus(focus)
                .role(Role::MenuItem)
                .aria_label(ws.name.clone())
                .flex_none()
                .flex()
                .items_center()
                .h(px(38.))
                .px(px(14.))
                .gap_2()
                .cursor_pointer()
                .rounded(px(6.))
                .text_size(px(14.))
                .hover(|d| d.bg(rgb(crate::palette::row_hover())))
                .when(self.menu.focused == Some(i), |d| {
                    d.bg(rgb(crate::palette::row_hover()))
                })
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .when(Some(index) == self.workspace, |d| {
                            d.child(icon("check", 13.))
                        }),
                )
                .child(div().min_w_0().truncate().child(ws.name.clone()))
                .on_mouse_move(cx.listener(move |v, _, w, cx| {
                    if v.menu.focused != Some(i) {
                        v.menu.focus(Some(i), w, cx);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |v, _, w, cx| {
                    v.select_workspace(index, cx);
                    v.close_workspace_menu(w, cx);
                }));
            menu = menu.child(row);
        }
        popup.content(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::{matches_query, menu_content_height};
    #[test]
    fn menu_search_ignores_case_and_combines_words_in_a_single_prefix() {
        for (name, query) in [
            ("Observatory", "o"),
            ("Équipe", "e"),
            ("GPUI Replay", "gpui r"),
            ("🪴 Workspace", "🪴 w"),
        ] {
            assert!(
                matches_query(name, &query.encode_utf16().collect::<Vec<_>>()),
                "{name}: {query}"
            );
        }
    }

    #[test]
    fn menu_height_fits_the_painted_rows_before_it_scrolls() {
        assert_eq!(menu_content_height(1), 84.);
        assert_eq!(menu_content_height(2), 122.);
        let cap = 800. - 52.;
        assert!(menu_content_height(15) <= cap);
        assert!(menu_content_height(19) > cap);
    }
}
