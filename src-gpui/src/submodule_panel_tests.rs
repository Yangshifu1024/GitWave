use super::{add_ready, prompt_host, update_action};
use crate::locale;

#[test]
fn adding_needs_a_url_and_a_path_after_trimming() {
    assert!(!add_ready("", "libs/util"));
    assert!(!add_ready("   ", "libs/util"));
    assert!(!add_ready("https://example.com/lib.git", "  "));
    assert!(add_ready(" https://example.com/lib.git ", " libs/util "));
}

#[test]
fn an_out_of_sync_submodule_offers_sync_instead_of_update() {
    assert_eq!(update_action(true), locale::submodule("actions", "update"));
    assert_eq!(update_action(false), locale::submodule("actions", "sync"));
}

#[test]
fn the_auth_prompt_uses_the_host_and_falls_back_when_the_url_has_none() {
    assert_eq!(
        prompt_host("https://git.example.com/lib.git", "vendor"),
        "git.example.com"
    );
    assert_eq!(
        prompt_host("http://localhost:3000/lib.git", "vendor"),
        "localhost:3000"
    );
    assert_eq!(
        prompt_host("git@github.com:org/lib.git", "vendor"),
        "git@github.com:org/lib.git"
    );
    assert_eq!(prompt_host("", "vendor"), "vendor");
}
