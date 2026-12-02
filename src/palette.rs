//! Accent and surfaces from the stored WebView palette and theme.
//!
//! Native Blue keeps the preview's existing blue. Tide uses the accent from
//! the original tokens. `gitwave-theme=dark` uses the dark surface tokens.
//! `system` and a missing value follow the OS color scheme.
use std::path::PathBuf;
use std::process::Command;
use std::sync::RwLock;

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
const DARK_NATIVE_CANVAS: u32 = 0x262628;
const DARK_NATIVE_PANEL: u32 = 0x2a2a2d;
const DARK_NATIVE_ELEVATED: u32 = 0x313134;
const DARK_NATIVE_BORDER: u32 = 0x333336;
const DARK_NATIVE_BORDER_DEFAULT: u32 = 0x444448;
const DARK_NATIVE_BORDER_STRONG: u32 = 0x5c5c61;
const DARK_NATIVE_SECONDARY: u32 = 0x202022;
const DARK_NATIVE_SCROLLBAR: u32 = 0x57575c;
const DARK_TIDE: u32 = 0x3ebab3;
const DARK_TIDE_HOVER: u32 = 0x5ec9c2;
const DARK_TIDE_CANVAS: u32 = 0x161b20;
const DARK_TIDE_PANEL: u32 = 0x191f25;
const DARK_TIDE_ELEVATED: u32 = 0x1c2329;
const DARK_TIDE_BORDER: u32 = 0x2a323a;
const DARK_TIDE_BORDER_DEFAULT: u32 = 0x3a444e;
const DARK_TIDE_BORDER_STRONG: u32 = 0x5a6570;
const DARK_TIDE_SECONDARY: u32 = 0x12161a;
const DARK_TIDE_SCROLLBAR: u32 = 0x5a6570;
const DARK_NATIVE_TEXT: u32 = 0xefeff1;
const DARK_NATIVE_TEXT_SECONDARY: u32 = 0xa8a8ad;
const DARK_NATIVE_TEXT_MUTED: u32 = 0x78787e;
const DARK_TIDE_TEXT: u32 = 0xe8ecf0;
const DARK_TIDE_TEXT_SECONDARY: u32 = 0xb4bec8;
const DARK_TIDE_TEXT_MUTED: u32 = 0x8b97a3;
const DARK_SUCCESS: u32 = 0x3ecf8e;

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
const DARK_NATIVE_CHROME: Chrome = Chrome {
    canvas: DARK_NATIVE_CANVAS,
    panel: DARK_NATIVE_PANEL,
    elevated: DARK_NATIVE_ELEVATED,
    border: DARK_NATIVE_BORDER,
    border_default: DARK_NATIVE_BORDER_DEFAULT,
    border_strong: DARK_NATIVE_BORDER_STRONG,
    secondary: DARK_NATIVE_SECONDARY,
};
const DARK_TIDE_CHROME: Chrome = Chrome {
    canvas: DARK_TIDE_CANVAS,
    panel: DARK_TIDE_PANEL,
    elevated: DARK_TIDE_ELEVATED,
    border: DARK_TIDE_BORDER,
    border_default: DARK_TIDE_BORDER_DEFAULT,
    border_strong: DARK_TIDE_BORDER_STRONG,
    secondary: DARK_TIDE_SECONDARY,
};

static CHROME: RwLock<Chrome> = RwLock::new(NATIVE_CHROME);
static PALETTE_TIDE: RwLock<bool> = RwLock::new(false);
static THEME: RwLock<Appearance> = RwLock::new(Appearance::Light);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Appearance {
    Light,
    Dark,
    SystemDark,
}

impl Appearance {
    fn from_preference(stored: Option<&str>, system_dark: bool) -> Self {
        match stored {
            Some("dark" | "system") | None if system_dark => Self::SystemDark,
            Some("dark") => Self::Dark,
            _ => Self::Light,
        }
    }

    fn danger(self) -> u32 {
        match self {
            Self::Light => 0xff383c,
            Self::Dark => 0xdb3b3e,
            Self::SystemDark => 0xe05a5a,
        }
    }
}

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
const DARK_NATIVE_INK: Ink = Ink {
    primary: DARK_NATIVE_TEXT,
    secondary: DARK_NATIVE_TEXT_SECONDARY,
    muted: DARK_NATIVE_TEXT_MUTED,
};
const DARK_TIDE_INK: Ink = Ink {
    primary: DARK_TIDE_TEXT,
    secondary: DARK_TIDE_TEXT_SECONDARY,
    muted: DARK_TIDE_TEXT_MUTED,
};

static INK: RwLock<Ink> = RwLock::new(NATIVE_INK);

static ACCENT: RwLock<u32> = RwLock::new(NATIVE);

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
    *write(&PALETTE_TIDE) = stored == Some("tide");
    *write(&ACCENT) = color(stored);
    *write(&CHROME) = chrome(stored);
    *write(&INK) = ink(stored);
}

/// `dark` uses the dark tokens. `light` stays light. `system` and a missing
/// value follow the OS color scheme.
pub(crate) fn use_theme(stored: Option<&str>, cx: &gpui_kit::App) -> bool {
    let system_dark = match stored {
        Some("dark" | "system") | None => system_prefers_dark(cx),
        _ => false,
    };
    let mut theme = write(&THEME);
    let next = Appearance::from_preference(stored, system_dark);
    let changed = *theme != next;
    *theme = next;
    changed
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn system_prefers_dark(cx: &gpui_kit::App) -> bool {
    use gpui_kit::WindowAppearance;
    let native_dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    if cfg!(target_os = "linux") {
        resolve_system(
            gsettings_color_scheme().as_deref(),
            gtk_prefer_dark().or(Some(native_dark)),
        )
    } else {
        native_dark
    }
}

/// `prefer-dark` and `prefer-light` decide. `default` and a missing value
/// fall through to the GTK dark flag, which is off when that flag is absent.
fn resolve_system(color_scheme: Option<&str>, gtk_prefer_dark: Option<bool>) -> bool {
    let scheme = color_scheme.map(|value| value.trim().trim_matches('\''));
    match scheme {
        Some("prefer-dark") => true,
        Some("prefer-light") => false,
        _ => gtk_prefer_dark.unwrap_or(false),
    }
}

fn gsettings_color_scheme() -> Option<String> {
    let output = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim().trim_matches('\'').trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}

fn gtk_prefer_dark() -> Option<bool> {
    let mut paths = Vec::new();
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        let config = PathBuf::from(config);
        paths.push(config.join("gtk-4.0/settings.ini"));
        paths.push(config.join("gtk-3.0/settings.ini"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let config = PathBuf::from(home).join(".config");
        paths.push(config.join("gtk-4.0/settings.ini"));
        paths.push(config.join("gtk-3.0/settings.ini"));
    }
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(value) = prefers_dark_from_gtk_ini(&text) {
            return Some(value);
        }
    }
    None
}

fn prefers_dark_from_gtk_ini(text: &str) -> Option<bool> {
    for line in text.lines() {
        let line = line.trim();
        let Some(value) = line.strip_prefix("gtk-application-prefer-dark-theme") else {
            continue;
        };
        let value = value.trim().trim_start_matches('=').trim();
        return Some(value == "1" || value.eq_ignore_ascii_case("true"));
    }
    None
}

fn tide_now() -> bool {
    *read(&PALETTE_TIDE)
}

fn dark_now() -> bool {
    !matches!(*read(&THEME), Appearance::Light)
}

fn themed_chrome(tide: bool, dark: bool) -> Chrome {
    match (tide, dark) {
        (true, true) => DARK_TIDE_CHROME,
        (false, true) => DARK_NATIVE_CHROME,
        (true, false) => TIDE_CHROME,
        (false, false) => NATIVE_CHROME,
    }
}

fn themed_ink(tide: bool, dark: bool) -> Ink {
    match (tide, dark) {
        (true, true) => DARK_TIDE_INK,
        (false, true) => DARK_NATIVE_INK,
        (true, false) => TIDE_INK,
        (false, false) => NATIVE_INK,
    }
}

fn themed_accent(tide: bool, dark: bool) -> u32 {
    match (tide, dark) {
        (true, true) => DARK_TIDE,
        (true, false) => TIDE,
        (false, _) => NATIVE,
    }
}

fn current_ink() -> Ink {
    if dark_now() {
        themed_ink(tide_now(), true)
    } else {
        *read(&INK)
    }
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

/// Web `--color-success`. Dark is the explicit token; light stays the
/// existing HeroUI green.
pub(crate) fn status_success() -> u32 {
    if dark_now() { DARK_SUCCESS } else { 0x17c964 }
}

/// Web `--color-warning`. Dark is the explicit token; light stays the
/// existing HeroUI amber.
pub(crate) fn status_warning() -> u32 {
    if dark_now() { 0xe0a04a } else { 0xf5a524 }
}

/// The WebView media query overrides the dark class token on a dark desktop.
pub(crate) fn status_danger() -> u32 {
    read(&THEME).danger()
}

fn current_chrome() -> Chrome {
    if dark_now() {
        themed_chrome(tide_now(), true)
    } else {
        *read(&CHROME)
    }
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
    if dark_now() {
        secondary()
    } else if is_tide() {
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
    if dark_now() {
        mix10(accent(), canvas())
    } else {
        selection_color(if is_tide() { Some("tide") } else { None })
    }
}

pub(crate) fn history_selection() -> u32 {
    if dark_now() {
        mix10(accent(), panel())
    } else {
        history_selection_color(if is_tide() { Some("tide") } else { None })
    }
}

/// Accent at 10% over a surface, in sRGB. This is the mix that already
/// matches the sidebar wash. History rows keep their measured color because
/// that sample is one channel off this mix.
fn mix_at(color: u32, surface: u32, percent: u32) -> u32 {
    fn channel(color: u32, surface: u32, percent: u32) -> u32 {
        (color * percent + surface * (100 - percent) + 50) / 100
    }
    let red = channel((color >> 16) & 0xff, (surface >> 16) & 0xff, percent);
    let green = channel((color >> 8) & 0xff, (surface >> 8) & 0xff, percent);
    let blue = channel(color & 0xff, surface & 0xff, percent);
    (red << 16) | (green << 8) | blue
}

fn mix10(color: u32, surface: u32) -> u32 {
    mix_at(color, surface, 10)
}

pub(crate) struct DiffColors {
    pub(crate) panel: u32,
    pub(crate) hunk_background: u32,
    pub(crate) hunk_foreground: u32,
    pub(crate) added: (u32, u32),
    pub(crate) removed: (u32, u32),
}

pub(crate) fn diff_colors() -> DiffColors {
    themed_diff(tide_now(), *read(&THEME))
}

fn themed_diff(tide: bool, appearance: Appearance) -> DiffColors {
    let dark = appearance != Appearance::Light;
    let panel = themed_chrome(tide, dark).panel;
    let ink = themed_ink(tide, dark);
    if dark {
        // The dark tokens tint the panel, then tint the changed span over its row.
        let line = |color| {
            let background = mix_at(color, panel, 14);
            (background, mix_at(color, background, 30))
        };
        DiffColors {
            panel,
            hunk_background: mix_at(0xffffff, panel, 5),
            hunk_foreground: ink.secondary,
            added: line(DARK_SUCCESS),
            removed: line(appearance.danger()),
        }
    } else {
        DiffColors {
            panel,
            hunk_background: 0xf0f0f3,
            hunk_foreground: ink.muted,
            added: (0xe3f9ec, 0xc0edce),
            removed: (0xfde7e9, 0xf9bfc5),
        }
    }
}

pub(crate) fn elevated_selection_color(stored: Option<&str>) -> u32 {
    mix10(color(stored), chrome(stored).elevated)
}

pub(crate) fn elevated_selection() -> u32 {
    if dark_now() {
        mix10(accent(), elevated())
    } else {
        elevated_selection_color(if is_tide() { Some("tide") } else { None })
    }
}

pub(crate) fn selection_hover_color(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_SELECTION_HOVER,
        _ => NATIVE_SELECTION_HOVER,
    }
}

pub(crate) fn selection_hover() -> u32 {
    if dark_now() {
        mix_at(accent(), canvas(), 15)
    } else {
        selection_hover_color(if is_tide() { Some("tide") } else { None })
    }
}

pub(crate) fn scrollbar_thumb_color(stored: Option<&str>) -> u32 {
    match stored {
        Some("tide") => TIDE_SCROLLBAR,
        _ => NATIVE_SCROLLBAR,
    }
}

pub(crate) fn scrollbar_thumb() -> u32 {
    if dark_now() {
        if is_tide() {
            DARK_TIDE_SCROLLBAR
        } else {
            DARK_NATIVE_SCROLLBAR
        }
    } else {
        scrollbar_thumb_color(if is_tide() { Some("tide") } else { None })
    }
}

pub(crate) fn canvas_rgba(alpha: u32) -> u32 {
    (canvas() << 8) | (alpha & 0xff)
}

pub(crate) fn accent() -> u32 {
    if dark_now() {
        themed_accent(tide_now(), true)
    } else {
        *read(&ACCENT)
    }
}

pub(crate) fn is_tide() -> bool {
    tide_now() || accent() == TIDE
}

pub(crate) fn accent_hover() -> u32 {
    if dark_now() && is_tide() {
        DARK_TIDE_HOVER
    } else {
        hover(if is_tide() { Some("tide") } else { None })
    }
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

/// Accent mixed over the dialog surface. Settings rows use 5%, matching the
/// web `hover:bg-accent/5`.
pub(crate) fn accent_wash(percent: u32) -> u32 {
    mix_at(accent(), elevated(), percent)
}

pub(crate) fn accent_disabled() -> u32 {
    if dark_now() {
        // The light disabled fill is the accent halfway toward the dialog.
        mix_at(accent(), elevated(), 50)
    } else {
        disabled(if is_tide() { Some("tide") } else { None })
    }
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
    colors.button = elevated;
    colors.button_foreground = text;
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
    // Kit popup menus and list box controls use `accent` for their hover
    // surface. The WebView paints those rows with the secondary surface.
    colors.accent = secondary;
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

    // Switching mode reloads the registered theme, so the workbench colors
    // are written in a second update and stay in place. Light is set
    // explicitly: leaving the previous Dark mode in place keeps Kit controls
    // and the window chrome on the dark appearance.
    let mode = kit_mode(dark_now());
    Theme::update(cx, |theme| {
        theme.mode = mode;
    });
    Theme::update(cx, |theme| theme.colors = colors);
}

fn kit_mode(dark: bool) -> gpui_kit::component::ThemeMode {
    if dark {
        gpui_kit::component::ThemeMode::Dark
    } else {
        gpui_kit::component::ThemeMode::Light
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn danger_matches_the_webview_theme_and_desktop_combination() {
        let danger =
            |preference, system_dark| Appearance::from_preference(preference, system_dark).danger();
        assert_eq!(danger(Some("light"), true), 0xff383c);
        assert_eq!(danger(Some("dark"), false), 0xdb3b3e);
        assert_eq!(danger(Some("dark"), true), 0xe05a5a);
        assert_eq!(danger(Some("system"), true), 0xe05a5a);
        assert_eq!(danger(Some("system"), false), 0xff383c);
        assert_eq!(danger(None, true), 0xe05a5a);
    }

    #[test]
    fn a_light_choice_selects_the_light_kit_mode() {
        assert_eq!(kit_mode(false), gpui_kit::component::ThemeMode::Light);
        assert_eq!(kit_mode(true), gpui_kit::component::ThemeMode::Dark);
    }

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

    #[test]
    fn dark_native_uses_the_dark_surface_tokens() {
        assert_eq!(themed_chrome(false, true), DARK_NATIVE_CHROME);
        assert_eq!(themed_chrome(false, true).canvas, 0x262628);
        assert_eq!(themed_chrome(false, true).panel, 0x2a2a2d);
        assert_eq!(themed_chrome(false, true).elevated, 0x313134);
        assert_eq!(themed_ink(false, true).primary, 0xefeff1);
        assert_eq!(themed_accent(false, true), 0x0485f7);
        assert_eq!(
            mix10(
                themed_accent(false, true),
                themed_chrome(false, true).canvas
            ),
            0x23303d
        );
    }

    #[test]
    fn diff_colors_follow_the_active_appearance_and_palette() {
        let light = themed_diff(false, Appearance::Light);
        assert_eq!(light.hunk_background, 0xf0f0f3);
        assert_eq!(light.added, (0xe3f9ec, 0xc0edce));
        assert_eq!(light.removed, (0xfde7e9, 0xf9bfc5));

        let dark = themed_diff(false, Appearance::Dark);
        assert_eq!(dark.hunk_background, 0x353538);
        assert_eq!(dark.hunk_foreground, DARK_NATIVE_TEXT_SECONDARY);
        assert_eq!(dark.added, (0x2d413b, 0x326c54));
        assert_eq!(dark.removed, (0x432c2f, 0x713134));

        let system = themed_diff(true, Appearance::SystemDark);
        assert_eq!(system.panel, DARK_TIDE_PANEL);
        assert_eq!(system.hunk_background, 0x252a30);
        assert_eq!(system.hunk_foreground, DARK_TIDE_TEXT_SECONDARY);
        assert_eq!(system.added, (0x1e3834, 0x28654f));
        assert_eq!(system.removed, (0x35272c, 0x68363a));
    }

    #[test]
    fn settings_row_hover_is_accent_at_five_percent() {
        assert_eq!(mix_at(0x0485f7, 0xf4f4f5, 5), 0xe8eef5);
        assert_eq!(mix_at(0x0485f7, 0x313134, 5), 0x2f353e);
    }

    #[test]
    fn system_theme_follows_the_os_signal() {
        assert!(resolve_system(Some("prefer-dark"), Some(false)));
        assert!(!resolve_system(Some("prefer-light"), Some(true)));
        assert!(resolve_system(Some("'default'"), Some(true)));
        assert!(!resolve_system(Some("default"), Some(false)));
        assert!(!resolve_system(None, None));
        assert_eq!(
            prefers_dark_from_gtk_ini(
                "gtk-theme-name=WhiteSur-Light\ngtk-application-prefer-dark-theme=1\n"
            ),
            Some(true)
        );
        assert_eq!(
            prefers_dark_from_gtk_ini("gtk-application-prefer-dark-theme=0"),
            Some(false)
        );
        assert_eq!(
            prefers_dark_from_gtk_ini("gtk-theme-name=WhiteSur-Light"),
            None
        );
    }

    #[test]
    fn dark_tide_uses_the_dark_tide_tokens() {
        assert_eq!(themed_chrome(true, true).canvas, 0x161b20);
        assert_eq!(themed_chrome(true, true).panel, 0x191f25);
        assert_eq!(themed_accent(true, true), 0x3ebab3);
        assert_eq!(themed_ink(true, true).primary, 0xe8ecf0);
        assert_eq!(themed_chrome(true, false), TIDE_CHROME);
    }
}
