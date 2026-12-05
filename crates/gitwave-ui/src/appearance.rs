use std::sync::LazyLock;

pub(crate) use gitwave_core::application::desktop_preferences::FontPreference as Preference;
use nsh_base::Theme;
use nsh_core::{element::set_tokens, prelude::*};

const RADIX_THEME_JSON: &str = include_str!("radix-theme.json");
pub(crate) const DEFAULT_MONO_FAMILY: &str =
    nsh_core::element::asset!("fonts/OpenMono-Regular.ttf").family;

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

// Workbench controls share the same palette as the rest of their theme.
fn apply_workbench_colors(theme: &mut Theme, radix: bool) {
    let colors = [
        ("workbench-title", theme.sidebar),
        ("workbench-sidebar", theme.sidebar),
        ("workbench-panel", theme.card),
        ("workbench-divider", theme.border),
        ("workbench-muted", theme.muted_foreground),
        (
            "workbench-selection",
            theme
                .color("row-selection")
                .unwrap_or_else(|| theme.selection()),
        ),
        // Neutral's ring is too faint against its selected surface.
        (
            "workbench-outline",
            if radix { theme.ring } else { theme.primary },
        ),
        (
            "workbench-ink",
            theme.color("accent-text").unwrap_or(theme.primary),
        ),
        ("workbench-badge", theme.secondary),
        ("workbench-primary", theme.primary),
        ("workbench-on-primary", theme.primary_foreground),
        (
            "workbench-primary-hover",
            theme
                .color("primary-hover")
                .unwrap_or_else(|| theme.primary.opacity(0.9)),
        ),
    ];
    for (name, color) in colors {
        theme.set_color(name, color);
    }
}

fn apply_glass_colors(theme: &mut Theme, radix: bool) {
    let shade = if radix {
        theme.primary.dark.opacity(0.24)
    } else {
        theme.primary.dark.opacity(0.015)
    };
    let tint = if radix {
        theme.primary.light.opacity(0.055)
    } else {
        theme.sidebar_accent.light.opacity(0.13)
    };
    let colors = [
        ("workbench-frost-edge", theme.background),
        (
            "workbench-frost-mid",
            AdaptiveColor::new(theme.sidebar.light, theme.accent.dark),
        ),
        (
            "workbench-frost-light",
            AdaptiveColor::new(
                theme.card.light.opacity(0.68),
                theme.foreground.dark.opacity(0.065),
            ),
        ),
        ("workbench-frost-shade", AdaptiveColor::new(tint, shade)),
        (
            "workbench-frost-rim",
            AdaptiveColor::new(
                theme.background.light.opacity(0.78),
                theme.foreground.dark.opacity(0.16),
            ),
        ),
    ];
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
    theme.set_font("font-mono", DEFAULT_MONO_FAMILY);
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
    if !mono.is_empty() {
        let family = match fonts.font_mono.as_deref() {
            Some(
                "GitWave Roboto Mono"
                | "GitWave Roboto Mono Regular"
                | "GitWave Roboto Mono Medium",
            ) => DEFAULT_MONO_FAMILY,
            Some(family) => family,
            // An explicit generic value previously used the system monospace family.
            None => "monospace",
        };
        theme.set_font("font-mono", family);
    }
    theme
}

pub(crate) fn code_size() -> impl Fn() -> Points + Copy + 'static {
    let fonts = use_context::<Preferences>();
    move || fonts.map_or(px(12.0), |fonts| fonts.mono_size())
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_MONO_FAMILY, RADIX_THEME_JSON, Style, theme_with_fonts};
    use nsh_base::Theme;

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
            assert_eq!(default.font_mono.as_deref(), Some(DEFAULT_MONO_FAMILY));
            assert_eq!(system.font_sans, default.font_sans);
            assert_eq!(system.font_mono, default.font_mono);

            for mono in ["monospace", "system-ui", "monospace, 'Other Mono'"] {
                let theme = theme_with_fonts(style, "", mono);
                assert_eq!(theme.font_mono.as_deref(), Some("monospace"));
            }
            for legacy in [
                "GitWave Roboto Mono",
                "GitWave Roboto Mono Regular",
                "'GitWave Roboto Mono Medium', monospace",
            ] {
                let theme = theme_with_fonts(style, "", legacy);
                assert_eq!(theme.font_mono, default.font_mono);
            }
            let system_roboto = theme_with_fonts(style, "", "Roboto Mono");
            assert_eq!(system_roboto.font_mono.as_deref(), Some("Roboto Mono"));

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
    fn glass_and_plain_styles_share_their_original_palette() {
        for (plain, glass, original) in [
            (Style::Neutral, Style::NeutralGlass, Theme::default()),
            (
                Style::Radix,
                Style::RadixGlass,
                Theme::from_json(RADIX_THEME_JSON).unwrap(),
            ),
        ] {
            assert_eq!(plain.is_radix(), glass.is_radix());
            assert!(!plain.has_glass());
            assert!(glass.has_glass());

            let outline = if plain.is_radix() {
                original.ring
            } else {
                original.primary
            };
            let plain = theme_with_fonts(plain, "", "");
            let glass = theme_with_fonts(glass, "", "");
            for theme in [&plain, &glass] {
                assert_eq!(theme.radius, original.radius);
                assert_eq!(theme.background, original.background);
                assert_eq!(theme.foreground, original.foreground);
                assert_eq!(theme.primary, original.primary);
                assert_eq!(theme.ring, original.ring);
                for (name, expected) in [
                    ("workbench-title", original.sidebar),
                    ("workbench-sidebar", original.sidebar),
                    ("workbench-panel", original.card),
                    ("workbench-divider", original.border),
                    ("workbench-muted", original.muted_foreground),
                    ("workbench-badge", original.secondary),
                    ("workbench-outline", outline),
                    ("workbench-primary", original.primary),
                    ("workbench-on-primary", original.primary_foreground),
                    (
                        "workbench-ink",
                        original.color("accent-text").unwrap_or(original.primary),
                    ),
                    (
                        "workbench-selection",
                        original
                            .color("row-selection")
                            .unwrap_or_else(|| original.selection()),
                    ),
                    (
                        "workbench-primary-hover",
                        original
                            .color("primary-hover")
                            .unwrap_or_else(|| original.primary.opacity(0.9)),
                    ),
                ] {
                    assert_eq!(theme.color(name), Some(expected), "{name}");
                }
            }
            assert_eq!(
                glass.color("workbench-frost-edge"),
                Some(original.background)
            );
            for name in [
                "workbench-frost-edge",
                "workbench-frost-mid",
                "workbench-frost-light",
                "workbench-frost-shade",
                "workbench-frost-rim",
            ] {
                assert_eq!(plain.color(name), None, "{name}");
                assert!(glass.color(name).is_some(), "{name}");
            }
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
