use super::{SectionState, linked_actions, same_checkout, usable_checkout_index};
use gitwave_core::domain::workspace::RepoStatus;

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
fn switch_opens_a_later_usable_checkout_when_the_first_match_is_missing() {
    let repos = [
        (RepoStatus::Missing, "/missing-checkout"),
        (RepoStatus::Active, "/missing-checkout"),
        (RepoStatus::Active, "/other-checkout"),
    ];
    assert_eq!(usable_checkout_index(repos, "/missing-checkout"), Some(1));
    assert_eq!(
        usable_checkout_index(
            [(RepoStatus::Missing, "/missing-checkout")],
            "/missing-checkout"
        ),
        None
    );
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
