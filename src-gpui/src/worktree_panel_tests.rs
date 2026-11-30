use super::{SectionState, linked_actions, same_checkout};

#[test]
fn the_section_opens_for_a_second_worktree_and_resets_when_that_count_changes() {
    let mut section = SectionState::new();
    section.observe(1);
    assert!(!section.expanded());
    section.toggle();
    assert!(section.expanded());
    section.observe(1);
    assert!(section.expanded());
    section.observe(2);
    assert!(section.expanded());
    section.toggle();
    assert!(!section.expanded());
    section.observe(3);
    assert!(!section.expanded());
    section.observe(1);
    assert!(!section.expanded());
    section.observe(0);
    assert!(!section.expanded());
}

#[test]
fn only_a_linked_worktree_can_be_switched_or_removed() {
    assert!(!linked_actions(true));
    assert!(linked_actions(false));
}

#[test]
fn the_same_checkout_matches_after_canonicalizing_the_path() {
    let directory = tempfile::tempdir().unwrap();
    let absolute = directory.path().to_string_lossy().into_owned();
    let relative = directory
        .path()
        .join("..")
        .join(directory.path().file_name().unwrap())
        .to_string_lossy()
        .into_owned();
    assert!(same_checkout(&absolute, &relative));
    assert!(!same_checkout(&absolute, "/missing/gitwave-worktree"));
}
