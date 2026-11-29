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

pub fn mono() -> Font {
    static FACE: OnceLock<Font> = OnceLock::new();
    FACE.get_or_init(|| Font {
        fallbacks: Some(FontFallbacks::from_fonts(
            [
                "Cascadia Mono",
                "SF Mono",
                "Menlo",
                "Consolas",
                "Microsoft YaHei",
                "PingFang SC",
                "Noto Sans CJK SC",
                "monospace",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        )),
        ..font("GitWave Roboto Mono")
    })
    .clone()
}

pub fn tabular_digits() -> gpui_kit::FontFeatures {
    static FEATURES: OnceLock<gpui_kit::FontFeatures> = OnceLock::new();
    FEATURES
        .get_or_init(|| gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
        .clone()
}
