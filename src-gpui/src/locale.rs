use icu_locale_core::Locale;

pub fn locale_for_tag(tag: &str) -> Option<Locale> {
    // WebKitGTK maps the C locale (also C.UTF-8) to ICU's US POSIX tailoring.
    let tag = if matches!(tag, "C" | "POSIX") {
        "en-US-posix"
    } else {
        tag
    };
    tag.parse().ok()
}

pub fn system() -> Option<Locale> {
    sys_locale::get_locales().find_map(|s| locale_for_tag(&s))
}
