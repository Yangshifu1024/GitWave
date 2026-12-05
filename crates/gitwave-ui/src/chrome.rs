use nsh_base::{
    ButtonElement, ContextMenuElement, MenuElement, MenuItemElement, button, context_menu,
    menu_item,
};
use nsh_core::{
    element::{ImageSrc, Svg, svg},
    prelude::*,
};

use crate::ui::theme_class;

pub(crate) mod glyph {
    macro_rules! files {
        ($($name:ident => $file:literal),+ $(,)?) => {
            $(pub const $name: &str = include_str!(concat!("../icons/", $file, ".svg"));)+
        };
    }

    files! {
        ARCHIVE => "archive",
        ARROW_DOWN => "arrow-down",
        FETCH => "arrow-down-up",
        ARROW_UP => "arrow-up",
        CHEVRON => "chevron-down",
        CHEVRON_RIGHT => "chevron-right",
        CHOOSE => "chevrons-up-down",
        CLOCK => "rotate-ccw-clock",
        DIFF => "file-diff",
        FILE => "file",
        FOLDER => "folder",
        GLOBE => "globe",
        KEY => "key",
        KEYBOARD => "keyboard",
        MONITOR => "monitor",
        OPEN_FOLDER => "folder-open",
        WORKSPACE => "folder-git-2",
        BRANCH => "git-branch",
        NAVIGATOR => "panel-left",
        SEARCH => "search",
        SETTINGS => "settings-2",
        SPARKLES => "sparkles",
        TERMINAL => "terminal",
        TAG => "tag",
        TRASH => "trash",
        CLOSE => "x",
    }
}

pub(crate) fn icon(svg_markup: &'static str, size: f32) -> Svg {
    svg(ImageSrc::svg_markup(svg_markup))
        .size(px(size))
        .flex_none()
}

pub(crate) fn disclosure_icon(
    expanded: impl Fn() -> bool + 'static,
    size: f32,
) -> impl IntoElement {
    dynamic(move || {
        let glyph = if expanded() {
            glyph::CHEVRON
        } else {
            glyph::CHEVRON_RIGHT
        };
        icon(glyph, size)
    })
}

pub(crate) fn row_context_menu() -> ContextMenuElement {
    context_menu().popup_class(theme_class(
        "rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-md",
        "rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-lg",
    ))
}

pub(crate) fn popup_menu() -> MenuElement {
    nsh_base::menu().popup_class(theme_class(
        "min-w-[176px] rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-md",
        "min-w-[176px] rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-lg",
    ))
}

pub(crate) fn row_menu_item() -> MenuItemElement {
    menu_item().app_class(theme_class(
        "rounded-sm px-2 py-1 focus:bg-accent focus:text-accent-foreground",
        "rounded-[4px] px-2 py-1 focus:bg-primary focus:text-primary-foreground disabled:text-muted-foreground",
    ))
}

pub(crate) fn tooltip_label(label: impl IntoReactive<SharedString>) -> Text {
    text(label).app_class(
        "rounded-(--radius) border border-border bg-popover px-2 py-1 text-popover-foreground",
    )
}

pub(crate) fn empty_resource(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(label).app_class("px-2 text-[11px] italic text-muted-foreground")
}

pub(crate) fn title_action() -> ButtonElement {
    button().app_class(theme_class(
        "h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-md px-2.5 \
         font-medium text-muted-foreground hover:bg-popover hover:text-foreground \
         focus-visible:border focus-visible:border-ring disabled:opacity-40",
        "h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-[4px] px-2.5 \
         font-medium text-muted-foreground hover:bg-accent hover:text-foreground active:bg-row-selection \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
    ))
}

pub(crate) fn panel_action() -> ButtonElement {
    button().app_class(theme_class(
        "h-7 shrink-0 flex-row items-center gap-1.5 rounded-md border border-border \
         bg-popover px-2 text-xs hover:bg-accent focus-visible:border-ring disabled:opacity-40",
        "h-7 shrink-0 flex-row items-center gap-1.5 rounded-[4px] border border-input \
         bg-card px-2 text-xs text-card-foreground hover:border-ring active:bg-accent \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:border-border disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn primary_action() -> ButtonElement {
    button().app_class(theme_class(
        "h-7 flex-row items-center justify-center rounded-md bg-primary px-2.5 \
         text-primary-foreground disabled:opacity-45",
        "h-7 flex-row items-center justify-center rounded-[4px] bg-primary px-2.5 \
         text-primary-foreground hover:bg-primary-hover active:bg-primary-hover active:opacity-90 \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-2 \
         disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn section_heading(label: impl Fn() -> String + 'static) -> impl IntoElement {
    text(label).app_class("px-1.5 pt-1.5 text-[10px] text-muted-foreground")
}

pub(crate) fn navigation_button() -> ButtonElement {
    button().app_class(theme_class(
        "h-8 w-full flex-row items-center justify-start gap-2 rounded-md border border-transparent \
         px-2 text-[14px] text-muted-foreground selected:text-foreground hover:bg-sidebar-accent \
         selected:border-input selected:bg-row-selection selected:hover:bg-row-selection \
         focus-visible:border-ring selected:focus-visible:border-ring",
        "h-8 w-full flex-row items-center justify-start gap-2 rounded-[4px] border border-transparent \
         px-2 text-[14px] text-muted-foreground selected:text-accent-text hover:bg-sidebar-accent \
         selected:bg-row-selection selected:hover:bg-row-selection \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px]",
    ))
}

pub(crate) fn resource_button() -> ButtonElement {
    button().app_class(theme_class(
        "h-8 w-full flex-row items-center justify-start gap-1.5 rounded-sm px-0.5 \
         text-[11px] text-muted-foreground hover:bg-sidebar-accent hover:text-foreground \
         focus-visible:border-ring disabled:opacity-50",
        "h-8 w-full flex-row items-center justify-start gap-1.5 rounded-[4px] px-0.5 \
         text-[11px] text-muted-foreground hover:bg-sidebar-accent hover:text-foreground \
         active:bg-row-selection focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:opacity-50",
    ))
}

pub(crate) fn resource_disclosure(
    expanded: Signal<bool>,
    title: impl Fn() -> String + 'static,
) -> ButtonElement {
    resource_button()
        .expanded(move || Some(expanded.get()))
        .child(disclosure_icon(move || expanded.get(), 11.0))
        .child(text(title))
}

pub(crate) fn resource_add(title: impl Fn() -> String + 'static) -> ButtonElement {
    button()
        .app_class(theme_class(
            "h-6 w-6 shrink-0 items-center justify-center rounded-sm text-muted-foreground \
             hover:bg-sidebar-accent focus-visible:border-ring disabled:opacity-40",
            "h-6 w-6 shrink-0 items-center justify-center rounded-[4px] text-muted-foreground \
             hover:bg-sidebar-accent hover:text-foreground active:bg-row-selection \
             focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
        ))
        .accessibility_label(move || Some(title().into()))
        .child(text("+"))
}
