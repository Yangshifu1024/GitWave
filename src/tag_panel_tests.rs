use super::{starts_collapsed, tag_highlighted, tag_selectable, tags_collapsible};

#[test]
fn a_tag_is_highlighted_only_when_history_has_that_commit() {
    assert!(tag_highlighted(Some("abc"), "abc"));
    assert!(!tag_highlighted(Some("abc"), "def"));
    assert!(!tag_highlighted(None, "abc"));
    assert!(!tag_highlighted(Some(""), ""));
    assert!(!tag_highlighted(Some("abc"), ""));
}

#[test]
fn the_section_collapses_until_a_successful_list_has_rows() {
    assert!(starts_collapsed());
    assert!(!tags_collapsible(false, false, 0));
    assert!(!tags_collapsible(true, false, 0));
    assert!(!tags_collapsible(true, true, 2));
    assert!(tags_collapsible(true, false, 1));
}

#[test]
fn a_tag_without_a_commit_cannot_be_opened() {
    assert!(tag_selectable("abc"));
    assert!(!tag_selectable(""));
}
