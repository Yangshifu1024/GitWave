use std::path::Path;

use super::{
    Inline, InlineForm, SshKey, SshKeyList, SshTestResult, begin_agent_start, can_remove,
    dismiss_inline_form, key_label, poll_should_stop,
};

#[test]
fn a_start_pending_during_the_uac_request_blocks_a_second_start() {
    let mut starting = false;
    assert!(!begin_agent_start(&mut starting, true));
    assert!(!starting);
    assert!(begin_agent_start(&mut starting, false));
    assert!(starting);
    assert!(!begin_agent_start(&mut starting, false));
    assert!(starting);
}

#[test]
fn agent_poll_stops_when_the_service_is_up_or_eight_tries_pass() {
    assert!(!poll_should_stop(false, 1));
    assert!(!poll_should_stop(false, 7));
    assert!(poll_should_stop(true, 1));
    assert!(poll_should_stop(false, 8));
}

#[test]
fn key_row_prefers_a_path_then_the_comment() {
    let key = SshKey {
        path: Path::new("~/.ssh/id_ed25519").into(),
        fingerprint: "SHA256:abc".into(),
        comment: "me@host".into(),
    };
    assert_eq!(key_label(&key), "~/.ssh/id_ed25519");
    let identity = SshKey {
        path: Path::new("").into(),
        fingerprint: "SHA256:abc".into(),
        comment: "me@host".into(),
    };
    assert_eq!(key_label(&identity), "me@host");
    let fingerprint_only = SshKey {
        path: Path::new("").into(),
        fingerprint: "SHA256:abc".into(),
        comment: String::new(),
    };
    assert_eq!(key_label(&fingerprint_only), "SHA256:abc");
    assert!(!can_remove(Path::new("")));
    assert!(can_remove(Path::new("~/.ssh/id_ed25519")));
}

#[test]
fn close_drops_a_refused_connection_without_adding_or_clearing_keys() {
    let keys = SshKeyList {
        agent_running: false,
        keys: vec![SshKey {
            path: Path::new("~/.ssh/id_ed25519").into(),
            fingerprint: "SHA256:abc".into(),
            comment: "replay".into(),
        }],
    };
    let mut open = InlineForm {
        inline: Inline::Test,
        action_error: None,
        test_result: Some(SshTestResult {
            host: "127.0.0.1".into(),
            user: "replay".into(),
            success: false,
            message: "ssh: connect to host 127.0.0.1 port 22: Connection refused".into(),
        }),
        keys: Some(keys.clone()),
    };
    // Close only rewrites the form. It has no ssh-add request.
    assert!(dismiss_inline_form(&mut open));
    assert_eq!(open.inline, Inline::None);
    assert!(open.test_result.is_none());
    assert!(open.action_error.is_none());
    assert_eq!(open.keys, Some(keys.clone()));

    let mut idle = InlineForm {
        inline: Inline::None,
        action_error: None,
        test_result: None,
        keys: Some(keys),
    };
    assert!(!dismiss_inline_form(&mut idle));
    assert_eq!(idle.inline, Inline::None);
    assert!(idle.keys.is_some());
}
