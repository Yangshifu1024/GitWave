//! Desktop title-bar menus drawn with the workbench's popup styling.
use crate::{fonts, palette};
use gpui_kit::{
    assets::IconName,
    base::LogicalStyledExt as _,
    component::{
        ActiveTheme as _, Icon, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        kbd::Kbd,
        menu::{PopupMenu, PopupMenuItem},
        popover::Popover,
    },
    prelude::*,
    *,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuId {
    File,
    Workspace,
    Repository,
    Branch,
}

impl MenuId {
    fn element_id(self) -> ElementId {
        match self {
            Self::File => "file-application-menu",
            Self::Workspace => "workspace-application-menu",
            Self::Repository => "repository-application-menu",
            Self::Branch => "branch-application-menu",
        }
        .into()
    }
}

pub(crate) fn popup<F>(
    id: MenuId,
    title: &'static str,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
    build: F,
) -> impl IntoElement + use<F>
where
    F: Fn(PopupMenu) -> PopupMenu + 'static,
{
    // The four buttons share one open menu in this window.
    let active = window.use_keyed_state("active-application-menu", cx, |_, _| None::<MenuId>);
    let open = *active.read(cx) == Some(id);
    let menu_state = window.use_keyed_state((id.element_id(), "content"), cx, |_, _| None);
    if !open && menu_state.read(cx).is_some() {
        menu_state.update(cx, |menu, _| *menu = None);
    }
    let close_menu = menu_state.clone();
    let active_on_toggle = active.clone();
    let focus = focus.clone();
    let elevated = rgb(palette::elevated());
    Popover::new(id.element_id())
        .boundary(menu_boundary(window))
        .appearance(false)
        .overlay_closable(false)
        .open(open)
        .offset(px(6.))
        // The outside outline adds 1px to the surface's 7px corner radius.
        .rounded(px(7.))
        .bg(elevated)
        // The compiled Tauri .shadow-modal class uses the same ink in both themes.
        // Clip the Kit shadow and keep the outline outside the surface bounds.
        .overflow_hidden()
        .shadow(vec![
            BoxShadow::new(px(0.), px(12.), hsla(0., 0., 0., 0.18)).blur_radius(px(16.)),
            BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.08)).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(0.), rgb(palette::border_default()).into())
                .spread_radius(px(1.)),
        ])
        .trigger(MenuTrigger {
            id,
            title,
            focus: focus.clone(),
            open: false,
            active: active.clone(),
        })
        .on_open_change(move |open, _, cx| {
            if !open {
                close_menu.update(cx, |menu, _| *menu = None);
            }
            active_on_toggle.update(cx, |active, cx| {
                if *open {
                    *active = Some(id);
                    cx.notify();
                } else if *active == Some(id) {
                    *active = None;
                    cx.notify();
                }
            });
        })
        .content(move |_, window, cx| {
            if let Some(menu) = menu_state.read(cx).clone() {
                return menu_surface(menu, id);
            }
            let menu = PopupMenu::build(window, cx, |menu, _, _| {
                // The items container sits inside the 1px outline.
                build(
                    menu.min_w(px(178.))
                        .accessibility_label(title)
                        .action_context(focus.clone()),
                )
            });
            menu_state.update(cx, |slot, _| *slot = Some(menu.clone()));
            // A controlled Popover schedules its own focus move during
            // render. Focus the menu after that move so its arrows work.
            let menu_focus = menu.focus_handle(cx);
            let active = active.clone();
            window.defer(cx, move |window, cx| {
                if *active.read(cx) == Some(id) {
                    menu_focus.focus(window, cx);
                }
            });

            let popover = cx.weak_entity();
            window
                .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                    _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                })
                .detach();
            menu_surface(menu, id)
        })
}

fn menu_boundary(window: &Window) -> Bounds<Pixels> {
    // React Aria keeps the outside edge of the outline 12px from the viewport.
    let margin = px(13.);
    let inset = window.client_inset().unwrap_or(px(0.));
    let (left, right) = match window.window_decorations() {
        Decorations::Server => (margin, margin),
        Decorations::Client { tiling } => (
            margin + if tiling.left { px(0.) } else { inset },
            margin + if tiling.right { px(0.) } else { inset },
        ),
    };
    let viewport = window.viewport_size();
    Bounds::new(
        point(left, px(0.)),
        size((viewport.width - left - right).max(px(0.)), viewport.height),
    )
}

#[derive(IntoElement)]
struct MenuTrigger {
    id: MenuId,
    title: &'static str,
    focus: FocusHandle,
    open: bool,
    active: Entity<Option<MenuId>>,
}

impl Selectable for MenuTrigger {
    fn selected(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for MenuTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let elevated = rgb(palette::elevated()).into();
        let primary = rgb(palette::text_primary()).into();
        let foreground = if self.open {
            primary
        } else {
            cx.theme().secondary_foreground
        };
        title_button((self.id.element_id(), "trigger"), self.title, &self.focus)
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(foreground)
                    .hover_foreground(primary)
                    .hover(elevated)
                    .active(elevated),
            )
            .open(self.open)
            .on_hover(move |hovered, window, cx| {
                if *hovered && self.active.read(cx).is_some_and(|id| id != self.id) {
                    // Escape should return focus to the newly selected title.
                    self.focus.focus(window, cx);
                    self.active.update(cx, |active, cx| {
                        *active = Some(self.id);
                        cx.notify();
                    });
                }
            })
    }
}

pub(crate) fn title_button(
    id: impl Into<ElementId>,
    title: &'static str,
    focus: &FocusHandle,
) -> Button {
    Button::new(id)
        .small()
        .h(px(28.))
        .px(px(10.))
        .track_focus(focus)
        .accessibility_label(title)
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
}

fn menu_surface(menu: Entity<PopupMenu>, id: MenuId) -> Div {
    let top = px(6.);
    // Compensate for the shorter Kit divider in File without enlarging the
    // Exit hit area into the separator clearance.
    let bottom = if id == MenuId::File { px(9.) } else { top };
    let padding = |height| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .h(height)
            .capture_any_mouse_down(|_, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
            })
    };
    // Register the strips before PopupMenu's outside-press handler.
    div()
        .relative()
        .pt(top)
        .pb(bottom)
        .child(padding(top).top_0())
        .child(padding(bottom).bottom_0())
        .child(div().overflow_hidden().child(menu))
}

pub(crate) fn item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> PopupMenuItem {
    styled_item(label, icon, action, enabled, false, None)
}

pub(crate) fn danger_item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> PopupMenuItem {
    styled_item(label, icon, action, enabled, true, None)
}

pub(crate) fn item_with_shortcut(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    shortcut: &'static str,
) -> PopupMenuItem {
    styled_item(label, icon, action, true, false, Some(shortcut))
}

fn styled_item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
    danger: bool,
    shortcut: Option<&'static str>,
) -> PopupMenuItem {
    PopupMenuItem::element(move |window, cx| {
        // Kit supplies the outer inset and 2px vertical gap. The WebView
        // adds another 6px of inset and an 8px gap before the label.
        div()
            .h(px(36.))
            .px(px(6.))
            .min_w_0()
            .flex()
            .flex_row_dir(cx)
            .items_center()
            .gap_2()
            .when(label.is_ascii(), |row| {
                row.when_some(fonts::application_menu_sans(window, cx), |row, font| {
                    row.font(font)
                })
            })
            .when(danger || !enabled, |row| {
                let ink = if danger {
                    palette::status_danger()
                } else {
                    palette::text_primary()
                };
                row.text_color(rgb(ink).opacity(if enabled { 1. } else { 0.5 }))
            })
            .child(Icon::new(icon).with_size(px(14.)).flex_none())
            .child(div().min_w_0().truncate().child(label))
            .when_some(shortcut, |row, shortcut| {
                row.w_full().child(div().flex_1()).child(
                    Kbd::label(shortcut)
                        .bg(gpui_kit::transparent_black())
                        .text_color(rgb(palette::text_muted()))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .px_2()
                        .whitespace_nowrap(),
                )
            })
    })
    .accessibility_label(label)
    .action(Box::new(action))
    .disabled(!enabled)
}
