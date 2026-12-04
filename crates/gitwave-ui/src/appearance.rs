use nsh_base::Theme;
use nsh_core::{element::set_tokens, prelude::*};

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
pub(crate) struct Preferences(Signal<[String; Preference::ALL.len()]>);

impl Preferences {
    pub(crate) fn new() -> Self {
        let prefs = Self(signal(Default::default()));
        provide_context(prefs);
        effect(move || {
            let theme = theme_with_fonts(
                &prefs.value(Preference::Sans),
                &prefs.value(Preference::Mono),
            );
            set_tokens(theme.into_tokens());
        });
        prefs
    }

    pub(crate) fn install(self, values: [String; Preference::ALL.len()]) {
        self.0.set(values);
    }

    pub(crate) fn value(self, preference: Preference) -> String {
        self.0.with(|values| values[preference as usize].clone())
    }

    pub(crate) fn set(self, preference: Preference, value: String) {
        self.0.update(|values| values[preference as usize] = value);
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

fn theme_with_fonts(sans: &str, mono: &str) -> Theme {
    if sans.is_empty() && mono.is_empty() {
        return Theme::default();
    }
    // Use NSH's CSS family parsing for quotes, fallback lists, and system fonts.
    let overrides = serde_json::json!({
        "cssVars": { "theme": { "font-sans": sans, "font-mono": mono } }
    });
    Theme::from_json(&overrides.to_string()).expect("font overrides serialize to a valid theme")
}

pub(crate) fn code_size() -> impl Fn() -> Points + Copy + 'static {
    let fonts = use_context::<Preferences>();
    move || fonts.map_or(px(12.0), |fonts| fonts.mono_size())
}

#[cfg(test)]
mod tests {
    use super::theme_with_fonts;
    use nsh_base::Theme;

    #[test]
    fn font_preferences_keep_nsh_colors_and_css_family_parsing() {
        let default = Theme::default();
        let system = theme_with_fonts("system-ui", "");
        assert_eq!(system.font_sans, default.font_sans);
        assert_eq!(system.font_mono, default.font_mono);

        let custom = theme_with_fonts("Inter, sans-serif", "'JetBrains Mono', monospace");
        assert_eq!(custom.font_sans.as_deref(), Some("Inter"));
        assert_eq!(custom.font_mono.as_deref(), Some("JetBrains Mono"));
        assert_eq!(custom.primary, default.primary);
        assert_eq!(custom.background, default.background);
        assert_eq!(custom.ring, default.ring);
    }
}
