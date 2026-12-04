use nsh_core::{element::set_tokens, prelude::*};

#[derive(Clone, Copy)]
pub(crate) enum Preference {
    Palette,
    Sans,
    SansSize,
    Mono,
    MonoSize,
}

impl Preference {
    pub(crate) const ALL: [Self; 5] = [
        Self::Palette,
        Self::Sans,
        Self::SansSize,
        Self::Mono,
        Self::MonoSize,
    ];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Palette => "gitwave-palette",
            Self::Sans => "gitwave-font-sans",
            Self::SansSize => "gitwave-font-sans-size",
            Self::Mono => "gitwave-font-mono",
            Self::MonoSize => "gitwave-font-mono-size",
        }
    }

    pub(crate) fn normalize(self, value: &str) -> String {
        let value = value.trim();
        match self {
            Self::Palette if value == "tide" => "tide".into(),
            Self::Palette => "native-blue".into(),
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
pub(crate) struct Preferences(Signal<[String; 5]>);

impl Preferences {
    pub(crate) fn new() -> Self {
        let prefs = Self(signal(Default::default()));
        provide_context(prefs);
        effect(move || {
            let palette = prefs.value(Preference::Palette);
            let source = if palette == "tide" {
                include_str!("workbench-tide-theme.json")
            } else {
                include_str!("workbench-theme.json")
            };
            let mut theme: serde_json::Value =
                serde_json::from_str(source).expect("the GitWave workbench theme is valid JSON");
            let fonts = &mut theme["cssVars"]["theme"];
            let sans = prefs.value(Preference::Sans);
            if !sans.is_empty() {
                fonts["font-sans"] = sans.into();
            }
            fonts["font-mono"] = prefs.mono_family().as_ref().into();
            set_tokens(
                nsh_base::Theme::from_json(&theme.to_string())
                    .expect("the GitWave workbench theme is valid")
                    .into_tokens(),
            );
        });
        prefs
    }

    pub(crate) fn install(self, values: [String; 5]) {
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

    pub(crate) fn mono_family(self) -> SharedString {
        let custom = self.value(Preference::Mono);
        if custom.is_empty() {
            "GitWave Roboto Mono".into()
        } else {
            custom.into()
        }
    }
}

pub(crate) fn code_size() -> impl Fn() -> Points + Copy + 'static {
    let fonts = use_context::<Preferences>();
    move || fonts.map_or(px(12.0), |fonts| fonts.mono_size())
}
