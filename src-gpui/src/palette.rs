//! Light-theme accent from the stored WebView palette.
//!
//! Native Blue keeps the preview's existing blue. Tide uses the light accent
//! from the original tokens. Dark surfaces are not applied here.
use std::sync::OnceLock;

const NATIVE: u32 = 0x0485f7;
const NATIVE_HOVER: u32 = 0x1477cb;
const NATIVE_DISABLED: u32 = 0x78b9ee;
const NATIVE_CANVAS: u32 = 0xececee;
const NATIVE_PANEL: u32 = 0xf8f8f8;
const NATIVE_ELEVATED: u32 = 0xf4f4f5;
const NATIVE_BORDER: u32 = 0xdbdbdd;
const NATIVE_BORDER_DEFAULT: u32 = 0xcbcbcf;
const NATIVE_BORDER_STRONG: u32 = 0xa9a9ae;
const TIDE: u32 = 0x1a8f8a;
const TIDE_HOVER: u32 = 0x157873;
// The credential form uses a solid pale primary while the fields are empty.
// Tide is the light accent mixed about halfway toward the dialog background
// `0xf4f4f5`, which is the same kind of pale fill as the existing native blue.
const TIDE_DISABLED: u32 = 0x83c0be;
const TIDE_CANVAS: u32 = 0xf4f6f8;
const TIDE_PANEL: u32 = 0xf4f6f8;
const TIDE_ELEVATED: u32 = 0xeef1f4;
const TIDE_BORDER: u32 = 0xd5dce2;
const TIDE_BORDER_DEFAULT: u32 = 0xc5cdd4;
const TIDE_BORDER_STRONG: u32 = 0x9aa4ae;
const NATIVE_SECONDARY: u32 = 0xdfdfdf;
const TIDE_SECONDARY: u32 = 0xe6ebef;
// Menu and list rows use a hover one step off the native secondary token.
// Tide uses the secondary token itself.
const NATIVE_ROW_HOVER: u32 = 0xdfdfe1;
// Selected rows are the accent at 10% over the surface behind them.
// The sidebar wash matches #0485f7 over the canvas #ececee. History rows sit
// on the panel and keep the measured #dfedf8. Tide canvas and panel are both
// #f4f6f8, so both washes are #1a8f8a at 10% over that surface.
const NATIVE_SELECTION: u32 = 0xd5e2ef;
const NATIVE_HISTORY_SELECTION: u32 = 0xdfedf8;
const TIDE_SELECTION: u32 = 0xdeeced;
// Selected-row hover is the stronger wash. Native stays the measured
// #c9ddf0. Tide is the light accent at 15% over the tide canvas #f4f6f8.
const NATIVE_SELECTION_HOVER: u32 = 0xc9ddf0;
const TIDE_SELECTION_HOVER: u32 = 0xd3e7e7;
// Scrollbar thumbs use the light token. Tide is #b4bec6. Native stays #b9b9bd.
const NATIVE_SCROLLBAR: u32 = 0xb9b9bd;
const TIDE_SCROLLBAR: u32 = 0xb4bec6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Chrome {
    canvas: u32,
    panel: u32,
    elevated: u32,
    border: u32,
    border_default: u32,
    border_strong: u32,
    secondary: u32,
}

const NATIVE_CHROME: Chrome = Chrome {
    canvas: NATIVE_CANVAS,
    panel: NATIVE_PANEL,
    elevated: NATIVE_ELEVATED,
    border: NATIVE_BORDER,
    border_default: NATIVE_BORDER_DEFAULT,
    border_strong: NATIVE_BORDER_STRONG,
    secondary: NATIVE_SECONDARY,
};
const TIDE_CHROME: Chrome = Chrome {
    canvas: TIDE_CANVAS,
    panel: TIDE_PANEL,
    elevated: TIDE_ELEVATED,
    border: TIDE_BORDER,
    border_default: TIDE_BORDER_DEFAULT,
    border_strong: TIDE_BORDER_STRONG,
    secondary: TIDE_SECONDARY,
};

static CHROME: OnceLock<Chrome> = OnceLock::new();

const NATIVE_TEXT: u32 = 0x1b1b1d;
const NATIVE_TEXT_SECONDARY: u32 = 0x55555b;
const NATIVE_TEXT_MUTED: u32 = 0x85858b;
const TIDE_TEXT: u32 = 0x1b2228;
const TIDE_TEXT_SECONDARY: u32 = 0x4a5560;
const TIDE_TEXT_MUTED: u32 = 0x7a8692;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Ink {
    primary: u32,
    secondary: u32,
    muted: u32,
}

const NATIVE_INK: Ink = Ink {
    primary: NATIVE_TEXT,
    secondary: NATIVE_TEXT_SECONDARY,
    muted: NATIVE_TEXT_MUTED,
};
const TIDE_INK: Ink = Ink {
    primary: TIDE_TEXT,
    secondary: TIDE_TEXT_SECONDARY,
    muted: TIDE_TEXT_MUTED,
};

static INK: OnceLock<Ink> = OnceLock::new();

static ACCENT: OnceLock<u32> = OnceLock::new();

pub(crate) fn color(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE,
        _ => NATIVE,
    }
}

pub(crate) fn hover(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_HOVER,
        _ => NATIVE_HOVER,
    }
}

fn chrome(stored: Option<&str>) -> Chrome {
    match stored {
        Some("tide") => TIDE_CHROME,
        _ => NATIVE_CHROME,
    }
}

fn ink(stored: Option<&str>) -> Ink {
    match stored {
        Some("tide") => TIDE_INK,
        _ => NATIVE_INK,
    }
}

pub(crate) fn use_stored(stored: Option<&str>) {
    let _ = ACCENT.set(color(stored));
    let _ = CHROME.set(chrome(stored));
    let _ = INK.set(ink(stored));
}

fn current_ink() -> Ink {
    *INK.get().unwrap_or(&NATIVE_INK)
}

pub(crate) fn text_primary() -> u32 {
    current_ink().primary
}

pub(crate) fn text_secondary() -> u32 {
    current_ink().secondary
}

pub(crate) fn text_muted() -> u32 {
    current_ink().muted
}

pub(crate) fn text_muted_rgba(alpha: u32) -> u32 {
    (text_muted() << 8) | (alpha & 0xff)
}

fn current_chrome() -> Chrome {
    *CHROME.get().unwrap_or(&NATIVE_CHROME)
}

pub(crate) fn canvas() -> u32 {
    current_chrome().canvas
}

pub(crate) fn panel() -> u32 {
    current_chrome().panel
}

pub(crate) fn elevated() -> u32 {
    current_chrome().elevated
}

pub(crate) fn border() -> u32 {
    current_chrome().border
}

pub(crate) fn border_default() -> u32 {
    current_chrome().border_default
}

pub(crate) fn border_strong() -> u32 {
    current_chrome().border_strong
}

pub(crate) fn secondary() -> u32 {
    current_chrome().secondary
}

pub(crate) fn row_hover() -> u32 {
    if is_tide() {
        TIDE_SECONDARY
    } else {
        NATIVE_ROW_HOVER
    }
}

pub(crate) fn selection_color(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_SELECTION,
        _ => NATIVE_SELECTION,
    }
}

pub(crate) fn history_selection_color(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_SELECTION,
        _ => NATIVE_HISTORY_SELECTION,
    }
}

pub(crate) fn selection() -> u32 {
    selection_color(if is_tide() { Some("tide") } else { None })
}

pub(crate) fn history_selection() -> u32 {
    history_selection_color(if is_tide() { Some("tide") } else { None })
}

/// Accent at 10% over a surface, in sRGB. This is the mix that already
/// matches the sidebar wash. History rows keep their measured color because
/// that sample is one channel off this mix.
fn mix10(color: u32, surface: u32) -> u32 {
    fn channel(color: u32, surface: u32) -> u32 {
        (color * 10 + surface * 90 + 50) / 100
    }
    let red = channel((color >> 16) & 0xff, (surface >> 16) & 0xff);
    let green = channel((color >> 8) & 0xff, (surface >> 8) & 0xff);
    let blue = channel(color & 0xff, surface & 0xff);
    (red << 16) | (green << 8) | blue
}

pub(crate) fn elevated_selection_color(stored: Option<&str>) -> u32 {
    mix10(color(stored), chrome(stored).elevated)
}

pub(crate) fn elevated_selection() -> u32 {
    elevated_selection_color(if is_tide() { Some("tide") } else { None })
}

pub(crate) fn selection_hover_color(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_SELECTION_HOVER,
        _ => NATIVE_SELECTION_HOVER,
    }
}

pub(crate) fn selection_hover() -> u32 {
    selection_hover_color(if is_tide() { Some("tide") } else { None })
}

pub(crate) fn scrollbar_thumb_color(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_SCROLLBAR,
        _ => NATIVE_SCROLLBAR,
    }
}

pub(crate) fn scrollbar_thumb() -> u32 {
    scrollbar_thumb_color(if is_tide() { Some("tide") } else { None })
}

pub(crate) fn canvas_rgba(alpha: u32) -> u32 {
    (canvas() << 8) | (alpha & 0xff)
}

pub(crate) fn accent() -> u32 {
    *ACCENT.get().unwrap_or(&NATIVE)
}

pub(crate) fn is_tide() -> bool {
    accent() == TIDE
}

pub(crate) fn accent_hover() -> u32 {
    hover(if accent() == TIDE { Some("tide") } else { None })
}

pub(crate) fn accent_rgba(alpha: u32) -> u32 {
    (accent() << 8) | (alpha & 0xff)
}

pub(crate) fn disabled(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_DISABLED,
        _ => NATIVE_DISABLED,
    }
}

pub(crate) fn accent_disabled() -> u32 {
    disabled(if accent() == TIDE { Some("tide") } else { None })
}

fn solid(color: u32) -> gpui_kit::Hsla {
    gpui_kit::rgb(color).into()
}

/// Project the workbench palette onto the GPUI Kit theme.
///
/// Kit inputs, dialogs, menus, and buttons read [`gpui_kit::component::Theme`].
/// Call this after `gpui_kit::init` and after [`use_stored`]. Surfaces that
/// this module already names stay the same colors; the kit theme is the copy
/// those components paint from.
pub(crate) fn install(cx: &mut gpui_kit::App) {
    use gpui_kit::component::{Theme, ThemeColor};

    let mut colors = *ThemeColor::light();
    let accent = solid(accent());
    let accent_hover = solid(accent_hover());
    let canvas = solid(canvas());
    let panel = solid(panel());
    let elevated = solid(elevated());
    let border = solid(border());
    let border_default = solid(border_default());
    let border_strong = solid(border_strong());
    let secondary = solid(secondary());
    let row_hover = solid(row_hover());
    let selection = solid(selection());
    let text = solid(text_primary());
    let text_secondary = solid(text_secondary());
    let muted = solid(text_muted());
    let thumb = solid(scrollbar_thumb());
    let white = solid(0xffffff);
    // Light success, danger, and warning. Tide does not override these.
    let success = solid(0x17c964);
    let danger = solid(0xff383c);
    let danger_hover = solid(0xff5651);
    let warning = solid(0xf5a524);

    colors.background = canvas;
    colors.foreground = text;
    colors.caret = text;
    colors.popover = elevated;
    colors.popover_foreground = text;
    colors.border = border;
    colors.input = border_default;
    colors.window_border = border;
    colors.drag_border = border_strong;
    colors.ring = accent;
    colors.link = accent;
    colors.link_hover = accent_hover;
    colors.link_active = accent_hover;
    colors.primary = accent;
    colors.primary_hover = accent_hover;
    colors.primary_active = accent_hover;
    colors.primary_foreground = white;
    colors.button_primary = accent;
    colors.button_primary_hover = accent_hover;
    colors.button_primary_active = accent_hover;
    colors.button_primary_foreground = white;
    colors.danger = danger;
    colors.danger_hover = danger_hover;
    colors.danger_active = danger_hover;
    colors.danger_foreground = white;
    colors.button_danger = danger;
    colors.button_danger_hover = danger_hover;
    colors.button_danger_active = danger_hover;
    colors.button_danger_foreground = white;
    colors.success = success;
    colors.success_hover = success;
    colors.success_active = success;
    colors.success_foreground = white;
    colors.warning = warning;
    colors.warning_hover = warning;
    colors.warning_active = warning;
    colors.secondary = secondary;
    colors.secondary_hover = row_hover;
    colors.secondary_active = row_hover;
    colors.secondary_foreground = text_secondary;
    colors.muted = secondary;
    colors.muted_foreground = muted;
    // Kit uses `accent` for a row hover, not for the brand color.
    colors.accent = row_hover;
    colors.accent_foreground = text;
    colors.list = panel;
    colors.list_hover = row_hover;
    colors.list_active = selection;
    colors.list_active_border = border;
    colors.selection = selection;
    colors.sidebar = canvas;
    colors.sidebar_foreground = text;
    colors.sidebar_border = border;
    colors.sidebar_accent = selection;
    colors.sidebar_accent_foreground = text;
    colors.sidebar_primary = accent;
    colors.sidebar_primary_foreground = white;
    colors.title_bar = canvas;
    colors.title_bar_border = border;
    colors.status_bar = panel;
    colors.status_bar_border = border;
    colors.scrollbar = canvas;
    colors.scrollbar_thumb = thumb;
    colors.scrollbar_thumb_hover = border_strong;
    colors.group_box = elevated;
    colors.group_box_foreground = text;
    colors.overlay = gpui_kit::hsla(0., 0., 0., 0.38);

    Theme::update(cx, |theme| theme.colors = colors);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tide_uses_the_light_accent() {
        assert_eq!(color(Some("tide")), 0x1a8f8a);
        assert_eq!(hover(Some("tide")), 0x157873);
    }

    #[test]
    fn native_and_unknown_keep_the_current_blue() {
        assert_eq!(color(None), 0x0485f7);
        assert_eq!(color(Some("native-blue")), 0x0485f7);
        assert_eq!(color(Some("dark")), 0x0485f7);
        assert_eq!(hover(None), 0x1477cb);
    }

    #[test]
    fn disabled_fill_follows_the_palette() {
        assert_eq!(disabled(None), 0x78b9ee);
        assert_eq!(disabled(Some("native-blue")), 0x78b9ee);
        assert_eq!(disabled(Some("tide")), 0x83c0be);
    }

    #[test]
    fn light_tide_chrome_uses_the_token_surfaces() {
        assert_eq!(
            chrome(Some("tide")),
            Chrome {
                canvas: 0xf4f6f8,
                panel: 0xf4f6f8,
                elevated: 0xeef1f4,
                border: 0xd5dce2,
                border_default: 0xc5cdd4,
                border_strong: 0x9aa4ae,
                secondary: 0xe6ebef,
            }
        );
    }

    #[test]
    fn native_chrome_keeps_the_current_surfaces() {
        let native = Chrome {
            canvas: 0xececee,
            panel: 0xf8f8f8,
            elevated: 0xf4f4f5,
            border: 0xdbdbdd,
            border_default: 0xcbcbcf,
            border_strong: 0xa9a9ae,
            secondary: 0xdfdfdf,
        };
        assert_eq!(row_hover(), 0xdfdfe1);
        assert_eq!(selection(), 0xd5e2ef);
        assert_eq!(history_selection(), 0xdfedf8);
        assert_eq!(selection_color(Some("tide")), 0xdeeced);
        assert_eq!(history_selection_color(Some("tide")), 0xdeeced);
        assert_eq!(selection_color(None), 0xd5e2ef);
        assert_eq!(history_selection_color(Some("dark")), 0xdfedf8);
        assert_eq!(elevated_selection(), 0xdce9f5);
        assert_eq!(elevated_selection_color(None), 0xdce9f5);
        assert_eq!(elevated_selection_color(Some("tide")), 0xd9e7e9);
        assert_eq!(elevated_selection_color(Some("dark")), 0xdce9f5);
        assert_eq!(mix10(color(None), chrome(None).canvas), selection());
        assert_eq!(
            mix10(color(Some("tide")), chrome(Some("tide")).canvas),
            selection_color(Some("tide"))
        );
        assert_eq!(selection_hover(), 0xc9ddf0);
        assert_eq!(selection_hover_color(Some("tide")), 0xd3e7e7);
        assert_eq!(selection_hover_color(None), 0xc9ddf0);
        assert_eq!(border_strong(), 0xa9a9ae);
        assert_eq!(scrollbar_thumb(), 0xb9b9bd);
        assert_eq!(scrollbar_thumb_color(None), 0xb9b9bd);
        assert_eq!(scrollbar_thumb_color(Some("dark")), 0xb9b9bd);
        assert_eq!(scrollbar_thumb_color(Some("tide")), 0xb4bec6);
        assert_eq!(chrome(None), native);
        assert_eq!(chrome(Some("native-blue")), native);
        assert_eq!(chrome(Some("dark")), native);
    }

    #[test]
    fn tide_text_uses_the_light_tokens() {
        assert_eq!(
            ink(Some("tide")),
            Ink {
                primary: 0x1b2228,
                secondary: 0x4a5560,
                muted: 0x7a8692,
            }
        );
    }

    #[test]
    fn native_text_keeps_the_current_ink() {
        let native = Ink {
            primary: 0x1b1b1d,
            secondary: 0x55555b,
            muted: 0x85858b,
        };
        assert_eq!(ink(None), native);
        assert_eq!(ink(Some("native-blue")), native);
        assert_eq!(ink(Some("dark")), native);
    }
}
