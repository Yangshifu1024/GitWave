//! Supported AI reply languages.

/// Languages the Settings UI offers; anything else sanitizes to `None`.
pub const AI_LANGUAGES: [&str; 4] = ["en", "zh", "ja", "ko"];

/// Sanitize a client-supplied language tag. Unknown values behave like the
/// default (no directive) instead of erroring — the preference is advisory.
#[must_use]
pub fn sanitize(value: Option<&str>) -> Option<&'static str> {
    let value = value?;
    AI_LANGUAGES.iter().find(|tag| **tag == value).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_accepts_supported_languages() {
        assert_eq!(sanitize(Some("en")), Some("en"));
        assert_eq!(sanitize(Some("zh")), Some("zh"));
        assert_eq!(sanitize(Some("ja")), Some("ja"));
        assert_eq!(sanitize(Some("ko")), Some("ko"));
    }

    #[test]
    fn sanitize_rejects_unknown_and_absent() {
        assert_eq!(sanitize(None), None);
        assert_eq!(sanitize(Some("fr")), None);
        assert_eq!(sanitize(Some("zh-CN")), None, "UI locales are not AI tags");
        assert_eq!(sanitize(Some("")), None);
    }
}
