use super::{
    branch_name_ready, recovers_old, recovery_branch_name, recovery_oid, reflog_reference,
};
use crate::locale;

#[test]
fn reset_and_amend_recover_the_previous_commit() {
    assert!(recovers_old("reset"));
    assert!(recovers_old("amend"));
    assert!(!recovers_old("commit"));
    assert_eq!(recovery_oid("reset", "old", "new"), "old");
    assert_eq!(recovery_oid("commit", "old", "new"), "new");
}

#[test]
fn the_branch_scope_uses_head_until_a_branch_is_selected() {
    assert_eq!(reflog_reference(false, Some("main")), "HEAD");
    assert_eq!(reflog_reference(true, None), "HEAD");
    assert_eq!(reflog_reference(true, Some("main")), "main");
}

#[test]
fn a_recovery_branch_needs_a_name_and_starts_from_the_short_commit() {
    assert_eq!(recovery_branch_name("abcdef123456"), "recovery-abcdef1");
    assert!(!branch_name_ready("   "));
    assert!(branch_name_ready(" recovery-abcdef1 "));
    assert_eq!(
        locale::reflog_action("fetch"),
        locale::reflog_action("other")
    );
    assert_ne!(
        locale::reflog_action("cherry_pick"),
        locale::reflog_action("other")
    );
}
