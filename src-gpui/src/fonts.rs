//! Native equivalents of the bundled code faces and fallback chain in tokens.css.
use gpui_kit::{App, Font, FontFallbacks, component::ActiveTheme as _, font};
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

static STORED_MONO: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);
static MONO_PX: std::sync::RwLock<f32> = std::sync::RwLock::new(12.);
static FACE: std::sync::Mutex<Option<(String, Font)>> = std::sync::Mutex::new(None);

pub(crate) fn use_stored_mono_size(stored: Option<&str>) {
    let parsed = stored.and_then(|value| value.parse::<f32>().ok());
    *MONO_PX
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = mono_scale(parsed) * 12.;
}

/// The web mono size is a scale against the 12px code size. `base` is that
/// unscaled size, so 12 stays 12 until a larger preference is stored.
pub(crate) fn mono_px(base: f32) -> f32 {
    let size = *MONO_PX
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    base * size / 12.
}

pub(crate) fn mono_scale(stored_px: Option<f32>) -> f32 {
    stored_px
        .filter(|value| value.is_finite())
        .unwrap_or(12.)
        .clamp(10., 20.)
        / 12.
}

pub(crate) fn use_stored_mono(stored: Option<&str>) {
    let next = stored
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);
    *STORED_MONO
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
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

/// Match the WebView's Latin menu metrics on Linux when the workbench uses
/// its default face. Non-ASCII labels and explicit fonts stay inherited.
pub(crate) fn application_menu_sans(window: &gpui_kit::Window, cx: &App) -> Option<Font> {
    let inherited = window.text_style();
    if !cfg!(target_os = "linux")
        || inherited.font_family != cx.theme().font_family
        || inherited.font_fallbacks.is_some()
    {
        return None;
    }
    static MENU_SANS: OnceLock<Option<Font>> = OnceLock::new();
    MENU_SANS
        .get_or_init(|| {
            let families = cx.text_system().all_font_names();
            ["Arial", "Liberation Sans"]
                .into_iter()
                .find(|name| families.iter().any(|family| family == name))
                .map(font)
        })
        .clone()
}

pub fn mono() -> Font {
    let stored = STORED_MONO
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let key = stored.clone().unwrap_or_default();
    let mut cached = FACE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((current, face)) = cached.as_ref()
        && current == &key
    {
        return face.clone();
    }
    let (family, fallbacks) = mono_faces(stored.as_deref());
    let built = Font {
        fallbacks: Some(FontFallbacks::from_fonts(fallbacks)),
        ..font(family)
    };
    *cached = Some((key, built.clone()));
    built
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
    use super::{family_list, mono_faces, mono_scale, ui_text_size};

    #[test]
    fn mono_size_scales_from_the_twelve_pixel_base() {
        assert_eq!(mono_scale(None), 1.);
        assert_eq!(mono_scale(Some(12.)), 1.);
        assert_eq!(mono_scale(Some(18.)), 1.5);
        assert_eq!(mono_scale(Some(20.)), 20. / 12.);
        assert_eq!(mono_scale(Some(8.)), 10. / 12.);
    }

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
