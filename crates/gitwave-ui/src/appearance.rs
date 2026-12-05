use std::sync::LazyLock;

pub(crate) use gitwave_core::application::desktop_preferences::FontPreference as Preference;
use nsh_base::Theme;
use nsh_core::{color::rgba, element::set_tokens, prelude::*};

const RADIX_THEME_JSON: &str = include_str!("radix-theme.json");
static RADIX_THEME: LazyLock<Theme> = LazyLock::new(|| {
    let mut theme = Theme::from_json(RADIX_THEME_JSON).expect("bundled Radix theme is valid JSON");
    apply_workbench_colors(&mut theme, true);
    theme
});
static NEUTRAL_THEME: LazyLock<Theme> = LazyLock::new(|| {
    let mut theme = Theme::default();
    theme.set_color("row-selection", theme.selection());
    theme.set_color("accent-text", theme.primary);
    apply_workbench_colors(&mut theme, false);
    theme
});

pub(crate) const STYLE_KEY: &str = "gitwave-style";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Style {
    #[default]
    Neutral,
    Radix,
    NeutralGlass,
    RadixGlass,
}

impl Style {
    const fn is_radix(self) -> bool {
        matches!(self, Self::Radix | Self::RadixGlass)
    }

    const fn has_glass(self) -> bool {
        matches!(self, Self::NeutralGlass | Self::RadixGlass)
    }

    pub(crate) fn from_saved(value: Option<&str>) -> Self {
        value
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default()
    }
}

// The workbench uses its own chrome colors so the two themes keep their
// form, dialog and editor palettes when they are applied at runtime.
fn apply_workbench_colors(theme: &mut Theme, radix: bool) {
    use AdaptiveColor as Color;

    let colors = if radix {
        [
            ("workbench-title", Color::rgb(0xebeff7, 0x252c3a)),
            ("workbench-title-edge", Color::rgb(0xe0e7f3, 0x1d2432)),
            ("workbench-sidebar", Color::rgb(0xe9eef7, 0x1e2634)),
            ("workbench-sidebar-edge", Color::rgb(0xf0f3fa, 0x19202b)),
            ("workbench-panel", Color::rgb(0xf7f8fd, 0x212939)),
            ("workbench-divider", Color::rgb(0xccd5e8, 0x3e4960)),
            ("workbench-muted", Color::rgb(0x555d6b, 0xb2bdcf)),
            ("workbench-selection", Color::rgb(0xeaf2ff, 0x263a57)),
            ("workbench-outline", Color::rgb(0x2165d7, 0x7eaff6)),
            ("workbench-ink", Color::rgb(0x2051a7, 0xb1d1ff)),
            ("workbench-badge", Color::rgb(0xd8e7ff, 0x354e75)),
            ("workbench-primary", Color::rgb(0x295dc8, 0x315fba)),
            ("workbench-primary-hover", Color::rgb(0x1d52b6, 0x3867c4)),
        ]
    } else {
        [
            ("workbench-title", Color::rgb(0xe9eef4, 0x232932)),
            ("workbench-title-edge", Color::rgb(0xdbe4ed, 0x1d232c)),
            ("workbench-sidebar", Color::rgb(0xe4ebf2, 0x1d242d)),
            ("workbench-sidebar-edge", Color::rgb(0xebf1f6, 0x181e25)),
            ("workbench-panel", Color::rgb(0xf6f8fb, 0x1f262e)),
            ("workbench-divider", Color::rgb(0xcbd6e1, 0x3a4553)),
            ("workbench-muted", Color::rgb(0x565f6c, 0xb5becb)),
            ("workbench-selection", Color::rgb(0xeaf3ff, 0x263a53)),
            ("workbench-outline", Color::rgb(0x0568ed, 0x83b6ff)),
            ("workbench-ink", Color::rgb(0x1557ac, 0xb3d3ff)),
            ("workbench-badge", Color::rgb(0xd9eaff, 0x344d6f)),
            ("workbench-primary", Color::rgb(0x145fc9, 0x2d65ba)),
            ("workbench-primary-hover", Color::rgb(0x0e51b1, 0x316ac3)),
        ]
    };
    for (name, color) in colors {
        theme.set_color(name, color);
    }
}

fn apply_glass_colors(theme: &mut Theme, radix: bool) {
    use AdaptiveColor as Color;

    let colors = if radix {
        [
            ("workbench-title", Color::rgb(0xe1ecf9, 0x2e445d)),
            ("workbench-title-edge", Color::rgb(0xd7e6f5, 0x192941)),
            ("workbench-sidebar", Color::rgb(0xc6d9eb, 0x1b2b43)),
            ("workbench-sidebar-edge", Color::rgb(0xe1ecf9, 0x2a425b)),
            ("workbench-frost-mid", Color::rgb(0xc4d9ed, 0x223750)),
            (
                "workbench-frost-light",
                Color::new(rgba(0xf7fcffb8), rgba(0x8cbee723)),
            ),
            (
                "workbench-frost-blue",
                Color::new(rgba(0x9cc7ee83), rgba(0x4575a43d)),
            ),
            (
                "workbench-frost-rim",
                Color::new(rgba(0xf8fcffcb), rgba(0xb0d8ff49)),
            ),
            ("workbench-muted", Color::rgb(0x424f67, 0xc8d7eb)),
        ]
    } else {
        [
            ("workbench-title", Color::rgb(0xe0edf9, 0x2b4258)),
            ("workbench-title-edge", Color::rgb(0xd3e6f2, 0x182738)),
            ("workbench-sidebar", Color::rgb(0xc8dded, 0x1b2b3d)),
            ("workbench-sidebar-edge", Color::rgb(0xe0eff9, 0x283f52)),
            ("workbench-frost-mid", Color::rgb(0xc6dcef, 0x20354c)),
            (
                "workbench-frost-light",
                Color::new(rgba(0xf9fdffc0), rgba(0x8fc2e924)),
            ),
            (
                "workbench-frost-blue",
                Color::new(rgba(0x93c9ed88), rgba(0x427fae3d)),
            ),
            (
                "workbench-frost-rim",
                Color::new(rgba(0xffffffcf), rgba(0xb4dcff52)),
            ),
            ("workbench-muted", Color::rgb(0x43536a, 0xc9d9e8)),
        ]
    };
    for (name, color) in colors {
        theme.set_color(name, color);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    fonts: Signal<[String; Preference::ALL.len()]>,
    style: Signal<Style>,
}

impl Preferences {
    pub(crate) fn new() -> Self {
        let prefs = Self {
            fonts: signal(Default::default()),
            style: signal(Style::default()),
        };
        provide_context(prefs);
        effect(move || {
            let theme = theme_with_fonts(
                prefs.style(),
                &prefs.value(Preference::Sans),
                &prefs.value(Preference::Mono),
            );
            set_tokens(theme.into_tokens());
        });
        prefs
    }

    pub(crate) fn install(self, values: [String; Preference::ALL.len()]) {
        self.fonts.set(values);
    }

    pub(crate) fn value(self, preference: Preference) -> String {
        self.fonts
            .with(|values| values[preference as usize].clone())
    }

    pub(crate) fn set(self, preference: Preference, value: String) {
        self.fonts
            .update(|values| values[preference as usize] = value);
    }

    pub(crate) fn style(self) -> Style {
        self.style.get()
    }

    pub(crate) fn set_style(self, style: Style) {
        self.style.set(style);
    }

    pub(crate) fn ui_size(self) -> Points {
        let scale = self
            .value(Preference::SansSize)
            .parse::<f32>()
            .unwrap_or(16.0);
        px(scale * 0.75)
    }

    pub(crate) fn mono_size(self) -> Points {
        px(self.value(Preference::MonoSize).parse().unwrap_or(12.0))
    }
}

pub(crate) fn uses_radix() -> impl Fn() -> bool + Copy + 'static {
    let prefs = use_context::<Preferences>();
    move || prefs.is_some_and(|prefs| prefs.style().is_radix())
}

pub(crate) fn uses_glass() -> impl Fn() -> bool + Copy + 'static {
    let prefs = use_context::<Preferences>();
    move || prefs.is_some_and(|prefs| prefs.style().has_glass())
}

fn theme_with_fonts(style: Style, sans: &str, mono: &str) -> Theme {
    let radix = style.is_radix();
    let mut theme = if radix {
        RADIX_THEME.clone()
    } else {
        NEUTRAL_THEME.clone()
    };
    if style.has_glass() {
        apply_glass_colors(&mut theme, radix);
    }
    if sans.is_empty() && mono.is_empty() {
        return theme;
    }
    // Use NSH's CSS family parsing for quotes, fallback lists, and system fonts.
    let overrides = serde_json::json!({
        "cssVars": { "theme": { "font-sans": sans, "font-mono": mono } }
    });
    let fonts = Theme::from_json(&overrides.to_string())
        .expect("font overrides serialize to a valid theme");
    if let Some(sans) = fonts.font_sans {
        theme.set_font("font-sans", sans.as_ref());
    }
    if let Some(mono) = fonts.font_mono {
        theme.set_font("font-mono", mono.as_ref());
    }
    theme
}

pub(crate) fn code_size() -> impl Fn() -> Points + Copy + 'static {
    let fonts = use_context::<Preferences>();
    move || fonts.map_or(px(12.0), |fonts| fonts.mono_size())
}

#[cfg(test)]
mod tests {
    use super::{RADIX_THEME_JSON, Style, theme_with_fonts};
    use nsh_base::Theme;
    use nsh_core::element::AdaptiveColor;

    #[test]
    fn font_preferences_keep_all_palettes_and_css_family_parsing() {
        for style in [
            Style::Neutral,
            Style::Radix,
            Style::NeutralGlass,
            Style::RadixGlass,
        ] {
            let default = theme_with_fonts(style, "", "");
            let system = theme_with_fonts(style, "system-ui", "");
            assert_eq!(system.font_sans, default.font_sans);
            assert_eq!(system.font_mono, default.font_mono);

            let custom =
                theme_with_fonts(style, "Inter, sans-serif", "'JetBrains Mono', monospace");
            assert_eq!(custom.font_sans.as_deref(), Some("Inter"));
            assert_eq!(custom.font_mono.as_deref(), Some("JetBrains Mono"));
            assert_eq!(custom.primary, default.primary);
            assert_eq!(custom.background, default.background);
            assert_eq!(custom.ring, default.ring);
        }
    }

    #[test]
    fn saved_styles_round_trip_and_unknown_values_use_neutral() {
        for (style, value) in [
            (Style::Neutral, r#""neutral""#),
            (Style::Radix, r#""radix""#),
            (Style::NeutralGlass, r#""neutral_glass""#),
            (Style::RadixGlass, r#""radix_glass""#),
        ] {
            assert_eq!(serde_json::to_string(&style).unwrap(), value);
            assert_eq!(Style::from_saved(Some(value)), style);
        }
        for value in [None, Some(r#""tide""#), Some("null"), Some("broken")] {
            assert_eq!(Style::from_saved(value), Style::Neutral);
        }
    }

    #[test]
    fn glass_styles_keep_base_tokens_and_only_add_frosted_chrome() {
        for (plain, glass, title) in [
            (
                Style::Neutral,
                Style::NeutralGlass,
                AdaptiveColor::rgb(0xe9eef4, 0x232932),
            ),
            (
                Style::Radix,
                Style::RadixGlass,
                AdaptiveColor::rgb(0xebeff7, 0x252c3a),
            ),
        ] {
            assert_eq!(plain.is_radix(), glass.is_radix());
            assert!(!plain.has_glass());
            assert!(glass.has_glass());

            let plain = theme_with_fonts(plain, "", "");
            let glass = theme_with_fonts(glass, "", "");
            assert_eq!(plain.color("workbench-title"), Some(title));
            assert_ne!(
                plain.color("workbench-title"),
                glass.color("workbench-title")
            );
            assert_eq!(plain.color("workbench-frost-light"), None);
            assert!(glass.color("workbench-frost-light").is_some());
            assert_eq!(plain.radius, glass.radius);
            assert_eq!(plain.background, glass.background);
            assert_eq!(plain.primary, glass.primary);
            assert_eq!(
                plain.color("workbench-outline"),
                glass.color("workbench-outline")
            );
        }
    }

    #[test]
    fn bundled_radix_theme_imports_every_token() {
        let (theme, ignored) = Theme::from_json_lenient(RADIX_THEME_JSON).unwrap();
        assert!(ignored.is_empty(), "ignored Radix tokens: {ignored:?}");
        assert_ne!(theme.primary, Theme::default().primary);
        assert_ne!(theme.ring.light, theme.ring.dark);
    }
}
