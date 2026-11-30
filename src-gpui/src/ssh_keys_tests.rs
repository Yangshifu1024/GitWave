use std::path::Path;

use super::{SshKey, can_remove, key_label, poll_should_stop};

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
