use super::*;

#[test]
fn prepared_tags_keep_the_displayed_commit_and_explicit_repo() {
    use crate::application::tag_management::{create_prepared, delete_prepared, prepare_tags};

    let (path, repo) = build_linear_repo(2);
    let (other_path, other) = build_linear_repo(1);
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let tip = head.parent(0).unwrap().id();
    let tip_string = tip.to_string();
    let visible = "refs/tags/folder/old";
    let reused = "refs/tags/reused";
    let mut source = repo
        .reference("refs/heads/source", tip, false, "fixture")
        .unwrap();
    repo.reference_ensure_log(visible).unwrap();
    let old_oid =
        infra_create_tag(&repo, "folder/old", Some(&tip_string), Some("old note")).unwrap();
    infra_create_tag(&repo, "reused", None, None).unwrap();
    infra_create_tag(&repo, "packed-parent", None, None).unwrap();
    assert!(repo.reference_has_log(visible).unwrap());
    repo.refdb().unwrap().compress().unwrap();

    let (ctx, workspace) = workspace_fixture("Tags");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let alternate = add_fixture_repo(&ctx, &workspace, &other_path);
    let mut plan = prepare_tags(&ctx, &workspace.id, &selected.id, &tip_string).unwrap();
    assert_eq!(plan.tip(), tip);
    assert_eq!(plan.tags().len(), 1);
    assert_eq!(plan.tags()[0].name, "folder/old");
    assert_eq!(plan.tags()[0].annotation.as_deref(), Some("old note"));

    source.set_target(head.id(), "source moved").unwrap();
    set_active_repo(&ctx, workspace.id, Some(alternate.id)).unwrap();
    infra_create_tag(&repo, "introduced/child", None, None).unwrap();
    repo.refdb().unwrap().compress().unwrap();
    for conflict in ["packed-parent/child", "introduced"] {
        assert_eq!(
            create_prepared(&ctx, &plan, conflict, None)
                .unwrap_err()
                .code(),
            codes::git::GIT_ERROR
        );
        assert!(repo
            .find_reference(&format!("refs/tags/{conflict}"))
            .is_err());
    }
    assert_eq!(
        repo.refname_to_id("refs/tags/packed-parent").unwrap(),
        head.id()
    );
    assert_eq!(
        repo.refname_to_id("refs/tags/introduced/child").unwrap(),
        head.id()
    );
    assert_eq!(
        create_prepared(&ctx, &plan, "  reused  ", None).unwrap(),
        tip
    );
    assert_eq!(repo.refname_to_id(reused).unwrap(), tip);

    let annotation = "first release line\nsecond release line";
    let tag = create_prepared(&ctx, &plan, "release-notes", Some(annotation)).unwrap();
    assert_eq!(repo.refname_to_id("refs/tags/release-notes").unwrap(), tag);
    let tag = repo.find_tag(tag).unwrap();
    assert_eq!(tag.target_id(), tip);
    assert_eq!(tag.message().unwrap(), Some(annotation));
    assert_eq!(tag.tagger().unwrap().email().unwrap(), "test@local");

    assert_eq!(
        delete_prepared(&ctx, &mut plan, "reused")
            .unwrap_err()
            .code(),
        codes::git::TAG_CHANGED
    );
    delete_prepared(&ctx, &mut plan, "folder/old").unwrap();
    assert!(plan.tags().is_empty());
    assert!(!repo.reference_has_log(visible).unwrap());
    assert!(repo.find_reference(visible).is_err());
    assert!(repo
        .find_tag(git2::Oid::from_str(&old_oid).unwrap())
        .is_ok());
    create_prepared(&ctx, &plan, "folder//old", None).unwrap();
    assert_eq!(repo.refname_to_id(visible).unwrap(), tip);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
    assert_eq!(repo.refname_to_id("refs/heads/source").unwrap(), head.id());
    assert_eq!(other.tag_names(None).unwrap().len(), 0);
    drop((tag, head, source));
    drop((repo, other));
    let _ = fs::remove_dir_all(path);
    let _ = fs::remove_dir_all(other_path);
}

#[test]
fn prepared_tags_reject_changed_refs_and_preserve_external_reflogs() {
    use crate::application::tag_management::{create_prepared, delete_prepared, prepare_tags};
    use crate::infrastructure::git::worktree_guard::GitFileLock;

    let (path, repo) = build_linear_repo(2);
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let tip = head.parent(0).unwrap().id();
    let tip_string = tip.to_string();
    let mut source = repo
        .reference("refs/heads/source", tip, false, "fixture")
        .unwrap();
    let alias = "refs/tags/alias";
    let indirect = "refs/tags/indirect";
    let direct = "refs/tags/annotated";
    repo.reference_symbolic(alias, source.name().unwrap(), false, "fixture")
        .unwrap();
    repo.reference_symbolic(indirect, alias, false, "fixture")
        .unwrap();
    repo.reference_ensure_log(direct).unwrap();
    infra_create_tag(
        &repo,
        "annotated",
        Some(&tip_string),
        Some("original notes"),
    )
    .unwrap();
    let (ctx, workspace) = workspace_fixture("Stale tag dialog");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let mut plan = prepare_tags(&ctx, &workspace.id, &selected.id, &tip_string).unwrap();

    let target = repo.commondir().join("refs/tags/locked");
    let lock = GitFileLock::acquire(&target).unwrap();
    assert_eq!(
        create_prepared(&ctx, &plan, "locked", None)
            .unwrap_err()
            .code(),
        codes::git::GIT_ERROR
    );
    assert!(!target.exists());
    assert!(target.with_extension("lock").exists());
    drop(lock);

    let packed = repo.commondir().join("packed-refs");
    let packed_lock = GitFileLock::acquire(&packed).unwrap();
    assert_eq!(
        create_prepared(&ctx, &plan, "locked", None)
            .unwrap_err()
            .code(),
        codes::git::FS_ERROR
    );
    assert!(!target.exists());
    assert!(packed.with_extension("lock").exists());
    drop(packed_lock);

    let source_lock = GitFileLock::acquire(&repo.commondir().join("refs/heads/source")).unwrap();
    assert_eq!(
        delete_prepared(&ctx, &mut plan, "indirect")
            .unwrap_err()
            .code(),
        codes::git::GIT_ERROR
    );
    assert_eq!(repo.refname_to_id(indirect).unwrap(), tip);
    assert_eq!(repo.refname_to_id(alias).unwrap(), tip);
    drop(source_lock);

    repo.reference("refs/tags/appeared", tip, false, "external creation")
        .unwrap();
    assert_eq!(
        create_prepared(&ctx, &plan, "appeared", Some("unwanted"))
            .unwrap_err()
            .code(),
        codes::git::TAG_CHANGED
    );
    assert_eq!(repo.refname_to_id("refs/tags/appeared").unwrap(), tip);

    infra_create_tag(&repo, "annotated", Some(&tip_string), Some("new notes")).unwrap();
    let external_oid = repo.refname_to_id(direct).unwrap();
    let log = repo.commondir().join("logs").join(direct);
    let external_log = fs::read(&log).unwrap();
    for error in [
        delete_prepared(&ctx, &mut plan, "annotated").unwrap_err(),
        create_prepared(&ctx, &plan, "annotated", None).unwrap_err(),
    ] {
        assert_eq!(error.code(), codes::git::TAG_CHANGED);
    }
    assert_eq!(repo.refname_to_id(direct).unwrap(), external_oid);
    assert_eq!(fs::read(&log).unwrap(), external_log);

    source = source.set_target(head.id(), "external update").unwrap();
    assert_eq!(
        delete_prepared(&ctx, &mut plan, "alias")
            .unwrap_err()
            .code(),
        codes::git::TAG_CHANGED
    );
    assert_eq!(repo.refname_to_id(alias).unwrap(), head.id());
    source.set_target(tip, "restore fixture").unwrap();
    assert_eq!(create_prepared(&ctx, &plan, "indirect", None).unwrap(), tip);
    assert_eq!(repo.find_reference(indirect).unwrap().target(), Some(tip));
    delete_prepared(&ctx, &mut plan, "alias").unwrap();
    assert!(repo.find_reference(alias).is_err());
    assert_eq!(repo.refname_to_id(indirect).unwrap(), tip);
    assert_eq!(repo.refname_to_id("refs/heads/source").unwrap(), tip);
    drop((head, source));
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[cfg(unix)]
#[test]
fn prepared_tags_reject_a_same_path_repository_replacement() {
    use crate::application::tag_management::{create_prepared, delete_prepared, prepare_tags};
    let (path, repo) = build_linear_repo(1);
    let tip = repo.refname_to_id("HEAD").unwrap();
    let reference = "refs/tags/visible";
    repo.reference(reference, tip, false, "fixture").unwrap();
    let (ctx, workspace) = workspace_fixture("Tag repository replacement");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let mut plan = prepare_tags(&ctx, &workspace.id, &selected.id, &tip.to_string()).unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let replacement_path = fixture.path().join("replacement");
    let replacement = git2::Repository::clone(path.to_str().unwrap(), &replacement_path).unwrap();
    assert_eq!(replacement.refname_to_id(reference).unwrap(), tip);
    drop(replacement);
    let original_path = fixture.path().join("original");
    fs::rename(&path, &original_path).unwrap();
    fs::rename(&replacement_path, &path).unwrap();
    let actual = git2::Repository::open(&path).unwrap();
    for error in [
        delete_prepared(&ctx, &mut plan, "visible").unwrap_err(),
        create_prepared(&ctx, &plan, "new", None).unwrap_err(),
    ] {
        assert_eq!(error.code(), codes::git::TAG_CHANGED);
    }
    assert_eq!(actual.refname_to_id(reference).unwrap(), tip);
    assert!(actual.find_reference("refs/tags/new").is_err());
    let original = git2::Repository::open(original_path).unwrap();
    assert_eq!(original.refname_to_id(reference).unwrap(), tip);
    drop((original, actual, repo));
    let _ = fs::remove_dir_all(path);
}
