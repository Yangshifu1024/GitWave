use super::{direct_launch, picker_enabled};
use gitwave_core::infrastructure::external_tools::DetectedTool;

fn tool(id: &str) -> DetectedTool {
    DetectedTool {
        id: id.to_owned(),
        name: id.to_owned(),
    }
}

#[test]
fn a_direct_launch_exists_only_for_a_detected_preference() {
    let choices = [tool("kitty"), tool("wezterm")];
    assert!(direct_launch(None, Some("kitty")).is_none());
    assert!(direct_launch(Some(&choices), None).is_none());
    assert!(direct_launch(Some(&choices), Some("ghostty")).is_none());
    assert_eq!(
        direct_launch(Some(&choices), Some("wezterm")).map(|tool| tool.id.as_str()),
        Some("wezterm")
    );
}

#[test]
fn the_picker_stays_disabled_without_a_repository_or_while_a_launch_is_open() {
    assert!(!picker_enabled(false, false));
    assert!(!picker_enabled(false, true));
    assert!(!picker_enabled(true, true));
    assert!(picker_enabled(true, false));
}
