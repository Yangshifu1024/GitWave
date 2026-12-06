use nsh_base::{
    ButtonElement, ContextMenuElement, MenuElement, MenuItemElement, button, context_menu,
    menu_item,
};
use nsh_core::{element::Svg, prelude::*};

use nsh_icon_phosphor::Icon;

use crate::ui::{style_class, theme_class};

pub(crate) mod glyph {
    use nsh_icon_phosphor::{Icon, Phosphor};

    pub const ARCHIVE: Icon = Phosphor::Archive;
    pub const ARROW_DOWN: Icon = Phosphor::ArrowDown;
    pub const FETCH: Icon = Phosphor::ArrowsDownUp;
    pub const ARROW_UP: Icon = Phosphor::ArrowUp;
    pub const CHEVRON: Icon = Phosphor::CaretDown;
    pub const CHEVRON_RIGHT: Icon = Phosphor::CaretRight;
    pub const CLOCK: Icon = Phosphor::ClockCounterClockwise;
    pub const CODE: Icon = Phosphor::Code;
    pub const COPY: Icon = Phosphor::Copy;
    pub const DIFF: Icon = Phosphor::GitDiff;
    pub const FILE: Icon = Phosphor::File;
    pub const FILE_MINUS: Icon = Phosphor::FileMinus;
    pub const FILE_OUTPUT: Icon = Phosphor::NotePencil;
    pub const FILE_PLUS: Icon = Phosphor::FilePlus;
    pub const FILE_QUESTION_MARK: Icon = Phosphor::FileDashed;
    pub const FOLDER: Icon = Phosphor::Folder;
    pub const GLOBE: Icon = Phosphor::Globe;
    pub const KEY: Icon = Phosphor::Key;
    pub const KEYBOARD: Icon = Phosphor::Keyboard;
    pub const MONITOR: Icon = Phosphor::Monitor;
    pub const OPEN_FOLDER: Icon = Phosphor::FolderOpen;
    pub const WORKSPACE: Icon = Phosphor::Folders;
    pub const BRANCH: Icon = Phosphor::GitBranch;
    pub const NAVIGATOR: Icon = Phosphor::SidebarSimple;
    pub const COLUMNS: Icon = Phosphor::Columns;
    pub const SEARCH: Icon = Phosphor::MagnifyingGlass;
    pub const SETTINGS: Icon = Phosphor::SlidersHorizontal;
    pub const SPARKLES: Icon = Phosphor::Sparkle;
    pub const TERMINAL: Icon = Phosphor::Terminal;
    pub const TAG: Icon = Phosphor::Tag;
    pub const TRASH: Icon = Phosphor::Trash;
    pub const CLOSE: Icon = Phosphor::X;
    pub const PLUS: Icon = Phosphor::Plus;
    pub const CHECK: Icon = Phosphor::Check;
    pub const DOTS_SIX_VERTICAL: Icon = Phosphor::DotsSixVertical;
}

pub(crate) fn icon(symbol: Icon, size: f32) -> Svg {
    nsh_icon_phosphor::icon(symbol).size(px(size)).flex_none()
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
    context_menu().popup_class(style_class(
        "rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-md",
        "rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-lg",
        "rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-popover p-1 text-popover-foreground shadow-lg backdrop-blur-lg",
        "rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-popover p-1 text-popover-foreground shadow-lg backdrop-blur-lg",
    ))
}

pub(crate) fn popup_menu() -> MenuElement {
    nsh_base::menu().popup_class(style_class(
        "min-w-[176px] rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-md",
        "min-w-[176px] rounded-(--radius) border border-border bg-popover p-1 text-popover-foreground shadow-lg",
        "min-w-[176px] rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-popover p-1 text-popover-foreground shadow-lg backdrop-blur-lg",
        "min-w-[176px] rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-popover p-1 text-popover-foreground shadow-lg backdrop-blur-lg",
    ))
}

pub(crate) fn row_menu_item() -> MenuItemElement {
    menu_item().app_class(theme_class(
        "cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 focus:bg-accent focus:text-accent-foreground",
        "cursor-pointer disabled:cursor-default rounded-[4px] px-2 py-1 focus:bg-primary focus:text-primary-foreground disabled:text-muted-foreground",
    ))
}

pub(crate) fn tooltip_label(label: impl IntoReactive<SharedString>) -> Text {
    text(label).app_class(crate::ui::glass_class(
        "rounded-(--radius) border border-border bg-popover px-2 py-1 text-popover-foreground",
        "rounded-(--radius) border border-workbench-glass-border bg-workbench-glass-popover px-2 py-1 text-popover-foreground shadow-md backdrop-blur-md",
    ))
}

pub(crate) fn empty_resource(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(label).app_class("px-2 text-[11px] italic text-workbench-muted")
}

pub(crate) fn title_action() -> ButtonElement {
    button().app_class(style_class(
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-md px-2.5 \
         font-medium text-muted-foreground hover:bg-popover hover:text-foreground \
         focus-visible:border focus-visible:border-ring disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-[4px] px-2.5 \
         font-medium text-muted-foreground hover:bg-accent hover:text-foreground active:bg-row-selection \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-md px-2.5 \
         font-medium text-workbench-muted hover:bg-workbench-glass-control-hover hover:text-foreground \
         focus-visible:border focus-visible:border-ring disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-[4px] px-2.5 \
         font-medium text-workbench-muted hover:bg-workbench-glass-control-hover hover:text-foreground active:bg-row-selection \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
    ))
}

pub(crate) fn workbench_title_action() -> ButtonElement {
    button().app_class(style_class(
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-md px-2.5 \
         font-medium text-workbench-muted hover:bg-popover hover:text-foreground \
         focus-visible:border focus-visible:border-ring disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-[4px] px-2.5 \
         font-medium text-workbench-muted hover:bg-accent hover:text-foreground active:bg-row-selection \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-md px-2.5 \
         font-medium text-workbench-muted hover:bg-workbench-glass-control-hover hover:text-foreground \
         focus-visible:border focus-visible:border-ring disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-[28px] shrink-0 flex-row items-center gap-1.5 rounded-[4px] px-2.5 \
         font-medium text-workbench-muted hover:bg-workbench-glass-control-hover hover:text-foreground active:bg-row-selection \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
    ))
}

pub(crate) fn toolbar_button(
    compact: impl Fn() -> bool + Copy + 'static,
    icon_only: impl Fn() -> bool + Copy + 'static,
) -> ButtonElement {
    let uses_radix = crate::appearance::uses_radix();
    let uses_glass = crate::appearance::uses_glass();
    button().app_class(move || {
        let surface = match (uses_radix(), uses_glass()) {
            (false, false) => "rounded-md hover:bg-popover focus-visible:border focus-visible:border-ring",
            (true, false) => "rounded-[4px] hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px]",
            (false, true) => "rounded-md hover:bg-workbench-glass-control-hover focus-visible:border focus-visible:border-ring",
            (true, true) => "rounded-[4px] hover:bg-workbench-glass-control-hover focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px]",
        };
        let size = if icon_only() {
            "w-7 justify-center px-0"
        } else if compact() {
            "px-1"
        } else {
            "px-2.5"
        };
        Some(format!(
            "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center gap-1.5 font-medium text-workbench-muted hover:text-foreground disabled:opacity-40 {surface} {size}"
        ).into())
    })
}

pub(crate) fn panel_action() -> ButtonElement {
    button().app_class(style_class(
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center gap-1.5 rounded-md border border-border \
         bg-popover px-2 text-xs hover:bg-accent focus-visible:border-ring disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center gap-1.5 rounded-[4px] border border-input \
         bg-card px-2 text-xs text-card-foreground hover:border-ring active:bg-accent \
         focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:border-border disabled:bg-muted disabled:text-muted-foreground",
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center gap-1.5 rounded-md border border-workbench-glass-border \
         bg-workbench-glass-control px-2 text-xs hover:bg-workbench-glass-control-hover \
         focus-visible:border-ring disabled:opacity-40",
        "cursor-pointer disabled:cursor-default h-7 shrink-0 flex-row items-center gap-1.5 rounded-[4px] border border-workbench-glass-border \
         bg-workbench-glass-control px-2 text-xs text-card-foreground hover:border-ring hover:bg-workbench-glass-control-hover \
         active:bg-accent focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:border-border disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn primary_action() -> ButtonElement {
    button().app_class(theme_class(
        "cursor-pointer disabled:cursor-default h-7 flex-row items-center justify-center rounded-md bg-workbench-primary px-2.5 text-workbench-on-primary \
         hover:bg-workbench-primary-hover active:bg-workbench-primary-hover \
         focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-2 \
         disabled:opacity-45",
        "cursor-pointer disabled:cursor-default h-7 flex-row items-center justify-center rounded-[4px] bg-workbench-primary px-2.5 text-workbench-on-primary \
         hover:bg-workbench-primary-hover active:bg-workbench-primary-hover active:opacity-90 \
         focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-2 \
         disabled:bg-muted disabled:text-muted-foreground",
    ))
}

pub(crate) fn navigation_button() -> ButtonElement {
    button().app_class(theme_class(
        "cursor-pointer disabled:cursor-default h-8 w-full flex-row items-center justify-start gap-2 rounded-md border border-transparent \
         px-2 text-[14px] text-foreground hover:bg-sidebar-accent selected:font-medium \
         selected:border-workbench-outline selected:bg-workbench-selection selected:hover:bg-workbench-selection \
         focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px]",
        "cursor-pointer disabled:cursor-default h-8 w-full flex-row items-center justify-start gap-2 rounded-[4px] border border-transparent \
         px-2 text-[14px] text-foreground hover:bg-sidebar-accent selected:font-medium \
         selected:border-workbench-outline selected:bg-workbench-selection selected:hover:bg-workbench-selection \
         focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px]",
    ))
}

pub(crate) fn layout_toggle() -> ButtonElement {
    button().app_class(
        "cursor-pointer disabled:cursor-default rounded-md hover:bg-accent selected:bg-workbench-selection selected:text-workbench-ink \
         selected:outline-1 selected:outline-workbench-outline selected:outline-offset-[-1px] \
         focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px] \
         disabled:opacity-40",
    )
}

pub(crate) fn diff_mode_label(split: bool) -> String {
    if split {
        nsh_core::t!("app.workbench.sideBySide")
    } else {
        nsh_core::t!("app.workbench.unified")
    }
}

pub(crate) fn diff_mode_button(split: Signal<bool>) -> ButtonElement {
    let destination = move || {
        if split.get() {
            nsh_core::t!("diff.toolbar.unifiedView")
        } else {
            nsh_core::t!("diff.toolbar.splitView")
        }
    };
    button()
        .app_class(
            "cursor-pointer disabled:cursor-default rounded-(--radius) bg-workbench-selection text-workbench-ink outline-1 outline-workbench-outline \
             outline-offset-[-1px] hover:bg-workbench-selection focus-visible:outline-2 focus-visible:outline-offset-[-2px]",
        )
        .accessibility_label(move || {
            Some(format!("{} · {}", diff_mode_label(split.get()), destination()).into())
        })
        .tooltip(tooltip_label(destination))
        .on_press(move || split.update(|split| *split = !*split))
}

pub(crate) fn resource_button() -> ButtonElement {
    button().app_class(theme_class(
        "cursor-pointer disabled:cursor-default h-8 w-full flex-row items-center justify-start gap-2 rounded-sm px-0.5 \
         text-[13px] text-foreground hover:bg-sidebar-accent hover:text-foreground \
         focus-visible:border-ring disabled:opacity-50",
        "cursor-pointer disabled:cursor-default h-8 w-full flex-row items-center justify-start gap-2 rounded-[4px] px-0.5 \
         text-[13px] text-foreground hover:bg-sidebar-accent hover:text-foreground \
         active:bg-row-selection focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] \
         disabled:opacity-50",
    ))
}

pub(crate) fn resource_disclosure(
    expanded: Signal<bool>,
    symbol: Icon,
    title: impl Fn() -> String + 'static,
) -> ButtonElement {
    resource_button()
        .expanded(move || Some(expanded.get()))
        .child(disclosure_icon(move || expanded.get(), 11.0))
        .child(icon(symbol, 15.0))
        .child(text(title).truncate())
}

pub(crate) fn resource_add(title: impl Fn() -> String + 'static) -> ButtonElement {
    button()
        .app_class(theme_class(
            "cursor-pointer disabled:cursor-default h-6 w-6 shrink-0 items-center justify-center rounded-sm text-workbench-muted \
             hover:bg-sidebar-accent focus-visible:border-ring disabled:opacity-40",
            "cursor-pointer disabled:cursor-default h-6 w-6 shrink-0 items-center justify-center rounded-[4px] text-workbench-muted \
             hover:bg-sidebar-accent hover:text-foreground active:bg-row-selection \
             focus-visible:outline-2 focus-visible:outline-ring focus-visible:outline-offset-[-1px] disabled:opacity-40",
        ))
        .accessibility_label(move || Some(title().into()))
        .child(icon(glyph::PLUS, 12.0))
}
