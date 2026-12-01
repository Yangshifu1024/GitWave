//! Desktop title-bar menus drawn with the workbench's popup styling.
use crate::palette;
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        menu::{PopupMenu, PopupMenuItem},
        popover::Popover,
    },
    prelude::*,
    *,
};

pub(crate) fn popup<F>(
    id: &'static str,
    title: &'static str,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
    build: F,
) -> impl IntoElement + use<F>
where
    F: Fn(PopupMenu) -> PopupMenu + 'static,
{
    let menu_state = window.use_keyed_state((ElementId::from(id), "content"), cx, |_, _| None);
    let close_menu = menu_state.clone();
    let focus = focus.clone();
    let elevated = rgb(palette::elevated());
    Popover::new(id)
        .appearance(false)
        .overlay_closable(false)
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
        })
        .on_open_change(move |open, _, cx| {
            if !open {
                close_menu.update(cx, |menu, _| *menu = None);
            }
        })
        .content(move |_, window, cx| {
            if let Some(menu) = menu_state.read(cx).clone() {
                return menu_surface(menu);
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
            menu.focus_handle(cx).focus(window, cx);

            let popover = cx.weak_entity();
            window
                .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                    _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                })
                .detach();
            menu_surface(menu)
        })
}

#[derive(IntoElement)]
struct MenuTrigger {
    id: &'static str,
    title: &'static str,
    focus: FocusHandle,
    open: bool,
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
        Button::new((ElementId::from(self.id), "trigger"))
            .small()
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(foreground)
                    .hover_foreground(primary)
                    .hover(elevated)
                    .active(elevated),
            )
            .open(self.open)
            .h(px(28.))
            .track_focus(&self.focus)
            .label(self.title)
    }
}

fn menu_surface(menu: Entity<PopupMenu>) -> Div {
    let padding_height = px(6.);
    let padding = || {
        div()
            .absolute()
            .left_0()
            .right_0()
            .h(padding_height)
            .capture_any_mouse_down(|_, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
            })
    };
    // Register the strips before PopupMenu's outside-press handler.
    div()
        .relative()
        .py(padding_height)
        .child(padding().top_0())
        .child(padding().bottom_0())
        .child(div().overflow_hidden().child(menu))
}

pub(crate) fn item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> PopupMenuItem {
    styled_item(label, icon, action, enabled, None)
}

pub(crate) fn danger_item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> PopupMenuItem {
    let color = rgb(palette::status_danger()).opacity(if enabled { 1. } else { 0.5 });
    styled_item(label, icon, action, enabled, Some(color.into()))
}

fn styled_item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
    color: Option<Hsla>,
) -> PopupMenuItem {
    // GPUI Kit adds a 2px gap between rows.
    PopupMenuItem::element(move |_, _| {
        div().h(px(36.)).min_w_0().flex().items_center().child(
            div()
                .truncate()
                .when_some(color, |label, color| label.text_color(color))
                .child(label),
        )
    })
    .accessibility_label(label)
    .icon(
        Icon::new(icon)
            .with_size(px(14.))
            .when_some(color, |icon, color| icon.text_color(color)),
    )
    .action(Box::new(action))
    .disabled(!enabled)
}
