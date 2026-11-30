use super::{missing_binary_message, pattern_to_track};

#[test]
fn blank_patterns_are_rejected_and_surrounding_space_is_removed() {
    assert_eq!(pattern_to_track(""), None);
    assert_eq!(pattern_to_track(" \n\t"), None);
    assert_eq!(pattern_to_track("\u{feff}"), None);
    assert_eq!(pattern_to_track(" *.psd "), Some("*.psd".into()));
    assert_eq!(pattern_to_track("assets/**"), Some("assets/**".into()));
}

#[test]
fn missing_binary_message_names_the_command_and_the_install_site() {
    let message = missing_binary_message();
    assert!(message.contains("git lfs"));
    assert!(message.contains("https://git-lfs.com"));
}
