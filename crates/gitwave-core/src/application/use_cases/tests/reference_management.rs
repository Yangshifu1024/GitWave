use super::*;

#[test]
fn history_file_remote_delete_binds_the_badge_without_a_local_counterpart() {
    use crate::application::branch_delete::prepare_history_remote_delete;

    let (path, repo, expected, head) = cherry_pick_fixture();
    let destinations = tempfile::tempdir().unwrap();
    let remote = "team/fixture";
    let short = "candidate/topic";
    let selected_ref = format!("{remote}/{short}");
    let remote_ref = format!("refs/heads/{short}");
    let tracking = format!("refs/remotes/{selected_ref}");
    let clone_bare = |name: &str| {
        let directory = destinations.path().join(name);
        let bare = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &directory)
            .unwrap();
        bare.reference(&remote_ref, expected, false, "fixture")
            .unwrap();
        (bare, reqwest::Url::from_file_path(directory).unwrap())
    };
    let (fetch, fetch_url) = clone_bare("fetch.git");
    let (push, push_url) = clone_bare("push.git");
    repo.remote(remote, fetch_url.as_str()).unwrap();
    repo.remote_set_pushurl(remote, Some(push_url.as_str()))
        .unwrap();
    repo.reference(&tracking, expected, false, "fixture")
        .unwrap();
    assert!(repo.find_branch(short, git2::BranchType::Local).is_err());

    let (ctx, workspace) = workspace_fixture("History remote deletion");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = |oid: git2::Oid| {
        prepare_history_remote_delete(
            &ctx,
            &workspace.id,
            &selected.id,
            &selected_ref,
            &oid.to_string(),
        )
    };
    assert!(matches!(
        prepare(head),
        Err(error) if error.code() == codes::git::DELETE_REMOTE_CHANGED
    ));
    let plan = prepare(expected).unwrap();
    assert_eq!(plan.remote(), remote);
    let delete = || plan.execute(&ctx, None, None);
    let before_index = fs::read(repo.path().join("index")).unwrap();

    let mut held_tracking = repo.transaction().unwrap();
    held_tracking.lock_ref(&tracking).unwrap();
    assert!(delete().is_err());
    assert_eq!(push.refname_to_id(&remote_ref).unwrap(), expected);
    drop(held_tracking);
    repo.reference(&tracking, head, true, "changed local tracking reference")
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(push.refname_to_id(&remote_ref).unwrap(), expected);
    assert_eq!(repo.refname_to_id(&tracking).unwrap(), head);
    repo.reference(&tracking, expected, true, "fixture restored")
        .unwrap();

    push.reference(&remote_ref, head, true, "actor changed target")
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(push.refname_to_id(&remote_ref).unwrap(), head);
    assert_eq!(repo.refname_to_id(&tracking).unwrap(), expected);
    push.reference(&remote_ref, expected, true, "fixture restored")
        .unwrap();
    repo.remote_set_pushurl(remote, Some(fetch_url.as_str()))
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(fetch.refname_to_id(&remote_ref).unwrap(), expected);
    assert_eq!(push.refname_to_id(&remote_ref).unwrap(), expected);

    repo.remote_set_pushurl(remote, Some(push_url.as_str()))
        .unwrap();
    repo.reference(&remote_ref, head, false, "independent local branch")
        .unwrap();
    delete().unwrap();
    assert!(push.find_reference(&remote_ref).is_err());
    assert!(repo.find_reference(&tracking).is_err());
    assert_eq!(fetch.refname_to_id(&remote_ref).unwrap(), expected);
    assert_eq!(repo.refname_to_id(&remote_ref).unwrap(), head);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), before_index);
    assert!(repo.statuses(None).unwrap().is_empty());

    fetch.remote("loopback", fetch_url.as_str()).unwrap();
    fetch
        .reference(
            &format!("refs/remotes/loopback/{short}"),
            expected,
            false,
            "fixture",
        )
        .unwrap();
    let bare = add_local_repo(
        &ctx,
        workspace.id.clone(),
        fetch.path().to_string_lossy().into(),
    )
    .unwrap();
    assert!(matches!(
        prepare_history_remote_delete(
            &ctx, &workspace.id, &bare.id, &format!("loopback/{short}"), &expected.to_string(),
        ),
        Err(error) if error.code() == codes::git::DELETE_REMOTE_BRANCH_FAILED
    ));
    assert_eq!(fetch.refname_to_id(&remote_ref).unwrap(), expected);

    drop((push, fetch, repo));
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn history_file_remote_delete_prunes_tracking_ref_when_remote_branch_already_absent() {
    use crate::application::branch_delete::prepare_history_remote_delete;

    let (path, repo, expected, head) = cherry_pick_fixture();
    let destinations = tempfile::tempdir().unwrap();
    let bare_path = destinations.path().join("origin.git");
    let bare = git2::build::RepoBuilder::new()
        .bare(true)
        .clone(path.to_str().unwrap(), &bare_path)
        .unwrap();
    let bare_url = reqwest::Url::from_file_path(&bare_path).unwrap();
    repo.remote("origin", bare_url.as_str()).unwrap();
    let short = "cursor/absent-branch";
    let remote_ref = format!("refs/heads/{short}");
    let tracking = format!("refs/remotes/origin/{short}");
    repo.reference(&tracking, expected, false, "fixture")
        .unwrap();

    let (ctx, workspace) = workspace_fixture("Absent file remote deletion");
    let selected = add_fixture_repo(&ctx, &workspace, &path);

    // If the branch actually moved on the remote, deletion must still refuse.
    bare.reference(&remote_ref, head, true, "moved remote tip")
        .unwrap();
    let moved_plan = prepare_history_remote_delete(
        &ctx,
        &workspace.id,
        &selected.id,
        &format!("origin/{short}"),
        &expected.to_string(),
    )
    .unwrap();
    assert_eq!(
        moved_plan.execute(&ctx, None, None).unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(repo.refname_to_id(&tracking).unwrap(), expected);

    // Once the remote branch is absent, deleting it prunes the stale tracking ref.
    bare.find_reference(&remote_ref).unwrap().delete().unwrap();
    moved_plan.execute(&ctx, None, None).unwrap();
    assert!(repo.find_reference(&tracking).is_err());
    assert!(!repo
        .commondir()
        .join("refs/remotes/origin/cursor/absent-branch")
        .exists());
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);

    drop((bare, repo));
    fs::remove_dir_all(path).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn history_smart_remote_delete_checks_the_advertisement_and_server_result() {
    use crate::application::branch_delete::prepare_history_remote_delete;
    use std::{
        net::{TcpListener, TcpStream},
        os::unix::fs::PermissionsExt,
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };

    struct GitDaemon(Child);
    impl Drop for GitDaemon {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let (path, repo, expected, head) = cherry_pick_fixture();
    let destinations = tempfile::tempdir().unwrap();
    let remote_path = destinations.path().join("remote.git");
    let remote = git2::build::RepoBuilder::new()
        .bare(true)
        .clone(path.to_str().unwrap(), &remote_path)
        .unwrap();
    let reference = "refs/heads/candidate/topic";
    let tracking = "refs/remotes/team/fixture/candidate/topic";
    remote
        .reference(reference, expected, false, "fixture")
        .unwrap();
    repo.reference(reference, head, false, "independent local branch")
        .unwrap();
    repo.reference(tracking, expected, false, "fixture")
        .unwrap();

    let port = TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let exec_path = Command::new("git").arg("--exec-path").output().unwrap();
    assert!(exec_path.status.success(), "Git exec path unavailable");
    let exec_path = String::from_utf8(exec_path.stdout).unwrap();
    // Own the daemon process directly so killing it also closes the test log.
    let mut daemon = GitDaemon(
        Command::new(
            std::path::Path::new(exec_path.trim_end_matches(['\r', '\n'])).join("git-daemon"),
        )
        .args([
            "--listen=127.0.0.1",
            &format!("--port={port}"),
            "--export-all",
            "--enable=receive-pack",
        ])
        .arg(format!("--base-path={}", destinations.path().display()))
        .arg(destinations.path())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(daemon.0.try_wait().unwrap().is_none(), "Git daemon exited");
        assert!(Instant::now() < deadline, "Git daemon startup timed out");
        std::thread::sleep(Duration::from_millis(15));
    }

    repo.remote(
        "team/fixture",
        &format!("git://127.0.0.1:{port}/remote.git"),
    )
    .unwrap();
    let (ctx, workspace) = workspace_fixture("History smart remote deletion");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan = prepare_history_remote_delete(
        &ctx,
        &workspace.id,
        &selected.id,
        "team/fixture/candidate/topic",
        &expected.to_string(),
    )
    .unwrap();
    assert_eq!(plan.remote(), "team/fixture");
    let delete = || plan.execute(&ctx, None, None);
    let index = fs::read(repo.path().join("index")).unwrap();

    remote
        .reference(reference, head, true, "changed before advertisement")
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(remote.refname_to_id(reference).unwrap(), head);
    assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
    remote
        .reference(reference, expected, true, "fixture restored")
        .unwrap();

    let mut config = remote.config().unwrap();
    config.set_bool("receive.denyDeletes", true).unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_BRANCH_FAILED
    );
    assert_eq!(remote.refname_to_id(reference).unwrap(), expected);
    assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
    config.remove("receive.denyDeletes").unwrap();

    let hook = remote.path().join("hooks/pre-receive");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(
        &hook,
        format!("#!/bin/sh\ncat >/dev/null\ngit update-ref {reference} {head}\n"),
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_BRANCH_FAILED
    );
    assert_eq!(remote.refname_to_id(reference).unwrap(), head);
    assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
    fs::remove_file(hook).unwrap();
    remote
        .reference(reference, expected, true, "fixture restored")
        .unwrap();

    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    assert_eq!(
        plan.execute(&ctx, Some(cancel), None).unwrap_err().code(),
        codes::git::SYNC_CANCELLED
    );
    assert_eq!(remote.refname_to_id(reference).unwrap(), expected);
    delete().unwrap();
    assert!(remote.find_reference(reference).is_err());
    assert!(repo.find_reference(tracking).is_err());
    assert_eq!(repo.refname_to_id(reference).unwrap(), head);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    assert!(repo.statuses(None).unwrap().is_empty());

    remote
        .reference(reference, expected, false, "fixture restored")
        .unwrap();
    repo.reference(tracking, expected, false, "fixture restored")
        .unwrap();
    let linked_path = destinations.path().join("linked");
    let linked = repo.worktree("linked", &linked_path, None).unwrap();
    let linked_repo = git2::Repository::open(&linked_path).unwrap();
    let alias = "refs/heads/tracking-alias";
    repo.reference_symbolic(alias, tracking, false, "fixture")
        .unwrap();
    linked_repo
        .reference_symbolic("HEAD", alias, true, "fixture")
        .unwrap();
    delete().unwrap();
    assert!(remote.find_reference(reference).is_err());
    assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
    assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), expected);

    drop((daemon, linked_repo, linked, remote, repo));
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn sidebar_delete_prepares_file_and_network_counterparts_before_local_deletion() {
    use crate::application::branch_delete::{
        delete_prepared, prepare_branch_remote_deletions, prepare_delete,
    };

    let (path, repo, topic, head) = cherry_pick_fixture();
    let destination = tempfile::tempdir().unwrap();
    let directory = destination.path().join("publication.git");
    let file = git2::build::RepoBuilder::new()
        .bare(true)
        .clone(path.to_str().unwrap(), &directory)
        .unwrap();
    let branch = "candidate/topic";
    let reference = "refs/heads/candidate/topic";
    let published = "refs/remotes/file/candidate/topic";
    let tracking = "refs/remotes/team/lab/candidate/topic";
    let separate = "refs/remotes/team/lab/candidate/other";
    file.reference(reference, topic, false, "fixture").unwrap();
    repo.reference(reference, topic, false, "local branch")
        .unwrap();
    repo.remote("file", directory.to_str().unwrap()).unwrap();
    repo.remote("team/lab", "http://127.0.0.1:1/repository.git")
        .unwrap();
    repo.reference(published, topic, false, "file tracking")
        .unwrap();
    repo.reference(tracking, head, false, "network tracking")
        .unwrap();
    repo.reference(separate, topic, false, "other branch")
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Sidebar remote delete batches");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let local = prepare_delete(&ctx, &workspace.id, &selected.id, branch).unwrap();

    let complete = prepare_branch_remote_deletions(&ctx, &local).unwrap();
    assert!(complete.can_delete_all());
    let destinations: std::collections::HashSet<_> = complete
        .counterparts()
        .iter()
        .map(|plan| plan.remote())
        .collect();
    assert_eq!(
        destinations,
        std::collections::HashSet::from(["file", "team/lab"])
    );
    assert_eq!(repo.refname_to_id(reference).unwrap(), topic);
    assert_eq!(file.refname_to_id(reference).unwrap(), topic);
    let file_plan = complete
        .counterparts()
        .iter()
        .find(|plan| plan.remote() == "file")
        .unwrap();
    let network_plan = complete
        .counterparts()
        .iter()
        .find(|plan| plan.remote() == "team/lab")
        .unwrap();

    let only_file = |plans: crate::application::branch_delete::BranchRemoteDeletePlans| {
        assert!(!plans.can_delete_all());
        assert_eq!(
            plans
                .counterparts()
                .iter()
                .map(|plan| plan.remote())
                .collect::<Vec<_>>(),
            ["file"]
        );
    };
    repo.remote("team", "http://127.0.0.1:1/other.git").unwrap();
    // Both remote names can claim this tracking ref. It still counts as
    // an unavailable candidate for the selected local branch.
    only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());
    let mut config = repo.config().unwrap();
    config
        .set_str(
            "remote.team/lab.fetch",
            "+refs/heads/*:refs/remotes/isolated/*",
        )
        .unwrap();
    // With only "team" claiming the tracked ref it denotes a different
    // branch at that remote and must never be substituted.
    only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());
    config
        .set_str(
            "remote.team/lab.fetch",
            "+refs/heads/*:refs/remotes/team/lab/*",
        )
        .unwrap();
    config.remove("remote.team.fetch").unwrap();
    config.remove("remote.team.url").unwrap();

    repo.remote_set_url(
        "team/lab",
        "http://127.0.0.1:1/folder/%2e%2e/repository.git",
    )
    .unwrap();
    only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());
    repo.remote_set_url("team/lab", "file://missing.invalid/repository")
        .unwrap();
    only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());

    // Local deletion is published once. Remote steps retain independent
    // expected tracking OIDs and remain usable afterwards.
    delete_prepared(&ctx, &local).unwrap();
    assert!(repo.find_reference(reference).is_err());
    file_plan.execute(&ctx, None, None).unwrap();
    assert!(file.find_reference(reference).is_err());
    assert!(repo.find_reference(published).is_err());
    assert_eq!(
        network_plan.execute(&ctx, None, None).unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(repo.refname_to_id(tracking).unwrap(), head);
    assert_eq!(repo.refname_to_id(separate).unwrap(), topic);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
    assert!(repo.statuses(None).unwrap().is_empty());
    assert!(
        matches!(prepare_branch_remote_deletions(&ctx, &local), Err(error) if error.code() == codes::git::DELETE_CHANGED)
    );
    drop((file, repo));
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn prepared_remote_delete_uses_only_the_confirmed_push_destination_and_tip() {
    use crate::application::branch_delete::{
        delete_prepared_file_remote, prepare_delete, prepare_file_remote_deletions,
    };

    let (path, repo) = build_linear_repo(2);
    let current = repo.head().unwrap().peel_to_commit().unwrap();
    let expected = current.parent(0).unwrap();
    let branch = "candidate";
    let target = "refs/heads/candidate";
    let tracking = "refs/remotes/origin/candidate";
    repo.branch(branch, &expected, false).unwrap();
    repo.reference(tracking, expected.id(), false, "fixture")
        .unwrap();
    let repos = tempfile::tempdir().unwrap();
    let clone_bare = |name| {
        let path_to_clone = repos.path().join(name);
        let bare = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &path_to_clone)
            .unwrap();
        bare.reference(target, expected.id(), true, "fixture")
            .unwrap();
        let url = reqwest::Url::from_file_path(path_to_clone).unwrap();
        (bare, url)
    };
    let (fetch, fetch_url) = clone_bare("fetch remote.git");
    let (push, push_url) = clone_bare("push remote.git");
    repo.remote("origin", fetch_url.as_str()).unwrap();
    repo.remote_set_pushurl("origin", Some(push_url.as_str()))
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Remote deletion");
    let entry = add_fixture_repo(&ctx, &workspace, &path);
    let local = prepare_delete(&ctx, &workspace.id, &entry.id, branch).unwrap();
    let plan = prepare_file_remote_deletions(&ctx, &local).unwrap();
    assert_eq!(plan.counterparts().collect::<Vec<_>>(), ["origin"]);
    assert!(plan.can_delete_all());
    let delete = || delete_prepared_file_remote(&ctx, &plan, "origin", None);

    repo.remote("network", "https://example.invalid/repository")
        .unwrap();
    repo.reference(
        "refs/remotes/network/candidate",
        expected.id(),
        false,
        "fixture",
    )
    .unwrap();
    let mixed = prepare_file_remote_deletions(&ctx, &local).unwrap();
    assert_eq!(mixed.counterparts().collect::<Vec<_>>(), ["origin"]);
    assert!(!mixed.can_delete_all());
    repo.remote_delete("network").unwrap();
    repo.remote("team/file", fetch_url.as_str()).unwrap();
    repo.reference(
        "refs/remotes/team/file/candidate",
        expected.id(),
        false,
        "fixture",
    )
    .unwrap();
    let files = prepare_file_remote_deletions(&ctx, &local).unwrap();
    assert_eq!(
        files.counterparts().collect::<Vec<_>>(),
        ["origin", "team/file"]
    );
    assert!(files.can_delete_all());
    repo.remote_delete("team/file").unwrap();

    repo.remote_set_pushurl("origin", Some(path.to_str().unwrap()))
        .unwrap();
    let non_bare = prepare_file_remote_deletions(&ctx, &local).unwrap();
    assert_eq!(non_bare.counterparts().len(), 0);
    assert!(!non_bare.can_delete_all());

    repo.remote_set_pushurl("origin", Some(fetch_url.as_str()))
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(fetch.refname_to_id(target).unwrap(), expected.id());
    repo.remote_set_pushurl("origin", Some(push_url.as_str()))
        .unwrap();

    let mut config = repo.config().unwrap();
    config
        .set_multivar("remote.origin.pushurl", "a^", fetch_url.as_str())
        .unwrap();
    assert_eq!(
        prepare_file_remote_deletions(&ctx, &local)
            .unwrap()
            .counterparts()
            .len(),
        0
    );
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    config
        .remove_multivar("remote.origin.pushurl", ".*")
        .unwrap();
    repo.remote_set_pushurl("origin", Some(push_url.as_str()))
        .unwrap();

    config
        .set_str(
            "remote.origin.fetch",
            &format!("+refs/heads/release:{tracking}"),
        )
        .unwrap();
    assert_eq!(
        prepare_file_remote_deletions(&ctx, &local)
            .unwrap()
            .counterparts()
            .len(),
        0
    );
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(push.refname_to_id(target).unwrap(), expected.id());
    config
        .set_str("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
        .unwrap();

    push.reference(target, current.id(), true, "external move")
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_CHANGED
    );
    assert_eq!(push.refname_to_id(target).unwrap(), current.id());
    assert_eq!(repo.refname_to_id(tracking).unwrap(), expected.id());
    push.reference(target, expected.id(), true, "fixture")
        .unwrap();

    push.config()
        .unwrap()
        .set_bool("receive.denyDeletes", true)
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_BRANCH_FAILED
    );
    assert_eq!(push.refname_to_id(target).unwrap(), expected.id());
    push.config()
        .unwrap()
        .set_bool("receive.denyDeletes", false)
        .unwrap();
    push.config()
        .unwrap()
        .set_str("receive.procReceiveRefs", "d:refs/heads/candidate")
        .unwrap();
    assert_eq!(
        delete().unwrap_err().code(),
        codes::git::DELETE_REMOTE_BRANCH_FAILED
    );
    assert_eq!(push.refname_to_id(target).unwrap(), expected.id());
    push.config()
        .unwrap()
        .remove("receive.procReceiveRefs")
        .unwrap();

    #[cfg(unix)]
    {
        let push_path = push.path().to_path_buf();
        let original_path = repos.path().join("original push.git");
        fs::rename(&push_path, &original_path).unwrap();
        let replacement = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &push_path)
            .unwrap();
        replacement
            .reference(target, expected.id(), true, "fixture")
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(replacement.refname_to_id(target).unwrap(), expected.id());
        drop(replacement);
        fs::remove_dir_all(&push_path).unwrap();
        fs::rename(original_path, push_path).unwrap();
    }

    delete().unwrap();
    assert!(push.find_reference(target).is_err());
    assert!(repo.find_reference(tracking).is_err());
    assert_eq!(fetch.refname_to_id(target).unwrap(), expected.id());
    assert_eq!(repo.refname_to_id(target).unwrap(), expected.id());
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), current.id());
    drop((config, push, fetch, expected, current));
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_delete_is_scoped_to_its_repository_and_requires_the_original_ref() {
    use crate::application::branch_delete::{delete_prepared, prepare_delete};

    let (path, repo) = build_linear_repo(2);
    let (other_path, other) = build_linear_repo(1);
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let original = head.parent(0).unwrap();
    let mut branch = repo.branch("feature/local", &original, false).unwrap();
    let other_commit = other.head().unwrap().peel_to_commit().unwrap();
    other.branch("feature/local", &other_commit, false).unwrap();
    let reference = "refs/heads/feature/local";
    let log = repo.commondir().join("logs").join(reference);
    let (ctx, workspace) = workspace_fixture("Delete branch");
    let entry = add_fixture_repo(&ctx, &workspace, &path);
    let other_entry = add_fixture_repo(&ctx, &workspace, &other_path);
    let prepare = || prepare_delete(&ctx, &workspace.id, &entry.id, "feature/local").unwrap();
    let stale = prepare();
    branch
        .get_mut()
        .set_target(head.id(), "external move")
        .unwrap();
    let external_log = fs::read(&log).unwrap();
    assert_eq!(
        delete_prepared(&ctx, &stale).unwrap_err().code(),
        codes::git::DELETE_CHANGED
    );
    assert_eq!(fs::read(&log).unwrap(), external_log);

    #[cfg(unix)]
    {
        let replacement_root = tempfile::tempdir().unwrap();
        let replacement_path = replacement_root.path().join("replacement");
        let replacement =
            git2::Repository::clone(path.to_str().unwrap(), &replacement_path).unwrap();
        replacement
            .reference(reference, head.id(), true, "same tip")
            .unwrap();
        let original_path = replacement_root.path().join("original");
        let prepared = prepare();
        fs::rename(&path, &original_path).unwrap();
        fs::rename(&replacement_path, &path).unwrap();
        let unchanged_branch = git2::Repository::open(&path).unwrap();
        assert_eq!(
            delete_prepared(&ctx, &prepared).unwrap_err().code(),
            codes::git::DELETE_CHANGED
        );
        assert_eq!(
            unchanged_branch.refname_to_id(reference).unwrap(),
            head.id()
        );
        fs::rename(&path, &replacement_path).unwrap();
        fs::rename(original_path, &path).unwrap();
    }

    set_active_repo(&ctx, workspace.id.clone(), Some(other_entry.id)).unwrap();
    repo.refdb().unwrap().compress().unwrap();
    repo.config()
        .unwrap()
        .set_bool("branch.feature/local.rebase", true)
        .unwrap();
    let path_to_config = repo.commondir().join("config");
    let previous_config = fs::read(&path_to_config).unwrap();
    let previous_head = fs::read(repo.path().join("HEAD")).unwrap();
    delete_prepared(&ctx, &prepare()).unwrap();
    assert!(repo.find_reference(reference).is_err());
    assert!(!log.exists());
    assert_eq!(other.refname_to_id(reference).unwrap(), other_commit.id());
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
    assert_eq!(fs::read(repo.path().join("HEAD")).unwrap(), previous_head);
    assert_eq!(fs::read(path_to_config).unwrap(), previous_config);
    drop((branch, original, head, other_commit));
    drop((repo, other));
    let _ = fs::remove_dir_all(path);
    let _ = fs::remove_dir_all(other_path);
}

#[test]
fn prepared_delete_protects_main_and_linked_worktree_heads_and_registration() {
    use crate::application::branch_delete::{delete_prepared, prepare_delete};

    let (path, repo) = build_linear_repo(2);
    let main = repo.head().unwrap();
    let main_name = main.shorthand().unwrap();
    let commit = main.peel_to_commit().unwrap();
    repo.branch("occupied", &commit, false).unwrap();
    repo.branch("scratch", &commit, false).unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let linked_path = fixture.path().join("linked");
    crate::infrastructure::git::worktree::add_worktree(
        &repo,
        "linked",
        &linked_path,
        "occupied",
        false,
        None,
    )
    .unwrap();
    let linked = git2::Repository::open(linked_path).unwrap();
    let (ctx, workspace) = workspace_fixture("Worktree protection");
    let entry = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = |name| prepare_delete(&ctx, &workspace.id, &entry.id, name).unwrap();
    assert_eq!(
        delete_prepared(&ctx, &prepare(main_name))
            .unwrap_err()
            .code(),
        codes::git::DELETE_CHECKED_OUT_BRANCH
    );
    let occupied = prepare("occupied");
    let linked_index = fs::read(linked.path().join("index")).unwrap();
    assert_eq!(
        delete_prepared(&ctx, &occupied).unwrap_err().code(),
        codes::git::DELETE_IN_WORKTREE
    );
    repo.reference_symbolic("refs/heads/alias", "refs/heads/occupied", false, "fixture")
        .unwrap();
    fs::write(linked.path().join("HEAD"), b"ref: refs/heads/alias\n").unwrap();
    assert_eq!(
        delete_prepared(&ctx, &occupied).unwrap_err().code(),
        codes::git::DELETE_IN_WORKTREE
    );
    assert_eq!(linked.refname_to_id("HEAD").unwrap(), commit.id());
    assert_eq!(fs::read(linked.path().join("index")).unwrap(), linked_index);

    let linked_head = fs::read(linked.path().join("HEAD")).unwrap();
    fs::write(linked.path().join("HEAD"), format!("{}\n", commit.id())).unwrap();
    for gitdir in [linked.path(), repo.path()] {
        let previous_head = fs::read(gitdir.join("HEAD")).unwrap();
        fs::write(gitdir.join("HEAD"), format!("{}\n", commit.id())).unwrap();
        let metadata = [
            ("rebase-merge/head-name", "refs/heads/occupied\n".into()),
            ("rebase-apply/head-name", "refs/heads/occupied\n".into()),
            ("BISECT_START", "occupied\n".into()),
            (
                "rebase-merge/update-refs",
                format!(
                    "refs/heads/occupied\n{}\n{}\n",
                    commit.id(),
                    git2::Oid::ZERO_SHA1
                ),
            ),
        ];
        for (file, contents) in metadata {
            let path = gitdir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, contents).unwrap();
            assert_eq!(
                delete_prepared(&ctx, &occupied).unwrap_err().code(),
                codes::git::DELETE_IN_WORKTREE
            );
            assert_eq!(
                repo.refname_to_id("refs/heads/occupied").unwrap(),
                commit.id()
            );
            fs::remove_file(path).unwrap();
        }
        fs::write(gitdir.join("HEAD"), previous_head).unwrap();
    }

    fs::write(linked.path().join("HEAD"), linked_head).unwrap();

    let pending = repo.commondir().join("worktrees").join("pending");
    fs::create_dir(&pending).unwrap();
    fs::write(pending.join("locked"), b"initializing\n").unwrap();
    let scratch = prepare("scratch");
    assert_eq!(
        delete_prepared(&ctx, &scratch).unwrap_err().code(),
        codes::git::DELETE_WORKTREE_INITIALIZING
    );
    assert_eq!(
        repo.refname_to_id("refs/heads/scratch").unwrap(),
        commit.id()
    );
    assert!(!pending.join("HEAD.lock").exists());
    fs::remove_dir_all(pending).unwrap();
    delete_prepared(&ctx, &scratch).unwrap();
    assert!(repo.find_reference("refs/heads/scratch").is_err());
    assert_eq!(linked.refname_to_id("HEAD").unwrap(), commit.id());
    assert_eq!(
        repo.references_glob("refs/gitwave/delete/*")
            .unwrap()
            .count(),
        0
    );
    drop((linked, commit, main));
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_branch_creation_keeps_the_displayed_tip_and_repository() {
    use crate::application::branch_create::{create_prepared, prepare_create};

    let (path, repo) = build_linear_repo(2);
    let (other_path, other) = build_linear_repo(1);
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let shown = head.parent(0).unwrap();
    let mut source = repo.branch("source", &shown, false).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Create branch");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let other_entry = add_fixture_repo(&ctx, &workspace, &other_path);
    let index = fs::read(repo.path().join("index")).unwrap();
    let plan = prepare_create(&ctx, &workspace.id, &selected.id, &shown.id().to_string()).unwrap();
    source
        .get_mut()
        .set_target(head.id(), "source moved")
        .unwrap();
    set_active_repo(&ctx, workspace.id, Some(other_entry.id)).unwrap();
    create_prepared(&ctx, &plan, "feature/new").unwrap();

    assert_eq!(
        repo.refname_to_id("refs/heads/feature/new").unwrap(),
        shown.id()
    );
    let reflog = repo.reflog("refs/heads/feature/new").unwrap();
    assert_eq!(
        reflog.get(0).unwrap().message().unwrap(),
        Some(format!("branch: Created from {}", shown.id()).as_str())
    );
    assert_eq!(repo.refname_to_id("refs/heads/source").unwrap(), head.id());
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    assert!(other.find_reference("refs/heads/feature/new").is_err());

    let existing = repo.head().unwrap().shorthand().unwrap().to_owned();
    assert_eq!(
        create_prepared(&ctx, &plan, &existing).unwrap_err().code(),
        codes::git::GIT_ERROR
    );
    repo.reference_symbolic("refs/heads/alias", "refs/heads/source", false, "fixture")
        .unwrap();
    for duplicate in ["feature//new", "alias"] {
        assert_eq!(
            create_prepared(&ctx, &plan, duplicate).unwrap_err().code(),
            codes::git::GIT_ERROR
        );
    }
    assert_eq!(
        repo.find_reference("refs/heads/alias")
            .unwrap()
            .symbolic_target()
            .unwrap(),
        Some("refs/heads/source")
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
    drop((reflog, source, shown, head));
    drop((repo, other));
    let _ = fs::remove_dir_all(path);
    let _ = fs::remove_dir_all(other_path);
}

#[test]
fn prepared_branch_creation_refuses_a_relinked_repository() {
    use crate::application::branch_create::{create_prepared, prepare_create};

    let (path, repo) = build_linear_repo(1);
    let (replacement_path, replacement) = build_linear_repo(1);
    let (ctx, workspace) = workspace_fixture("Relink");
    let entry = add_fixture_repo(&ctx, &workspace, &path);
    let tip = repo.refname_to_id("HEAD").unwrap().to_string();
    let plan = prepare_create(&ctx, &workspace.id, &entry.id, &tip).unwrap();
    relink_repo(
        &ctx,
        workspace.id,
        entry.id,
        replacement_path.to_string_lossy().into(),
    )
    .unwrap();
    assert_eq!(
        create_prepared(&ctx, &plan, "feature/new")
            .unwrap_err()
            .code(),
        codes::git::CREATE_BRANCH_CHANGED
    );
    assert!(repo.find_reference("refs/heads/feature/new").is_err());
    assert!(replacement
        .find_reference("refs/heads/feature/new")
        .is_err());
    drop((repo, replacement));
    let _ = fs::remove_dir_all(path);
    let _ = fs::remove_dir_all(replacement_path);
}

#[test]
fn prepared_rename_preserves_head_tracking_and_reflog_in_its_repository() {
    use crate::application::branch_rename::{prepare_rename, rename_prepared};
    let (path, repo) = build_linear_repo(2);
    let (other_path, other) = build_linear_repo(1);
    let old = repo.head().unwrap().shorthand().unwrap().to_owned();
    let tip = repo.refname_to_id("HEAD").unwrap();
    let old_log = fs::read(repo.commondir().join("logs/refs/heads").join(&old)).unwrap();
    let other_head = fs::read(other.path().join("HEAD")).unwrap();
    let other_config = fs::read(other.commondir().join("config")).unwrap();
    let old_remote = format!("branch.{old}.remote");
    let old_merge = format!("branch.{old}.merge");
    repo.remote("origin", "file:///never-contacted").unwrap();
    repo.reference("refs/remotes/origin/main", tip, false, "fixture")
        .unwrap();
    let mut config = repo.config().unwrap();
    config.set_str(&old_remote, "origin").unwrap();
    config.set_str(&old_merge, "refs/heads/main").unwrap();
    let push = format!("branch.{old}.pushoption");
    config.set_multivar(&push, "a^", "first").unwrap();
    config.set_multivar(&push, "a^", "first").unwrap();
    config.set_multivar(&push, "a^", "second").unwrap();
    let (ctx, workspace) = workspace_fixture("Rename");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let unselected = add_fixture_repo(&ctx, &workspace, &other_path);
    let prepare = |name: &str| prepare_rename(&ctx, &workspace.id, &selected.id, name).unwrap();
    let request = prepare(&old);
    assert_eq!(request.local_name(), old);
    set_active_repo(&ctx, workspace.id.clone(), Some(unselected.id)).unwrap();
    rename_prepared(&ctx, &request, "topic").unwrap();
    let mut previous = "topic";
    for (name, packed) in [
        ("topic/child", true),
        ("topic", true),
        ("topic/loose", false),
        ("topic", false),
    ] {
        if packed {
            repo.refdb().unwrap().compress().unwrap();
            assert!(!repo.commondir().join("refs/heads").join(previous).is_file());
        }
        let request = prepare(previous);
        rename_prepared(&ctx, &request, name).unwrap();
        assert_eq!(repo.head().unwrap().shorthand().unwrap(), name);
        previous = name;
    }
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), tip);
    assert!(repo.find_reference(&format!("refs/heads/{old}")).is_err());
    assert!(repo.find_reference("refs/heads/topic/child").is_err());
    let log = fs::read(repo.commondir().join("logs/refs/heads/topic")).unwrap();
    assert!(log.starts_with(&old_log));
    assert_eq!(
        repo.find_branch("topic", git2::BranchType::Local)
            .unwrap()
            .upstream()
            .unwrap()
            .name()
            .unwrap(),
        "origin/main"
    );
    let read = git2::Repository::open(&path).unwrap();
    let settings = read.config().unwrap();
    let mut values = settings.multivar("branch.topic.pushoption", None).unwrap();
    let mut retained = Vec::new();
    while let Some(value) = values.next() {
        retained.push(value.unwrap().value().unwrap().to_owned());
    }
    assert_eq!(retained, ["first", "first", "second"]);
    assert!(settings.get_string(&old_merge).is_err());
    assert_eq!(fs::read(other.path().join("HEAD")).unwrap(), other_head);
    assert_eq!(
        fs::read(other.commondir().join("config")).unwrap(),
        other_config
    );
    assert_eq!(
        repo.references_glob("refs/gitwave/rename/*")
            .unwrap()
            .count(),
        0
    );
    drop(read);
    drop((repo, other));
    let _ = fs::remove_dir_all(path);
    let _ = fs::remove_dir_all(other_path);
}

#[test]
fn prepared_rename_refuses_git_locks_before_moving_refs() {
    use crate::application::branch_rename::{prepare_rename, rename_prepared};
    let (path, repo) = build_linear_repo(2);
    let old = repo.head().unwrap().shorthand().unwrap().to_owned();
    let tip = repo.refname_to_id("HEAD").unwrap();
    let old_ref = format!("refs/heads/{old}");
    let dest = "refs/heads/topic";
    repo.config()
        .unwrap()
        .set_str(&format!("branch.{old}.remote"), "origin")
        .unwrap();
    let config = repo.commondir().join("config");
    let original_config = fs::read(&config).unwrap();
    let saved_head = fs::read(repo.path().join("HEAD")).unwrap();
    let log = repo.commondir().join("logs").join(&old_ref);
    let saved_log = fs::read(&log).unwrap();
    let (ctx, workspace) = workspace_fixture("Rename with locks");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan = prepare_rename(&ctx, &workspace.id, &selected.id, &old).unwrap();
    assert_eq!(
        rename_prepared(&ctx, &plan, &old).unwrap_err().code(),
        codes::git::GIT_ERROR,
    );
    for file in [
        "config.lock",
        "index.lock",
        "HEAD.lock",
        "refs/heads/topic.lock",
    ] {
        let lock = repo.path().join(file);
        fs::write(&lock, b"external Git lock").unwrap();
        assert!(rename_prepared(&ctx, &plan, "topic").is_err());
        assert_eq!(fs::read(&lock).unwrap(), b"external Git lock");
        fs::remove_file(lock).unwrap();
        assert_eq!(repo.refname_to_id(&old_ref).unwrap(), tip);
        assert!(repo.find_reference(dest).is_err());
        assert_eq!(fs::read(&config).unwrap(), original_config);
        assert_eq!(fs::read(repo.path().join("HEAD")).unwrap(), saved_head);
        assert_eq!(fs::read(&log).unwrap(), saved_log);
    }
    let parent = repo.find_commit(tip).unwrap().parent_id(0).unwrap();
    repo.reference(&old_ref, parent, true, "moved while confirming")
        .unwrap();
    assert_eq!(
        rename_prepared(&ctx, &plan, "topic").unwrap_err().code(),
        codes::git::RENAME_CHANGED
    );
    assert_eq!(repo.refname_to_id(&old_ref).unwrap(), parent);
    assert_eq!(
        repo.references_glob("refs/gitwave/rename/*")
            .unwrap()
            .count(),
        0
    );
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn tracking_plan_targets_its_original_repository_and_remote_ref() {
    use crate::application::branch_tracking::{prepare_tracking, set_tracking};
    let (path, repo) = build_linear_repo(1);
    let (other_path, other) = build_linear_repo(1);
    let tip = repo.refname_to_id("HEAD").unwrap();
    let head = repo.head().unwrap().name().unwrap().to_owned();
    let other_config = fs::read(other.commondir().join("config")).unwrap();
    let commit = repo.find_commit(tip).unwrap();
    repo.branch("feature/topic", &commit, false).unwrap();
    // A local branch can have the same shorthand as the remote ref.
    repo.branch("mirror/review/topic", &commit, false).unwrap();
    repo.remote("origin", "file:///never-contacted").unwrap();
    repo.remote_with_fetch(
        "mirror",
        "file:///never-contacted",
        "+refs/heads/team/*:refs/remotes/mirror/review/*",
    )
    .unwrap();
    for name in ["origin/main", "mirror/review/topic"] {
        repo.reference(&format!("refs/remotes/{name}"), tip, false, "fixture")
            .unwrap();
    }
    repo.reference_symbolic(
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
        false,
        "fixture",
    )
    .unwrap();
    repo.config()
        .unwrap()
        .set_bool("branch.feature/topic.rebase", true)
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Tracking");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let unselected = add_fixture_repo(&ctx, &workspace, &other_path);
    let prepare = || prepare_tracking(&ctx, &workspace.id, &selected.id, "feature/topic").unwrap();
    let plan = prepare();
    assert_eq!(plan.local_name(), "feature/topic");
    assert_eq!(plan.current_upstream(), None);
    let remotes: Vec<_> = plan.remote_branches().collect();
    assert!(remotes.contains(&"origin/main"));
    assert!(remotes.contains(&"mirror/review/topic"));
    assert!(!remotes.contains(&"origin/HEAD"));
    set_active_repo(&ctx, workspace.id.clone(), Some(unselected.id)).unwrap();
    set_tracking(&ctx, &plan, Some("mirror/review/topic")).unwrap();
    assert_eq!(prepare().current_upstream(), Some("mirror/review/topic"));
    assert_eq!(
        repo.config()
            .unwrap()
            .get_string("branch.feature/topic.remote")
            .unwrap(),
        "mirror"
    );
    assert_eq!(
        repo.config()
            .unwrap()
            .get_string("branch.feature/topic.merge")
            .unwrap(),
        "refs/heads/team/topic"
    );
    assert_eq!(
        set_tracking(&ctx, &plan, None).unwrap_err().code(),
        codes::git::TRACKING_CHANGED
    );

    let plan = prepare();
    let config = repo.commondir().join("config");
    let bytes = fs::read(&config).unwrap();
    let lock = repo.commondir().join("config.lock");
    fs::write(&lock, "another Git writer").unwrap();
    assert_eq!(
        set_tracking(&ctx, &plan, None).unwrap_err().code(),
        codes::git::FS_ERROR
    );
    assert_eq!(fs::read(&config).unwrap(), bytes);
    assert_eq!(fs::read(&lock).unwrap(), b"another Git writer");
    fs::remove_file(lock).unwrap();
    set_tracking(&ctx, &plan, None).unwrap();
    assert_eq!(prepare().current_upstream(), None);
    let config = repo.config().unwrap();
    for key in ["branch.feature/topic.remote", "branch.feature/topic.merge"] {
        assert_eq!(
            config.get_entry(key).err().unwrap().code(),
            git2::ErrorCode::NotFound
        );
    }
    assert!(config.get_bool("branch.feature/topic.rebase").unwrap());
    assert_eq!(
        fs::read(other.commondir().join("config")).unwrap(),
        other_config
    );
    assert_eq!(repo.head().unwrap().name().unwrap(), head);
    assert_eq!(repo.refname_to_id("refs/heads/feature/topic").unwrap(), tip);
    drop(commit);
    drop((repo, other));
    let _ = fs::remove_dir_all(path);
    let _ = fs::remove_dir_all(other_path);
}

#[test]
fn tracking_keeps_unlisted_local_upstream_until_explicitly_cleared() {
    use crate::application::branch_tracking::{keep_tracking, prepare_tracking, set_tracking};

    let (path, repo) = build_linear_repo(1);
    let commit = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("base", &commit, false).unwrap();
    let mut topic = repo.branch("topic", &commit, false).unwrap();
    topic.set_upstream(Some("base")).unwrap();
    let (ctx, workspace) = workspace_fixture("Local tracking");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan = prepare_tracking(&ctx, &workspace.id, &selected.id, "topic").unwrap();
    assert_eq!(plan.current_upstream(), Some("base"));
    assert!(!plan.current_is_remote());
    assert_eq!(plan.remote_branches().len(), 0);
    let config = repo.commondir().join("config");
    let bytes = fs::read(&config).unwrap();
    keep_tracking(&ctx, &plan).unwrap();
    assert_eq!(fs::read(&config).unwrap(), bytes);
    set_tracking(&ctx, &plan, None).unwrap();
    assert!(topic.upstream().is_err());
    assert_eq!(
        keep_tracking(&ctx, &plan).unwrap_err().code(),
        codes::git::TRACKING_CHANGED
    );
    drop((topic, commit));
    drop(repo);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn tracking_plan_stops_if_either_ref_disappears_or_the_branch_moves() {
    use crate::application::branch_tracking::{prepare_tracking, set_tracking};
    let (path, repo) = build_linear_repo(2);
    let tip = repo.refname_to_id("HEAD").unwrap();
    let parent = repo.find_commit(tip).unwrap().parent_id(0).unwrap();
    let local = "refs/heads/feature/topic";
    let remote = "refs/remotes/origin/topic";
    repo.remote("origin", "file:///never-contacted").unwrap();
    repo.reference(local, tip, false, "fixture").unwrap();
    let mut initial = repo.reference(remote, tip, false, "fixture").unwrap();
    let (ctx, workspace) = workspace_fixture("Tracking changed");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || prepare_tracking(&ctx, &workspace.id, &selected.id, "feature/topic").unwrap();
    let config = repo.commondir().join("config");
    let bytes = fs::read(&config).unwrap();
    let old = prepare();
    initial.delete().unwrap();
    assert_eq!(
        set_tracking(&ctx, &old, Some("origin/topic"))
            .unwrap_err()
            .code(),
        codes::git::TRACKING_CHANGED
    );
    repo.reference(remote, tip, false, "fixture").unwrap();
    let old = prepare();
    repo.reference(local, parent, true, "move fixture").unwrap();
    assert_eq!(
        set_tracking(&ctx, &old, Some("origin/topic"))
            .unwrap_err()
            .code(),
        codes::git::TRACKING_CHANGED
    );
    assert_eq!(fs::read(&config).unwrap(), bytes);
    let old = prepare();
    repo.config()
        .unwrap()
        .set_str(
            "remote.origin.fetch",
            "+refs/heads/redirected/*:refs/remotes/origin/*",
        )
        .unwrap();
    let reconfigured = fs::read(&config).unwrap();
    assert_eq!(
        set_tracking(&ctx, &old, Some("origin/topic"))
            .unwrap_err()
            .code(),
        codes::git::TRACKING_CHANGED
    );
    assert_eq!(fs::read(&config).unwrap(), reconfigured);
    drop(initial);
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn tracking_plan_detects_nonlocal_settings_and_multiple_merge_values() {
    use crate::application::branch_tracking::{prepare_tracking, set_tracking};
    let (path, repo) = build_linear_repo(1);
    let tip = repo.refname_to_id("HEAD").unwrap();
    let current = repo.head().unwrap().shorthand().unwrap().to_owned();
    repo.remote("origin", "file:///never-contacted").unwrap();
    repo.reference("refs/heads/feature/topic", tip, false, "fixture")
        .unwrap();
    for name in ["topic", "other"] {
        repo.reference(
            &format!("refs/remotes/origin/{name}"),
            tip,
            false,
            "fixture",
        )
        .unwrap();
    }
    let (ctx, workspace) = workspace_fixture("Tracking from configuration");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || prepare_tracking(&ctx, &workspace.id, &selected.id, "feature/topic").unwrap();

    let config = repo.commondir().join("config");
    let original = fs::read_to_string(&config).unwrap();
    let tracking = "\n[branch \"feature/topic\"]\n\tremote = origin\n\tmerge = refs/heads/other\n";
    let inherited = repo.commondir().join("tracking-defaults");
    let worktree = repo.path().join("config.worktree");
    fs::write(&inherited, tracking).unwrap();
    fs::write(&worktree, tracking).unwrap();
    for (settings, upstream) in [
        (
            format!("{original}\n[includeIf \"onbranch:{current}\"]\n\tpath = tracking-defaults\n"),
            "origin/topic",
        ),
        (
            format!("{original}\n[extensions]\n\tworktreeConfig = true\n"),
            "origin/topic",
        ),
        (
            format!("{original}{tracking}\tmerge = refs/heads/topic\n"),
            "origin/topic",
        ),
    ] {
        fs::write(&config, &settings).unwrap();
        let before = prepare();
        for choice in [Some(upstream), None] {
            assert_eq!(
                set_tracking(&ctx, &before, choice).unwrap_err().code(),
                codes::git::TRACKING_CONFIG_CONFLICT,
                "settings={settings:?} choice={choice:?}",
            );
            assert_eq!(fs::read_to_string(&config).unwrap(), settings);
            assert_eq!(fs::read_to_string(&inherited).unwrap(), tracking);
            assert_eq!(fs::read_to_string(&worktree).unwrap(), tracking);
        }
    }
    #[cfg(unix)]
    {
        let settings = format!("{original}\n[extensions]\n\tworktreeConfig = true\n");
        fs::write(&config, &settings).unwrap();
        let physical = repo.path().join("worktree-config-target");
        fs::rename(&worktree, &physical).unwrap();
        fs::write(&physical, "[core]\n\tfilemode = true\n").unwrap();
        std::os::unix::fs::symlink(&physical, &worktree).unwrap();
        let before = prepare();
        let external_lock = repo.path().join("worktree-config-target.lock");
        fs::write(&external_lock, b"independent writer").unwrap();
        assert_eq!(
            set_tracking(&ctx, &before, Some("origin/topic"))
                .unwrap_err()
                .code(),
            codes::git::FS_ERROR,
        );
        assert_eq!(fs::read_to_string(&config).unwrap(), settings);
        assert_eq!(fs::read(&external_lock).unwrap(), b"independent writer");
        fs::remove_file(external_lock).unwrap();
        set_tracking(&ctx, &before, Some("origin/topic")).unwrap();
        assert_eq!(prepare().current_upstream(), Some("origin/topic"));
        fs::remove_file(&worktree).unwrap();
        std::os::unix::fs::symlink(&config, &worktree).unwrap();
        set_tracking(&ctx, &prepare(), None).unwrap();
        assert_eq!(prepare().current_upstream(), None);
        assert_eq!(fs::read_link(&worktree).unwrap(), config);
        assert_eq!(
            fs::read_to_string(physical).unwrap(),
            "[core]\n\tfilemode = true\n"
        );
    }
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn history_branch_deletion_rejects_moved_badges_and_keeps_their_commit() {
    use crate::application::branch_delete::{delete_prepared, prepare_delete_at_tip};

    let (path, repo, tip, base) = cherry_pick_fixture();
    let (ctx, workspace) = workspace_fixture("History branch deletion");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let reference = "refs/heads/pick-source";
    let prepare = || {
        prepare_delete_at_tip(
            &ctx,
            &workspace.id,
            &selected.id,
            "pick-source",
            &tip.to_string(),
        )
    };
    let direct_plan = prepare().unwrap();
    let index = fs::read(repo.path().join("index")).unwrap();
    repo.reference(reference, base, true, "fixture moved")
        .unwrap();
    assert_eq!(prepare().unwrap_err().code(), codes::git::DELETE_CHANGED);
    assert_eq!(
        delete_prepared(&ctx, &direct_plan).unwrap_err().code(),
        codes::git::DELETE_CHANGED
    );
    assert_eq!(repo.refname_to_id(reference).unwrap(), base);

    // Replacing the direct ref with a symbolic ref is stale even when the
    // replacement resolves to the same commit advertised in History.
    let alternative = "refs/heads/alternative";
    repo.reference(alternative, tip, false, "fixture").unwrap();
    repo.reference_symbolic(reference, alternative, true, "fixture alias")
        .unwrap();
    assert_eq!(prepare().unwrap_err().code(), codes::git::DELETE_CHANGED);
    assert_eq!(
        delete_prepared(&ctx, &direct_plan).unwrap_err().code(),
        codes::git::DELETE_CHANGED
    );
    assert_eq!(
        repo.find_reference(reference)
            .unwrap()
            .symbolic_target_bytes(),
        Some(alternative.as_bytes())
    );
    repo.reference(reference, tip, true, "fixture restored")
        .unwrap();
    let log = repo.commondir().join("logs").join(reference);
    assert!(log.is_file());
    delete_prepared(&ctx, &prepare().unwrap()).unwrap();
    assert_eq!(
        repo.find_reference(reference).err().unwrap().code(),
        git2::ErrorCode::NotFound
    );
    assert!(!log.exists());
    assert_eq!(repo.find_commit(tip).unwrap().id(), tip);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    assert!(repo.statuses(None).unwrap().is_empty());
    drop(repo);
    fs::remove_dir_all(path).unwrap();
}
