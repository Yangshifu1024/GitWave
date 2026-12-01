use super::{
    SectionState, apply_listed_repos, linked_actions, same_checkout, title_label,
    usable_checkout_index,
};
use gitwave_core::domain::workspace::{RepoRef, RepoStatus};

fn repo(id: &str, path: &str, status: RepoStatus) -> RepoRef {
    RepoRef {
        id: id.to_owned(),
        workspace_id: "ws".to_owned(),
        path: path.to_owned(),
        nickname: None,
        settings_override: None,
        status,
        missing_since: None,
        added_at: 0,
    }
}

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

#[test]
fn a_removed_checkout_copies_the_missing_status_and_leaves_other_rows() {
    let mut open = vec![
        repo("main", "/repo", RepoStatus::Active),
        repo("linked", "/repo-wt", RepoStatus::Active),
        repo("gone", "/old", RepoStatus::Active),
    ];
    let listed = vec![
        repo("main", "/repo", RepoStatus::Active),
        repo("linked", "/repo-wt", RepoStatus::Missing),
    ];
    apply_listed_repos(&mut open, &listed);
    assert_eq!(open[0].status, RepoStatus::Active);
    assert_eq!(open[1].status, RepoStatus::Missing);
    assert_eq!(open[1].path, "/repo-wt");
    assert_eq!(open[2].status, RepoStatus::Active);
    assert_eq!(open[2].path, "/old");
}

#[test]
fn the_branch_suffix_is_one_span_after_the_name() {
    let (label, span) = title_label("(main)", None);
    assert_eq!(label, "(main)");
    assert!(span.is_none());
    let (label, span) = title_label("功能", Some(""));
    assert_eq!(label, "功能");
    assert!(span.is_none());
    let (label, span) = title_label("功能", Some("topic"));
    assert_eq!(label, "功能 · topic");
    let span = span.unwrap();
    assert_eq!(span.start, "功能".len());
    assert_eq!(&label[span.start..span.end], " · topic");
}
