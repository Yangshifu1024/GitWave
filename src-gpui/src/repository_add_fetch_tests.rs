use super::fetch_menu_enabled;

#[test]
fn fetch_is_enabled_only_while_a_repository_is_open_and_sync_is_idle() {
    assert!(!fetch_menu_enabled(false, false));
    assert!(!fetch_menu_enabled(false, true));
    assert!(!fetch_menu_enabled(true, true));
    assert!(fetch_menu_enabled(true, false));
}
