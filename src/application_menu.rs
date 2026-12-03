//! Desktop title-bar menus drawn with the workbench's popup styling.
use crate::{fonts, palette};
use gpui_kit::{
    assets::IconName,
    base::{
        A11yDisabledExt as _, LogicalStyledExt as _,
        actions::{Cancel, Confirm, SelectDown, SelectUp},
    },
    component::{
        ActiveTheme as _, FocusableExt as _, Icon, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        kbd::Kbd,
        popover::Popover,
    },
    prelude::*,
    *,
};

const KEY_CONTEXT: &str = "GitWaveApplicationMenu";
actions!(application_menu, [TabForward, TabBackward]);

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", TabForward, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", TabBackward, Some(KEY_CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(KEY_CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(KEY_CONTEXT)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(KEY_CONTEXT)),
        KeyBinding::new("space", Confirm { secondary: false }, Some(KEY_CONTEXT)),
    ]);
}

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
    F: Fn(MenuEntries) -> MenuEntries + 'static,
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
                return menu;
            }
            let entries = build(MenuEntries::default());
            let selected = window
                .last_input_was_keyboard()
                .then(|| entries.0.iter().position(Entry::enabled))
                .flatten();
            let menu_focus = cx.focus_handle();
            let menu = cx.new(|_| Menu {
                title,
                trigger: focus.clone(),
                focus: menu_focus.clone(),
                entries: entries.0,
                selected,
                hovered: None,
                browsing: false,
            });
            menu_state.update(cx, |slot, _| *slot = Some(menu.clone()));
            // Controlled Popover moves focus after render. Then focus the menu
            // so its keyboard listener receives input.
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
            menu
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let elevated = rgb(palette::elevated()).into();
        let primary = rgb(palette::text_primary()).into();
        let foreground = if self.open || focused {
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
            .focus_ring(false)
            .when(focused, |button| button.bg(rgb(palette::row_hover())))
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

#[derive(Default)]
pub(crate) struct MenuEntries(Vec<Entry>);

impl MenuEntries {
    pub(crate) fn item(mut self, item: Command) -> Self {
        self.0.push(Entry::Command(item));
        self
    }

    pub(crate) fn separator(mut self) -> Self {
        self.0.push(Entry::Separator);
        self
    }
}

enum Entry {
    Command(Command),
    Separator,
}

impl Entry {
    fn enabled(&self) -> bool {
        matches!(self, Self::Command(command) if command.enabled)
    }
}

struct Menu {
    title: &'static str,
    trigger: FocusHandle,
    focus: FocusHandle,
    entries: Vec<Entry>,
    selected: Option<usize>,
    hovered: Option<usize>,
    browsing: bool,
}

impl EventEmitter<DismissEvent> for Menu {}

impl Menu {
    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus.contains_focused(window, cx) {
            self.trigger.focus(window, cx);
        }
        cx.emit(DismissEvent);
    }

    fn activate(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Entry::Command(command) = &self.entries[index]
            && command.enabled
        {
            self.trigger.focus(window, cx);
            window.dispatch_action(command.action.boxed_clone(), cx);
            self.dismiss(window, cx);
        }
    }

    fn select(&mut self, forward: bool, cx: &mut Context<Self>) {
        cx.stop_propagation();
        // A click opens without a command. Forward Tab starts keyboard
        // browsing, and the next arrow chooses the first or last command.
        let Some(index) = self.selected else {
            if self.browsing {
                self.selected = if forward {
                    self.entries.iter().position(Entry::enabled)
                } else {
                    self.entries.iter().rposition(Entry::enabled)
                };
                cx.notify();
            }
            return;
        };
        let count = self.entries.len();
        self.selected = (1..=count)
            .map(|step| {
                if forward {
                    (index + step) % count
                } else {
                    (index + count - step) % count
                }
            })
            .find(|&index| self.entries[index].enabled());
        cx.notify();
    }

    fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if let Some(index) = self.selected {
            self.activate(index, window, cx);
        } else if !self.browsing {
            self.dismiss(window, cx);
        }
    }

    fn tab(&mut self, forward: bool, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.browsing = forward;
    }
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = self
            .entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Command(_)))
            .count();
        let mut position = 0;
        let radius = cx.theme().radius.min(px(8.));
        div()
            .id("application-menu")
            .role(Role::Menu)
            .aria_label(self.title)
            .track_focus(&self.focus)
            .on_mouse_down_out(cx.listener(|menu, _, window, cx| menu.dismiss(window, cx)))
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|menu, _: &TabForward, _, cx| menu.tab(true, cx)))
            .on_action(cx.listener(|menu, _: &TabBackward, _, cx| menu.tab(false, cx)))
            .on_action(cx.listener(|menu, _: &SelectDown, _, cx| menu.select(true, cx)))
            .on_action(cx.listener(|menu, _: &SelectUp, _, cx| menu.select(false, cx)))
            .on_action(cx.listener(|menu, _: &Confirm, window, cx| menu.confirm(window, cx)))
            .on_action(cx.listener(|menu, _: &Cancel, window, cx| {
                cx.stop_propagation();
                menu.dismiss(window, cx);
            }))
            .occlude()
            .flex()
            .flex_col()
            .gap_y_0p5()
            .min_w(px(178.))
            .max_w(rems(31.25))
            .px_1()
            .pt(px(10.))
            .pb(px(10.))
            .children(self.entries.iter().enumerate().map(|(index, entry)| {
                match entry {
                    Entry::Separator => div()
                        .my_1()
                        .mx(px(11.))
                        .h(px(1.))
                        .bg(rgb(palette::border()))
                        .into_any_element(),
                    Entry::Command(command) => {
                        position += 1;
                        div()
                            .id(index)
                            .role(Role::MenuItem)
                            .aria_label(command.label)
                            .aria_position_in_set(position)
                            .aria_size_of_set(size)
                            .when(self.selected == Some(index), |row| {
                                row.aria_active_descendant()
                            })
                            .h(px(36.))
                            .mx(px(6.))
                            .px_2()
                            .rounded(radius)
                            .when(command.enabled, |row| {
                                row.when(self.hovered == Some(index), |row| {
                                    row.bg(rgb(palette::secondary()))
                                })
                                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                                .on_hover(cx.listener(move |menu, hovered, _, cx| {
                                    if *hovered {
                                        menu.hovered = Some(index);
                                        menu.selected = Some(index);
                                        cx.notify();
                                    } else if menu.hovered == Some(index) {
                                        menu.hovered = None;
                                        cx.notify();
                                    }
                                }))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(
                                    move |menu, _, window, cx| {
                                        menu.activate(index, window, cx);
                                        cx.stop_propagation();
                                    },
                                ))
                            })
                            .child(command.content(window, cx))
                            .a11y_disabled(!command.enabled)
                            .into_any_element()
                    }
                }
            }))
    }
}

pub(crate) struct Command {
    label: &'static str,
    icon: IconName,
    action: Box<dyn Action>,
    enabled: bool,
    danger: bool,
    shortcut: Option<&'static str>,
}

pub(crate) fn item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> Command {
    Command {
        label,
        icon,
        action: Box::new(action),
        enabled,
        danger: false,
        shortcut: None,
    }
}

pub(crate) fn danger_item(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> Command {
    Command {
        danger: true,
        ..item(label, icon, action, enabled)
    }
}

pub(crate) fn item_with_shortcut(
    label: &'static str,
    icon: IconName,
    action: impl Action,
    shortcut: &'static str,
) -> Command {
    Command {
        shortcut: Some(shortcut),
        ..item(label, icon, action, true)
    }
}

impl Command {
    fn content(&self, window: &mut Window, cx: &mut App) -> Div {
        let label = self.label;
        let ink = if self.danger {
            palette::status_danger()
        } else {
            palette::text_primary()
        };
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_row_dir(cx)
            .items_center()
            .gap_2()
            .text_size(px(14.))
            .text_color(rgb(ink).opacity(if self.enabled { 1. } else { 0.5 }))
            .when(label.is_ascii(), |row| {
                row.when_some(fonts::application_menu_sans(window, cx), |row, font| {
                    // Compensate for the WebKit Linux advance rounding at 14px.
                    row.font(font).text_size(px(14.2))
                })
            })
            .child(Icon::new(self.icon).with_size(px(14.)).flex_none())
            .child(div().min_w_0().truncate().child(label))
            .when_some(self.shortcut, |row, shortcut| {
                row.child(div().flex_1()).child(
                    Kbd::label(shortcut)
                        .bg(gpui_kit::transparent_black())
                        .text_color(rgb(palette::text_muted()))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .px_2()
                        .whitespace_nowrap(),
                )
            })
    }
}
