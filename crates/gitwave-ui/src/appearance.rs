use std::sync::LazyLock;

use nsh_base::Theme;
use nsh_core::{element::set_tokens, prelude::*};

const RADIX_THEME_JSON: &str = include_str!("radix-theme.json");
static RADIX_THEME: LazyLock<Theme> = LazyLock::new(|| {
    Theme::from_json(RADIX_THEME_JSON).expect("bundled Radix theme is valid JSON")
});
static NEUTRAL_THEME: LazyLock<Theme> = LazyLock::new(|| {
    let mut theme = Theme::default();
    theme.set_color("row-selection", theme.selection());
    theme.set_color("accent-text", theme.primary);
    theme
});

pub(crate) const STYLE_KEY: &str = "gitwave-style";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Style {
    #[default]
    Neutral,
    Radix,
}

impl Style {
    pub(crate) fn from_saved(value: Option<&str>) -> Self {
        value
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Preference {
    Sans,
    SansSize,
    Mono,
    MonoSize,
}

impl Preference {
    pub(crate) const ALL: [Self; 4] = [Self::Sans, Self::SansSize, Self::Mono, Self::MonoSize];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Sans => "gitwave-font-sans",
            Self::SansSize => "gitwave-font-sans-size",
            Self::Mono => "gitwave-font-mono",
            Self::MonoSize => "gitwave-font-mono-size",
        }
    }

    pub(crate) fn normalize(self, value: &str) -> String {
        let value = value.trim();
        match self {
            Self::Sans | Self::Mono => value.to_owned(),
            Self::SansSize => value
                .parse::<u32>()
                .ok()
                .map(|size| size.clamp(12, 20).to_string())
                .unwrap_or_default(),
            Self::MonoSize => value
                .parse::<f32>()
                .ok()
                .filter(|size| size.is_finite())
                .map(|size| size.clamp(10.0, 20.0).to_string())
                .unwrap_or_default(),
        }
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
    move || prefs.is_some_and(|prefs| prefs.style() == Style::Radix)
}

fn theme_with_fonts(style: Style, sans: &str, mono: &str) -> Theme {
    let mut theme = match style {
        Style::Neutral => NEUTRAL_THEME.clone(),
        Style::Radix => RADIX_THEME.clone(),
    };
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

    #[test]
    fn font_preferences_keep_both_palettes_and_css_family_parsing() {
        for style in [Style::Neutral, Style::Radix] {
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
        ] {
            assert_eq!(serde_json::to_string(&style).unwrap(), value);
            assert_eq!(Style::from_saved(Some(value)), style);
        }
        for value in [None, Some(r#""tide""#), Some("null"), Some("broken")] {
            assert_eq!(Style::from_saved(value), Style::Neutral);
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
