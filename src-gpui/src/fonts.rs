//! Native equivalents of the bundled code faces and fallback chain in tokens.css.
use gpui_kit::{App, Font, FontFallbacks, font};
use std::{borrow::Cow, sync::OnceLock};

pub fn register(cx: &App) -> anyhow::Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!(
            "../assets/roboto-mono/RobotoMono-Regular.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../assets/roboto-mono/RobotoMono-Medium.ttf"
        )),
    ])
}

const MONO_FALLBACKS: [&str; 8] = [
    "Cascadia Mono",
    "SF Mono",
    "Menlo",
    "Consolas",
    "Microsoft YaHei",
    "PingFang SC",
    "Noto Sans CJK SC",
    "monospace",
];
const BUNDLED_MONO: &str = "GitWave Roboto Mono";
const SANS_FALLBACKS: [&str; 4] = ["system-ui", "Ubuntu", "Segoe UI", "sans-serif"];

static STORED_MONO: OnceLock<Option<String>> = OnceLock::new();

pub(crate) fn use_stored_mono(stored: Option<&str>) {
    let _ = STORED_MONO.set(stored.map(str::to_owned));
}

pub(crate) fn family_list(stored: Option<&str>) -> Vec<String> {
    stored
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Preview root size. The web default of 16px maps to the preview's 12px root,
/// and an explicit size scales around that pair.
pub(crate) fn ui_text_size(stored_px: Option<u32>) -> f32 {
    const PREVIEW_ROOT: f32 = 12.;
    const WEB_ROOT: f32 = 16.;
    let px = stored_px.unwrap_or(16).clamp(12, 20) as f32;
    PREVIEW_ROOT * px / WEB_ROOT
}

pub(crate) fn sans(stored: &str) -> Font {
    let names = family_list(Some(stored));
    let family = names
        .first()
        .cloned()
        .unwrap_or_else(|| SANS_FALLBACKS[0].to_owned());
    face(family, names.into_iter().skip(1).collect(), &SANS_FALLBACKS)
}

pub fn mono() -> Font {
    static FACE: OnceLock<Font> = OnceLock::new();
    FACE.get_or_init(|| {
        let stored = STORED_MONO.get().and_then(|value| value.as_deref());
        let (family, fallbacks) = mono_faces(stored);
        Font {
            fallbacks: Some(FontFallbacks::from_fonts(fallbacks)),
            ..font(family)
        }
    })
    .clone()
}

pub(crate) fn mono_faces(stored: Option<&str>) -> (String, Vec<String>) {
    let names = family_list(stored);
    let family = names
        .first()
        .cloned()
        .unwrap_or_else(|| BUNDLED_MONO.to_owned());
    let mut leading = names.into_iter().skip(1).collect::<Vec<_>>();
    if family != BUNDLED_MONO {
        leading.push(BUNDLED_MONO.to_owned());
    }
    (family, chain(leading, &MONO_FALLBACKS))
}

fn face(family: String, leading: Vec<String>, rest: &[&str]) -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(chain(leading, rest))),
        ..font(family)
    }
}

fn chain(mut names: Vec<String>, rest: &[&str]) -> Vec<String> {
    for name in rest {
        if !names.iter().any(|item| item == name) {
            names.push((*name).to_owned());
        }
    }
    names
}

pub fn tabular_digits() -> gpui_kit::FontFeatures {
    static FEATURES: OnceLock<gpui_kit::FontFeatures> = OnceLock::new();
    FEATURES
        .get_or_init(|| gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
        .clone()
}

#[cfg(test)]
mod tests {
    use super::{family_list, mono_faces, ui_text_size};

    #[test]
    fn the_web_default_size_keeps_the_preview_root() {
        assert_eq!(ui_text_size(None), 12.);
        assert_eq!(ui_text_size(Some(16)), 12.);
        assert_eq!(ui_text_size(Some(20)), 15.);
        assert_eq!(ui_text_size(Some(12)), 9.);
    }

    #[test]
    fn a_stored_mono_face_leads_the_bundled_chain() {
        assert_eq!(mono_faces(None).0, "GitWave Roboto Mono");
        assert_eq!(mono_faces(None).1[0], "Cascadia Mono");
        let (family, fallbacks) = mono_faces(Some("JetBrains Mono, Cascadia Mono"));
        assert_eq!(family, "JetBrains Mono");
        assert_eq!(fallbacks[0], "Cascadia Mono");
        assert_eq!(fallbacks[1], "GitWave Roboto Mono");
        assert_eq!(
            fallbacks
                .iter()
                .filter(|name| *name == "Cascadia Mono")
                .count(),
            1
        );
        assert!(family_list(Some("  Inter , Roboto ")).len() == 2);
    }
}
