use super::{SAMPLE_PRE_COMMIT, sample_script, save_enabled};

#[test]
fn save_stays_disabled_until_the_script_changes_or_the_last_save_failed() {
    assert!(!save_enabled(false, false, true, false));
    assert!(!save_enabled(true, true, true, true));
    assert!(!save_enabled(true, false, false, false));
    assert!(save_enabled(true, false, true, false));
    assert!(save_enabled(true, false, false, true));
}

#[test]
fn sample_script_is_only_the_pre_commit_starter() {
    assert_eq!(sample_script("pre-commit"), Some(SAMPLE_PRE_COMMIT));
    assert!(SAMPLE_PRE_COMMIT.starts_with("#!/bin/sh\n"));
    assert!(SAMPLE_PRE_COMMIT.contains("exit 1"));
    assert_eq!(sample_script("commit-msg"), None);
}
