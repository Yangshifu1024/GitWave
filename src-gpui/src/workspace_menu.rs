//! The action bar's workspace selector. GitWave's menu uses the document's
//! keyboard navigation and shows the active workspace independently of focus.
use crate::{Workbench, commit_header::chinese_ui, history::icon};
use gpui_kit::{base::Popup, prelude::*, *};
use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationType,
};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

const MENU_CONTEXT: &str = "GitWaveWorkspaceMenu";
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

// React Aria compares a prefix of the same UTF-16 length with base sensitivity.
fn matches_query(name: &str, query: &[u16]) -> bool {
    static COLLATOR: OnceLock<CollatorBorrowed<'static>> = OnceLock::new();
    let collator = COLLATOR.get_or_init(|| {
        let mut options = CollatorOptions::default();
        options.strength = Some(Strength::Primary);
        let mut prefs: CollatorPreferences = crate::locale::system()
            .map(|mut locale| {
                // POSIX file ordering distinguishes case even at primary strength.
                // The menu uses the language’s case-insensitive search tailoring.
                locale
                    .id
                    .variants
                    .remove(&icu_locale_core::subtags::variant!("posix"));
                locale.into()
            })
            .unwrap_or_default();
        prefs.collation_type = Some(CollationType::Search);
        Collator::try_new(prefs, options).unwrap_or_else(|_| {
            Collator::try_new(Default::default(), options).expect("compiled root collation")
        })
    });
    let prefix: Vec<_> = name.encode_utf16().take(query.len()).collect();
    collator.compare_utf16(&prefix, query).is_eq()
}

pub(super) struct WorkspaceMenu {
    trigger: FocusHandle,
    menu: FocusHandle,
    rows: Vec<FocusHandle>,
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
            rows: (0..count).map(|_| cx.focus_handle()).collect(),
            scroll: ScrollHandle::new(),
            open: false,
            focused: None,
            typed: String::new(),
            last_typed: None,
        }
    }

    fn focus(&mut self, i: Option<usize>, window: &mut Window, cx: &mut App) {
        self.focused = i;
        if let Some(i) = i {
            self.rows[i].focus(window, cx);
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

    fn close_workspace_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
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
                        self.select_workspace(i, cx);
                        self.close_workspace_menu(w, cx);
                    }
                }
                "pageup" | "pagedown" => {
                    if let (Some(i), Some(last)) = (self.menu.focused, last) {
                        let page =
                            (self.menu.scroll.bounds().size.height / px(38.)).ceil() as usize;
                        let step = page.saturating_sub(1);
                        let next = if key.key == "pageup" {
                            i.saturating_sub(step)
                        } else {
                            i.saturating_add(step).min(last)
                        };
                        self.menu.focus(Some(next), w, cx);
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
                    let matched = (start..count)
                        .chain(0..start)
                        .find(|&i| matches_query(&self.catalog.workspaces[i].name, &query));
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

    pub(super) fn workspace_menu(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let text = self
            .catalog
            .workspaces
            .get(self.workspace)
            .map(|ws| ws.name.as_str())
            .unwrap_or(title())
            .to_owned();
        let open = self.menu.open;
        let trigger = div()
            .id("workspace-selector")
            .role(Role::ComboBox)
            .track_focus(&self.menu.trigger)
            .tab_stop(true)
            .aria_label(text.clone())
            .aria_expanded(open)
            .h(px(28.))
            .px(px(10.))
            .gap(px(6.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(0xcbcbcf))
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(rgb(0x55555b))
            .hover(|d| d.bg(rgb(0xdfdfdf)))
            .when(open, |d| d.bg(rgb(0xdfdfdf)))
            .focus_visible(|d| d.border_color(rgb(0x0485f7)))
            .child(icon("folder-git-2", 14.))
            .child(div().max_w(px(180.)).truncate().child(text.clone()))
            .child(div().opacity(0.7).child(icon("chevron-down", 12.)))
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
        let mut menu = div()
            .id("workspace-menu")
            .key_context(MENU_CONTEXT)
            .role(Role::Menu)
            .aria_label(text)
            .track_focus(&self.menu.menu)
            .track_scroll(&self.menu.scroll)
            .overflow_y_scroll()
            .occlude()
            .min_w(px(200.))
            .max_w(w.viewport_size().width - px(16.))
            .max_h((w.viewport_size().height - px(52.)).max(px(40.)))
            .flex()
            .flex_col()
            .p(px(4.))
            .pb(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(0xcbcbcf))
            .bg(rgb(0xf4f4f5))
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
                    .text_color(rgb(0x85858b))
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
        for (i, ws) in self.catalog.workspaces.iter().enumerate() {
            let row = div()
                .id(("workspace-item", i))
                .track_focus(&self.menu.rows[i])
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
                .hover(|d| d.bg(rgb(0xdfdfe1)))
                .when(self.menu.focused == Some(i), |d| d.bg(rgb(0xdfdfe1)))
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .when(i == self.workspace, |d| d.child(icon("check", 13.))),
                )
                .child(div().min_w_0().truncate().child(ws.name.clone()))
                .on_mouse_move(cx.listener(move |v, _, w, cx| {
                    if v.menu.focused != Some(i) {
                        v.menu.focus(Some(i), w, cx);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |v, _, w, cx| {
                    v.select_workspace(i, cx);
                    v.close_workspace_menu(w, cx);
                }));
            menu = menu.child(row);
        }
        popup.content(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::matches_query;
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
}
