use super::*;

#[test]
fn proxy_settings_unset_falls_back_to_default() {
    let ctx = fresh_ctx();
    assert_eq!(
        get_proxy_settings(&ctx).expect("get"),
        ProxySettings::default()
    );
}

#[test]
fn proxy_settings_manual_url_is_normalized_and_persisted() {
    let ctx = fresh_ctx();
    let stored = validate_and_store_proxy_settings(
        &*ctx.app_settings.lock().unwrap(),
        ProxySettings {
            mode: ProxyMode::Manual,
            manual_url: Some(" 127.0.0.1:7890 ".to_string()),
        },
    )
    .expect("manual with valid url");
    assert_eq!(stored.manual_url.as_deref(), Some("http://127.0.0.1:7890"));
    assert_eq!(get_proxy_settings(&ctx).expect("get"), stored);
}

#[test]
fn proxy_settings_manual_rejects_unusable_url() {
    let ctx = fresh_ctx();
    let err = validate_and_store_proxy_settings(
        &*ctx.app_settings.lock().unwrap(),
        ProxySettings {
            mode: ProxyMode::Manual,
            manual_url: Some("ftp://proxy:21".to_string()),
        },
    )
    .expect_err("manual with ftp url must be rejected");
    assert_eq!(err.code(), codes::usecases::PROXY_URL_INVALID);
}

#[test]
fn proxy_settings_manual_with_blank_url_means_no_proxy() {
    let ctx = fresh_ctx();
    let stored = validate_and_store_proxy_settings(
        &*ctx.app_settings.lock().unwrap(),
        ProxySettings {
            mode: ProxyMode::Manual,
            manual_url: Some("   ".to_string()),
        },
    )
    .expect("manual with blank url is allowed");
    assert_eq!(stored.manual_url, None);
}

#[test]
fn proxy_settings_off_keeps_stored_url_but_system_blanks_it() {
    let ctx = fresh_ctx();
    let stored = validate_and_store_proxy_settings(
        &*ctx.app_settings.lock().unwrap(),
        ProxySettings {
            mode: ProxyMode::Off,
            manual_url: Some("http://127.0.0.1:7890".to_string()),
        },
    )
    .expect("off keeps the url");
    assert_eq!(stored.manual_url.as_deref(), Some("http://127.0.0.1:7890"));

    let stored = validate_and_store_proxy_settings(
        &*ctx.app_settings.lock().unwrap(),
        ProxySettings {
            mode: ProxyMode::System,
            manual_url: Some("  ".to_string()),
        },
    )
    .expect("system with blank url");
    assert_eq!(stored.manual_url, None);
}
