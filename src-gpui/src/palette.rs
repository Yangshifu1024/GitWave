//! Light-theme accent from the stored WebView palette.
//!
//! Native Blue keeps the preview's existing blue. Tide uses the light accent
//! from the original tokens. Dark surfaces are not applied here.
use std::sync::OnceLock;

const NATIVE: u32 = 0x0485f7;
const NATIVE_HOVER: u32 = 0x1477cb;
const TIDE: u32 = 0x1a8f8a;
const TIDE_HOVER: u32 = 0x157873;

static ACCENT: OnceLock<u32> = OnceLock::new();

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

pub(crate) fn use_stored(stored: Option<&str>) {
    let _ = ACCENT.set(color(stored));
}

pub(crate) fn accent() -> u32 {
    *ACCENT.get().unwrap_or(&NATIVE)
}

pub(crate) fn accent_hover() -> u32 {
    hover(if accent() == TIDE { Some("tide") } else { None })
}

pub(crate) fn accent_rgba(alpha: u32) -> u32 {
    (accent() << 8) | (alpha & 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
