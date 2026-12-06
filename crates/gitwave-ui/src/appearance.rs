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
pub(crate) const NATIVE_GLASS: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Style {
    #[default]
    Neutral,
    Radix,
    NeutralGlass,
    RadixGlass,
    LiquidGlass,
}

impl Style {
    const fn is_radix(self) -> bool {
        matches!(self, Self::Radix | Self::RadixGlass)
    }

    const fn has_glass(self) -> bool {
        matches!(
            self,
            Self::NeutralGlass | Self::RadixGlass | Self::LiquidGlass
        )
    }

    const fn is_liquid(self) -> bool {
        matches!(self, Self::LiquidGlass)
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

fn tinted(hex: u32, alpha: f32) -> Hsla {
    Hsla::from(rgb(hex)).opacity(alpha)
}

fn glass_pair(light: Hsla, dark: Hsla) -> AdaptiveColor {
    AdaptiveColor::new(light, dark)
}

fn apply_glass_colors(theme: &mut Theme, radix: bool) {
    apply_glass_colors_for(theme, radix, NATIVE_GLASS);
}

fn apply_glass_colors_for(theme: &mut Theme, radix: bool, native_glass: bool) {
    // Keep underlying text from competing with floating content on the
    // Windows and Linux frosted canvas.
    let (popover_light_alpha, popover_dark_alpha) = if native_glass {
        (0.83, 0.84)
    } else {
        (0.95, 0.96)
    };
    let colors = if radix {
        // Radix Glass: indigo tint over macOS native material or the
        // Windows and Linux ambient canvas.
        [
            (
                "workbench-glass-canvas",
                glass_pair(tinted(0xd9e2fa, 1.0), tinted(0x0e1326, 1.0)),
            ),
            (
                "workbench-glass-stage",
                glass_pair(tinted(0xf6f8fe, 1.0), tinted(0x111420, 1.0)),
            ),
            (
                "workbench-glass-title",
                glass_pair(tinted(0xe0e9fc, 0.72), tinted(0x1a2138, 0.78)),
            ),
            (
                "workbench-glass-sidebar",
                glass_pair(tinted(0xdbe5fa, 0.68), tinted(0x151b30, 0.79)),
            ),
            (
                "workbench-glass-panel",
                glass_pair(tinted(0xedf2ff, 0.80), tinted(0x1c2236, 0.80)),
            ),
            (
                "workbench-glass-popover",
                glass_pair(
                    tinted(0xf0f5ff, popover_light_alpha),
                    tinted(0x1a2034, popover_dark_alpha),
                ),
            ),
            (
                "workbench-glass-control",
                glass_pair(tinted(0xe4ecfd, 0.72), tinted(0x9eb1ff, 0.13)),
            ),
            (
                "workbench-glass-control-hover",
                glass_pair(tinted(0xcfdcfb, 0.86), tinted(0x9eb1ff, 0.23)),
            ),
            (
                "workbench-glass-border",
                glass_pair(tinted(0x3e63dd, 0.25), tinted(0x9eb1ff, 0.27)),
            ),
            (
                "workbench-frost-edge",
                glass_pair(tinted(0xd0ddfa, 0.76), tinted(0x101528, 0.80)),
            ),
            (
                "workbench-frost-mid",
                glass_pair(tinted(0xe8effe, 0.66), tinted(0x222d4e, 0.70)),
            ),
            (
                "workbench-frost-light",
                glass_pair(tinted(0xffffff, 0.36), tinted(0xd6e1ff, 0.19)),
            ),
            (
                "workbench-frost-shade",
                glass_pair(tinted(0x3e63dd, 0.21), tinted(0x3e63dd, 0.35)),
            ),
            (
                "workbench-frost-rim",
                glass_pair(tinted(0xffffff, 0.94), tinted(0xd6e1ff, 0.34)),
            ),
        ]
    } else {
        // Neutral Glass: frosted silver-ice monochrome glass with crisp
        // specular rim and clear depth separation from plain Neutral.
        [
            (
                "workbench-glass-canvas",
                glass_pair(tinted(0xdfe4ec, 1.0), tinted(0x0d1117, 1.0)),
            ),
            (
                "workbench-glass-stage",
                glass_pair(tinted(0xf7f9fc, 1.0), tinted(0x11141a, 1.0)),
            ),
            (
                "workbench-glass-title",
                glass_pair(tinted(0xe8edf5, 0.72), tinted(0x1e232c, 0.78)),
            ),
            (
                "workbench-glass-sidebar",
                glass_pair(tinted(0xe2e8f2, 0.68), tinted(0x181d25, 0.79)),
            ),
            (
                "workbench-glass-panel",
                glass_pair(tinted(0xf0f4fa, 0.80), tinted(0x20252e, 0.80)),
            ),
            (
                "workbench-glass-popover",
                glass_pair(
                    tinted(0xf3f6fb, popover_light_alpha),
                    tinted(0x1e232c, popover_dark_alpha),
                ),
            ),
            (
                "workbench-glass-control",
                glass_pair(tinted(0xe9eef6, 0.72), tinted(0xffffff, 0.10)),
            ),
            (
                "workbench-glass-control-hover",
                glass_pair(tinted(0xd6e0ee, 0.86), tinted(0xffffff, 0.19)),
            ),
            (
                "workbench-glass-border",
                glass_pair(tinted(0x0f172a, 0.16), tinted(0xffffff, 0.18)),
            ),
            (
                "workbench-frost-edge",
                glass_pair(tinted(0xd8e0ec, 0.74), tinted(0x12161d, 0.80)),
            ),
            (
                "workbench-frost-mid",
                glass_pair(tinted(0xecf1f8, 0.66), tinted(0x262d38, 0.70)),
            ),
            (
                "workbench-frost-light",
                glass_pair(tinted(0xffffff, 0.33), tinted(0xe2e8f0, 0.17)),
            ),
            (
                "workbench-frost-shade",
                glass_pair(tinted(0x64748b, 0.17), tinted(0x94a3b8, 0.15)),
            ),
            (
                "workbench-frost-rim",
                glass_pair(tinted(0xffffff, 0.93), tinted(0xffffff, 0.29)),
            ),
        ]
    };
    for (name, color) in colors {
        theme.set_color(name, color);
    }
    // Original muted text is tuned for the solid palette. Frosted lights and
    // shadows need a wider contrast range without changing other text styles.
    theme.set_color(
        "workbench-muted",
        glass_pair(tinted(0x414b60, 1.0), tinted(0xcbd4e4, 1.0)),
    );
}

fn apply_liquid_glass_colors(theme: &mut Theme) {
    apply_liquid_glass_colors_for(theme, NATIVE_GLASS);
}

fn apply_liquid_glass_colors_for(theme: &mut Theme, native_glass: bool) {
    // Clear chrome over a still field of color. Reading surfaces stay
    // nearly opaque. The primary fill is darker than the orb blue so
    // white label text keeps a 4.5:1 contrast.
    let (popover_light_alpha, popover_dark_alpha) = if native_glass {
        (0.84, 0.84)
    } else {
        (0.95, 0.96)
    };
    let primary = glass_pair(tinted(0x0071e3, 1.0), tinted(0x0071e3, 1.0));
    let on_primary = glass_pair(tinted(0xffffff, 1.0), tinted(0xffffff, 1.0));
    let lens = glass_pair(tinted(0xb9d4ff, 0.92), tinted(0x8eb6ff, 0.30));
    theme.set_color("primary", primary);
    theme.set_color("primary-foreground", on_primary);
    theme.set_color(
        "primary-hover",
        glass_pair(tinted(0x005bb5, 1.0), tinted(0x005bb5, 1.0)),
    );
    theme.set_color(
        "accent-text",
        glass_pair(tinted(0x0a84ff, 1.0), tinted(0x9ecbff, 1.0)),
    );
    theme.set_color("row-selection", lens);
    theme.set_color("selection", lens);
    apply_workbench_colors(theme, false);
    theme.set_color(
        "workbench-outline",
        glass_pair(tinted(0x0a84ff, 0.55), tinted(0x9ecbff, 0.70)),
    );
    let colors = [
        (
            "workbench-glass-canvas",
            glass_pair(tinted(0xa8c6ff, 1.0), tinted(0x070b16, 1.0)),
        ),
        (
            "workbench-glass-stage",
            glass_pair(tinted(0xf7faff, 0.86), tinted(0x101722, 0.90)),
        ),
        (
            "workbench-glass-title",
            glass_pair(tinted(0xffffff, 0.46), tinted(0x121826, 0.72)),
        ),
        (
            "workbench-glass-sidebar",
            glass_pair(tinted(0xffffff, 0.50), tinted(0x141b2c, 0.74)),
        ),
        (
            "workbench-glass-panel",
            glass_pair(tinted(0xf4f8ff, 0.94), tinted(0x121826, 0.92)),
        ),
        (
            "workbench-glass-popover",
            glass_pair(
                tinted(0xf7faff, popover_light_alpha),
                tinted(0x161d2e, popover_dark_alpha),
            ),
        ),
        (
            "workbench-glass-control",
            glass_pair(tinted(0xdbe7ff, 0.55), tinted(0xffffff, 0.10)),
        ),
        (
            "workbench-glass-control-hover",
            glass_pair(tinted(0xc5d8ff, 0.78), tinted(0xffffff, 0.22)),
        ),
        (
            "workbench-glass-border",
            glass_pair(tinted(0xffffff, 0.72), tinted(0xffffff, 0.28)),
        ),
        (
            "workbench-frost-edge",
            glass_pair(tinted(0xd5e4ff, 0.55), tinted(0x0c1220, 0.72)),
        ),
        (
            "workbench-frost-mid",
            glass_pair(tinted(0xeef4ff, 0.48), tinted(0x1c2744, 0.55)),
        ),
        (
            "workbench-frost-light",
            glass_pair(tinted(0xffffff, 0.50), tinted(0xffffff, 0.18)),
        ),
        (
            "workbench-frost-shade",
            glass_pair(tinted(0x0a84ff, 0.14), tinted(0x5e5ce6, 0.28)),
        ),
        (
            "workbench-frost-rim",
            glass_pair(tinted(0xffffff, 0.96), tinted(0xffffff, 0.42)),
        ),
        (
            "workbench-liquid-orb-blue",
            glass_pair(tinted(0x5aa6ff, 0.82), tinted(0x0a84ff, 0.72)),
        ),
        (
            "workbench-liquid-orb-violet",
            glass_pair(tinted(0xc9a6ff, 0.70), tinted(0x5e5ce6, 0.64)),
        ),
        (
            "workbench-liquid-orb-rose",
            glass_pair(tinted(0xffb7a8, 0.62), tinted(0xff375f, 0.50)),
        ),
        (
            "workbench-liquid-orb-amber",
            glass_pair(tinted(0xffe08a, 0.58), tinted(0xff9f0a, 0.42)),
        ),
    ];
    for (name, color) in colors {
        theme.set_color(name, color);
    }
    theme.set_color(
        "workbench-muted",
        glass_pair(tinted(0x2c3a52, 1.0), tinted(0xd5deee, 1.0)),
    );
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

pub(crate) fn uses_liquid() -> impl Fn() -> bool + Copy + 'static {
    let prefs = use_context::<Preferences>();
    move || prefs.is_some_and(|prefs| prefs.style().is_liquid())
}

pub(crate) fn uses_native_glass() -> impl Fn() -> bool + Copy + 'static {
    let uses_glass = uses_glass();
    move || NATIVE_GLASS && uses_glass()
}

fn theme_with_fonts(style: Style, sans: &str, mono: &str) -> Theme {
    let radix = style.is_radix();
    let mut theme = if radix {
        RADIX_THEME.clone()
    } else {
        NEUTRAL_THEME.clone()
    };
    if style.is_liquid() {
        apply_liquid_glass_colors(&mut theme);
    } else if style.has_glass() {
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
    use nsh_core::prelude::{Rgba, rgb};

    #[test]
    fn font_preferences_keep_all_palettes_and_css_family_parsing() {
        for style in [
            Style::Neutral,
            Style::Radix,
            Style::NeutralGlass,
            Style::RadixGlass,
            Style::LiquidGlass,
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
            (Style::LiquidGlass, r#""liquid_glass""#),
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
                plain.color("workbench-muted"),
                Some(original.muted_foreground)
            );
            assert_ne!(
                plain.color("workbench-muted"),
                glass.color("workbench-muted")
            );
            for name in [
                "workbench-glass-canvas",
                "workbench-glass-stage",
                "workbench-glass-title",
                "workbench-glass-sidebar",
                "workbench-glass-panel",
                "workbench-glass-popover",
                "workbench-glass-control",
                "workbench-glass-control-hover",
                "workbench-glass-border",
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
    fn glass_tokens_have_visible_contrast_against_plain_surfaces() {
        let max_channel_delta = |a: Rgba, b: Rgba| -> f32 {
            (a.r - b.r)
                .abs()
                .max((a.g - b.g).abs())
                .max((a.b - b.b).abs())
                * 255.0
        };
        let stacked_alpha = |base_alpha: f32, overlay_alpha: f32| -> f32 {
            overlay_alpha + base_alpha * (1.0 - overlay_alpha)
        };

        for (plain_style, glass_style) in [
            (Style::Neutral, Style::NeutralGlass),
            (Style::Radix, Style::RadixGlass),
        ] {
            let plain = theme_with_fonts(plain_style, "", "");
            let glass = theme_with_fonts(glass_style, "", "");

            let plain_sidebar_light = Rgba::from(plain.sidebar.light);
            let plain_sidebar_dark = Rgba::from(plain.sidebar.dark);
            let plain_card_light = Rgba::from(plain.card.light);
            let plain_card_dark = Rgba::from(plain.card.dark);
            let glass_sidebar = glass.color("workbench-glass-sidebar").unwrap();
            let glass_title = glass.color("workbench-glass-title").unwrap();
            let glass_canvas = glass.color("workbench-glass-canvas").unwrap();
            let glass_control = glass.color("workbench-glass-control").unwrap();
            let glass_hover = glass.color("workbench-glass-control-hover").unwrap();
            let frost_light = glass.color("workbench-frost-light").unwrap();

            // Translucent glass chrome must have alpha < 0.90, and stacking the
            // top frost sheen must also remain translucent (< 0.90) so native
            // behind-window blur and ambient tint are never washed out.
            for (name, color) in [
                ("workbench-glass-sidebar", glass_sidebar),
                ("workbench-glass-title", glass_title),
            ] {
                assert!(
                    color.light.a < 0.90,
                    "{glass_style:?} light {name} must be translucent"
                );
                assert!(
                    color.dark.a < 0.90,
                    "{glass_style:?} dark {name} must be translucent"
                );
                assert!(
                    stacked_alpha(color.light.a, frost_light.light.a) < 0.90,
                    "{glass_style:?} light {name} + frost-light stacks too opaque"
                );
                assert!(
                    stacked_alpha(color.dark.a, frost_light.dark.a) < 0.90,
                    "{glass_style:?} dark {name} + frost-light stacks too opaque"
                );
            }

            // Floating surfaces use more opacity on the non-native canvas.
            let mut native_blur_theme = plain.clone();
            super::apply_glass_colors_for(&mut native_blur_theme, glass_style.is_radix(), true);
            let native_popover = native_blur_theme.color("workbench-glass-popover").unwrap();
            assert!(native_popover.light.a < 0.90);
            assert!(native_popover.dark.a < 0.90);

            let mut fallback_theme = plain.clone();
            super::apply_glass_colors_for(&mut fallback_theme, glass_style.is_radix(), false);
            let fallback_popover = fallback_theme.color("workbench-glass-popover").unwrap();
            assert!(fallback_popover.light.a >= 0.94);
            assert!(fallback_popover.dark.a >= 0.94);

            // Blended over the fallback canvas, glass sidebar must differ visibly
            // from the plain sidebar in light mode (prevents invisible delta<=5 regressions).
            let blended_light =
                Rgba::from(glass_canvas.light).blend(Rgba::from(glass_sidebar.light));
            assert!(
                max_channel_delta(blended_light, plain_sidebar_light) >= 16.0,
                "{glass_style:?} light sidebar too close to plain sidebar"
            );

            // Glass highlight in dark mode must visibly separate from plain dark sidebar.
            let blended_dark_light = plain_sidebar_dark.blend(Rgba::from(frost_light.dark));
            assert!(
                max_channel_delta(blended_dark_light, plain_sidebar_dark) >= 24.0,
                "{glass_style:?} dark frost highlight too faint"
            );

            // Hover state must stay visibly distinct over both white panels and
            // glass controls in Light mode, and over dark panels in Dark mode.
            let control_on_white = plain_card_light.blend(Rgba::from(glass_control.light));
            let hover_on_white = plain_card_light.blend(Rgba::from(glass_hover.light));
            assert!(
                max_channel_delta(hover_on_white, plain_card_light) >= 24.0,
                "{glass_style:?} light hover must be visible over white panels"
            );
            assert!(
                max_channel_delta(hover_on_white, control_on_white) >= 14.0,
                "{glass_style:?} light hover must differ visibly from resting control"
            );
            let control_on_dark = plain_card_dark.blend(Rgba::from(glass_control.dark));
            let hover_on_dark = plain_card_dark.blend(Rgba::from(glass_hover.dark));
            assert!(
                max_channel_delta(hover_on_dark, control_on_dark) >= 14.0,
                "{glass_style:?} dark hover must differ visibly from resting control"
            );

            // Dark sidebar over a pure white behind-window surface
            // must keep foreground text strongly legible.
            let worst_dark_bg = rgb(0xffffff).blend(Rgba::from(glass_sidebar.dark));
            let fg_contrast = glass.foreground.dark.contrast_ratio(worst_dark_bg.into());
            assert!(
                fg_contrast >= 7.0,
                "{glass_style:?} dark sidebar contrast over white backing too low: {fg_contrast:.2}"
            );
        }
    }

    #[test]
    fn glass_workbench_muted_text_contrasts_with_frosted_surfaces() {
        for style in [Style::NeutralGlass, Style::RadixGlass] {
            let theme = theme_with_fonts(style, "", "");
            for dark in [false, true] {
                let color = |name| {
                    let color = theme.color(name).unwrap();
                    if dark { color.dark } else { color.light }
                };
                let muted = color("workbench-muted");
                let light = Rgba::from(color("workbench-frost-light"));
                let shade = Rgba::from(color("workbench-frost-shade"));
                for (backing, stop) in [
                    ("workbench-glass-canvas", "workbench-glass-title"),
                    ("workbench-glass-canvas", "workbench-glass-sidebar"),
                    ("workbench-glass-canvas", "workbench-frost-mid"),
                    ("workbench-glass-canvas", "workbench-frost-edge"),
                    ("workbench-glass-stage", "workbench-glass-panel"),
                ] {
                    let surface = Rgba::from(color(backing)).blend(color(stop).into());
                    // The shade layer is painted over the highlight in the chrome.
                    for background in [
                        surface,
                        surface.blend(light),
                        surface.blend(shade),
                        surface.blend(light).blend(shade),
                    ] {
                        let contrast = muted.contrast_ratio(background.into());
                        assert!(
                            contrast >= 4.5,
                            "{style:?} dark={dark} {stop}: {contrast:.2}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn liquid_glass_is_its_own_material_and_keeps_text_readable() {
        let neutral = theme_with_fonts(Style::Neutral, "", "");
        let liquid = theme_with_fonts(Style::LiquidGlass, "", "");
        assert!(Style::LiquidGlass.has_glass());
        assert!(Style::LiquidGlass.is_liquid());
        assert!(!Style::LiquidGlass.is_radix());
        assert_eq!(liquid.radius, neutral.radius);
        assert_eq!(liquid.background, neutral.background);
        assert_eq!(liquid.foreground, neutral.foreground);
        assert_eq!(liquid.card, neutral.card);
        assert_ne!(liquid.primary, neutral.primary);
        assert_eq!(liquid.color("workbench-primary"), Some(liquid.primary));

        for style in [
            Style::Neutral,
            Style::Radix,
            Style::NeutralGlass,
            Style::RadixGlass,
        ] {
            let theme = theme_with_fonts(style, "", "");
            for name in [
                "workbench-liquid-orb-blue",
                "workbench-liquid-orb-violet",
                "workbench-liquid-orb-rose",
                "workbench-liquid-orb-amber",
            ] {
                assert_eq!(theme.color(name), None, "{style:?} {name}");
                assert!(liquid.color(name).is_some(), "{name}");
            }
        }

        let max_channel_delta = |a: Rgba, b: Rgba| -> f32 {
            (a.r - b.r)
                .abs()
                .max((a.g - b.g).abs())
                .max((a.b - b.b).abs())
                * 255.0
        };
        let stacked_alpha = |base_alpha: f32, overlay_alpha: f32| -> f32 {
            overlay_alpha + base_alpha * (1.0 - overlay_alpha)
        };

        let sidebar = liquid.color("workbench-glass-sidebar").unwrap();
        let title = liquid.color("workbench-glass-title").unwrap();
        let stage = liquid.color("workbench-glass-stage").unwrap();
        let panel = liquid.color("workbench-glass-panel").unwrap();
        let frost_light = liquid.color("workbench-frost-light").unwrap();
        let control = liquid.color("workbench-glass-control").unwrap();
        let hover = liquid.color("workbench-glass-control-hover").unwrap();
        for (name, color) in [
            ("workbench-glass-sidebar", sidebar),
            ("workbench-glass-title", title),
        ] {
            assert!(color.light.a < 0.90, "light {name}");
            assert!(color.dark.a < 0.90, "dark {name}");
            assert!(stacked_alpha(color.light.a, frost_light.light.a) < 0.90);
            assert!(stacked_alpha(color.dark.a, frost_light.dark.a) < 0.90);
        }
        assert!(stage.light.a >= 0.84 && stage.light.a < 0.92);
        assert!(stage.dark.a >= 0.88 && stage.dark.a < 0.94);
        assert!(
            panel.light.a >= 0.92,
            "the history card stays nearly opaque"
        );
        assert!(panel.dark.a >= 0.92, "the history card stays nearly opaque");

        let mut native = neutral.clone();
        super::apply_liquid_glass_colors_for(&mut native, true);
        let native_popover = native.color("workbench-glass-popover").unwrap();
        assert!(native_popover.light.a < 0.90);
        assert!(native_popover.dark.a < 0.90);
        let mut fallback = neutral.clone();
        super::apply_liquid_glass_colors_for(&mut fallback, false);
        let fallback_popover = fallback.color("workbench-glass-popover").unwrap();
        assert!(fallback_popover.light.a >= 0.94);
        assert!(fallback_popover.dark.a >= 0.94);

        let canvas = liquid.color("workbench-glass-canvas").unwrap();
        let blended_light = Rgba::from(canvas.light).blend(Rgba::from(sidebar.light));
        assert!(
            max_channel_delta(blended_light, Rgba::from(neutral.sidebar.light)) >= 16.0,
            "liquid light sidebar too close to plain sidebar"
        );
        let card_light = Rgba::from(neutral.card.light);
        let card_dark = Rgba::from(neutral.card.dark);
        let control_on_white = card_light.blend(Rgba::from(control.light));
        let hover_on_white = card_light.blend(Rgba::from(hover.light));
        assert!(max_channel_delta(hover_on_white, card_light) >= 24.0);
        assert!(max_channel_delta(hover_on_white, control_on_white) >= 14.0);
        let control_on_dark = card_dark.blend(Rgba::from(control.dark));
        let hover_on_dark = card_dark.blend(Rgba::from(hover.dark));
        assert!(max_channel_delta(hover_on_dark, control_on_dark) >= 14.0);

        let worst_dark_bg = rgb(0xffffff).blend(Rgba::from(sidebar.dark));
        let fg_contrast = liquid.foreground.dark.contrast_ratio(worst_dark_bg.into());
        assert!(
            fg_contrast >= 7.0,
            "dark sidebar contrast: {fg_contrast:.2}"
        );

        let primary_contrast = liquid
            .primary_foreground
            .light
            .contrast_ratio(liquid.primary.light);
        assert!(
            primary_contrast >= 4.5,
            "primary label contrast: {primary_contrast:.2}"
        );

        for dark in [false, true] {
            let color = |name: &str| {
                let color = liquid.color(name).unwrap();
                if dark { color.dark } else { color.light }
            };
            let muted = color("workbench-muted");
            let light = Rgba::from(color("workbench-frost-light"));
            let shade = Rgba::from(color("workbench-frost-shade"));
            for (backing, stop) in [
                ("workbench-glass-canvas", "workbench-glass-title"),
                ("workbench-glass-canvas", "workbench-glass-sidebar"),
                ("workbench-glass-canvas", "workbench-frost-mid"),
                ("workbench-glass-canvas", "workbench-frost-edge"),
                ("workbench-glass-stage", "workbench-glass-panel"),
            ] {
                let surface = Rgba::from(color(backing)).blend(color(stop).into());
                for background in [
                    surface,
                    surface.blend(light),
                    surface.blend(shade),
                    surface.blend(light).blend(shade),
                ] {
                    let contrast = muted.contrast_ratio(background.into());
                    assert!(contrast >= 4.5, "liquid dark={dark} {stop}: {contrast:.2}");
                }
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
