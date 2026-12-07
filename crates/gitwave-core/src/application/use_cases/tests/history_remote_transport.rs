use super::*;
use crate::application::branch_delete::prepare_history_remote_delete;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const REMOTE_REF: &str = "refs/heads/candidate";
const TRACKING_REF: &str = "refs/remotes/origin/candidate";

async fn next_packet(socket: &mut TcpStream) -> Vec<u8> {
    let mut prefix = [0; 4];
    socket.read_exact(&mut prefix).await.unwrap();
    let length = usize::from_str_radix(std::str::from_utf8(&prefix).unwrap(), 16).unwrap();
    let mut packet = vec![0; length.saturating_sub(4)];
    socket.read_exact(&mut packet).await.unwrap();
    packet
}

fn packet(content: &str) -> String {
    format!("{:04x}{content}", content.len() + 4)
}

#[tokio::test]
async fn incomplete_push_report_keeps_the_local_tracking_ref() {
    let (path, repo, tip, _) = cherry_pick_fixture();
    let ctx = fresh_ctx();
    let workspace = create_workspace(&ctx, "History Git protocol delete".into()).unwrap();
    let selected =
        add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
    repo.reference(TRACKING_REF, tip, false, "fixture").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let push_url = format!("git://{}/selected.git", listener.local_addr().unwrap());
    repo.remote("origin", &push_url).unwrap();
    let plan = prepare_history_remote_delete(
        &ctx,
        &workspace.id,
        &selected.id,
        "origin/candidate",
        &tip.to_string(),
    )
    .unwrap();
    let server = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(5), async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            assert!(next_packet(&mut socket)
                .await
                .starts_with(b"git-receive-pack /selected.git\0"));
            let advertisement = format!(
                "{}0000",
                packet(&format!("{tip} {REMOTE_REF}\0report-status\n"))
            );
            socket.write_all(advertisement.as_bytes()).await.unwrap();
            let command = next_packet(&mut socket).await;
            let command = std::str::from_utf8(&command).unwrap();
            let (update, capabilities) = command.split_once('\0').unwrap();
            assert_eq!(
                update,
                format!("{tip} {} {REMOTE_REF}", git2::Oid::ZERO_SHA1)
            );
            assert!(capabilities
                .split_ascii_whitespace()
                .any(|cap| cap == "report-status"));
            assert!(next_packet(&mut socket).await.is_empty());
            let incomplete = format!(
                "{}{}",
                packet("unpack ok\n"),
                packet(&format!("ok {REMOTE_REF}\n"))
            );
            socket.write_all(incomplete.as_bytes()).await.unwrap();
        })
        .await
        .expect("loopback Git request timed out");
    });
    let worker_ctx = ctx.clone();
    let error = tokio::task::spawn_blocking(move || plan.execute(&worker_ctx, None, None))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), codes::git::DELETE_REMOTE_BRANCH_FAILED);
    assert!(
        error.to_string().contains("could not read report"),
        "{error}"
    );
    assert_eq!(repo.refname_to_id(TRACKING_REF).unwrap(), tip);
    server.await.unwrap();
    drop(repo);
    cleanup(&path);
}

#[tokio::test]
async fn smart_git_already_absent_remote_branch_succeeds_and_prunes_tracking_ref() {
    let (path, repo, tip, head) = cherry_pick_fixture();
    let ctx = fresh_ctx();
    let workspace = create_workspace(&ctx, "History Git protocol absent delete".into()).unwrap();
    let selected =
        add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
    repo.reference(TRACKING_REF, tip, false, "fixture").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let push_url = format!("git://{}/selected.git", listener.local_addr().unwrap());
    repo.remote("origin", &push_url).unwrap();
    let plan = prepare_history_remote_delete(
        &ctx,
        &workspace.id,
        &selected.id,
        "origin/candidate",
        &tip.to_string(),
    )
    .unwrap();
    let server = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(5), async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            assert!(next_packet(&mut socket)
                .await
                .starts_with(b"git-receive-pack /selected.git\0"));
            // Server only advertises refs/heads/main; refs/heads/candidate is absent.
            let advertisement = format!(
                "{}0000",
                packet(&format!("{head} refs/heads/main\0report-status\n"))
            );
            socket.write_all(advertisement.as_bytes()).await.unwrap();
            // Client must flush-disconnect cleanly in push_negotiation without sending a delete pack.
            assert!(next_packet(&mut socket).await.is_empty());
            let mut trailing = [0; 1];
            assert_eq!(socket.read(&mut trailing).await.unwrap(), 0);
        })
        .await
        .expect("loopback Git request timed out");
    });
    let worker_ctx = ctx.clone();
    tokio::task::spawn_blocking(move || plan.execute(&worker_ctx, None, None))
        .await
        .unwrap()
        .unwrap();
    assert!(repo.find_reference(TRACKING_REF).is_err());
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
    server.await.unwrap();
    drop(repo);
    cleanup(&path);
}

#[tokio::test]
async fn smart_git_force_with_lease_enforces_matching_stale_and_absent() {
    use crate::infrastructure::git::remote::{self, PushLease, PushRequest};

    let (path, repo, tip, head) = cherry_pick_fixture();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let push_url = format!("git://{}/selected.git", listener.local_addr().unwrap());
    repo.remote("origin", &push_url).unwrap();
    repo.reference("refs/remotes/origin/main", tip, true, "fixture")
        .unwrap();

    // Three stale/absent-conflict cases where push_negotiation must abort
    // cleanly without sending a pack, plus one matching case that sends an
    // update line and receives ok.
    let server = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(8), async move {
            // 1. Stale (remote advanced to `head`, client expects `tip`).
            {
                let (mut socket, _) = listener.accept().await.unwrap();
                assert!(next_packet(&mut socket)
                    .await
                    .starts_with(b"git-receive-pack /selected.git\0"));
                let adv = format!(
                    "{}0000",
                    packet(&format!("{head} refs/heads/main\0report-status\n"))
                );
                socket.write_all(adv.as_bytes()).await.unwrap();
                assert!(next_packet(&mut socket).await.is_empty());
            }
            // 2. Stale (remote branch deleted, client expects `tip`).
            {
                let (mut socket, _) = listener.accept().await.unwrap();
                assert!(next_packet(&mut socket)
                    .await
                    .starts_with(b"git-receive-pack /selected.git\0"));
                let adv = format!(
                    "{}0000",
                    packet(&format!("{head} refs/heads/other\0report-status\n"))
                );
                socket.write_all(adv.as_bytes()).await.unwrap();
                assert!(next_packet(&mut socket).await.is_empty());
            }
            // 3. No local tracking ref (MustNotExist), but remote already exists.
            {
                let (mut socket, _) = listener.accept().await.unwrap();
                assert!(next_packet(&mut socket)
                    .await
                    .starts_with(b"git-receive-pack /selected.git\0"));
                let adv = format!(
                    "{}0000",
                    packet(&format!("{tip} refs/heads/main\0report-status\n"))
                );
                socket.write_all(adv.as_bytes()).await.unwrap();
                assert!(next_packet(&mut socket).await.is_empty());
            }
            // 4. Matching lease: remote advertises `tip`, client expects `tip` -> sends update + pack.
            {
                let (mut socket, _) = listener.accept().await.unwrap();
                assert!(next_packet(&mut socket)
                    .await
                    .starts_with(b"git-receive-pack /selected.git\0"));
                let adv = format!(
                    "{}0000",
                    packet(&format!("{tip} refs/heads/main\0report-status\n"))
                );
                socket.write_all(adv.as_bytes()).await.unwrap();
                let update = next_packet(&mut socket).await;
                let update_str = std::str::from_utf8(&update).unwrap();
                assert!(
                    update_str.starts_with(&format!("{tip} {head} refs/heads/main")),
                    "unexpected update line: {update_str}"
                );
                assert!(next_packet(&mut socket).await.is_empty());
                let mut pack_header = [0u8; 4];
                socket.read_exact(&mut pack_header).await.unwrap();
                assert_eq!(&pack_header, b"PACK");
                let report = format!(
                    "{}{}0000",
                    packet("unpack ok\n"),
                    packet("ok refs/heads/main\n")
                );
                socket.write_all(report.as_bytes()).await.unwrap();
            }
        })
        .await
        .expect("smart git force-with-lease fixture timed out");
    });

    tokio::task::spawn_blocking(move || {
        // 1. Stale advanced
        let err = remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::Expected(tip)),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "smart-git-stale",
        )
        .unwrap_err();
        assert_eq!(err.code(), codes::git::PUSH_LEASE_STALE);

        // 2. Stale deleted
        let err = remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::Expected(tip)),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "smart-git-deleted",
        )
        .unwrap_err();
        assert_eq!(err.code(), codes::git::PUSH_LEASE_STALE);

        // 3. MustNotExist rejected when remote exists
        let err = remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::MustNotExist),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "smart-git-absent-exists",
        )
        .unwrap_err();
        assert_eq!(err.code(), codes::git::PUSH_LEASE_STALE);

        // 4. Matching lease succeeds
        remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::Expected(tip)),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "smart-git-match",
        )
        .unwrap();
        drop(repo);
    })
    .await
    .unwrap();

    server.await.unwrap();
    cleanup(&path);
}

#[cfg(unix)]
#[tokio::test]
async fn smart_http_force_with_lease_enforces_matching_stale_and_absent() {
    use crate::infrastructure::git::{
        remote::{self, PushLease, PushRequest},
        test_helpers,
    };
    use git2::Repository;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    use tokio::io::{AsyncBufReadExt, BufReader};

    let root = tempfile::tempdir().unwrap();
    let upstream = Repository::init_bare(root.path().join("selected.git")).unwrap();
    upstream.set_head("refs/heads/main").unwrap();
    let sig = git2::Signature::now("HTTP Lease", "http-lease@localhost").unwrap();
    let base_tree = upstream.treebuilder(None).unwrap().write().unwrap();
    let base = test_helpers::make_commit(&upstream, &sig, "base", base_tree, &[]);
    let initial_tip = test_helpers::make_commit(&upstream, &sig, "initial", base_tree, &[base]);
    upstream
        .reference("refs/heads/main", initial_tip, true, "init")
        .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let fixture_root = root.path().to_owned();
    let server = tokio::spawn(async move {
        let serve_one = |mut socket: TcpStream, root: std::path::PathBuf| async move {
            let mut input = BufReader::new(&mut socket);
            let mut request_line = String::new();
            if input.read_line(&mut request_line).await.unwrap_or(0) == 0 {
                return;
            }
            let mut parts = request_line.split_ascii_whitespace();
            let method = parts.next().unwrap().to_owned();
            let route = parts.next().unwrap();
            let (path, query) = route.split_once('?').unwrap_or((route, ""));
            let mut content_length = 0usize;
            let mut content_type = String::new();
            let mut chunked = false;
            loop {
                let mut line = String::new();
                if input.read_line(&mut line).await.unwrap_or(0) == 0 {
                    break;
                }
                let header = line.trim_end_matches(['\r', '\n']);
                if header.is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':') {
                    match name.to_ascii_lowercase().as_str() {
                        "content-length" => content_length = value.trim().parse().unwrap(),
                        "content-type" => content_type = value.trim().to_owned(),
                        "transfer-encoding" => {
                            chunked = value.trim().eq_ignore_ascii_case("chunked")
                        }
                        _ => {}
                    }
                }
            }
            let mut body = vec![0; content_length];
            if chunked {
                loop {
                    let mut size_line = String::new();
                    input.read_line(&mut size_line).await.unwrap();
                    let size = usize::from_str_radix(size_line.trim_end_matches(['\r', '\n']), 16)
                        .unwrap();
                    let start = body.len();
                    body.resize(start + size, 0);
                    input.read_exact(&mut body[start..]).await.unwrap();
                    let mut crlf = String::new();
                    input.read_line(&mut crlf).await.unwrap();
                    if size == 0 {
                        break;
                    }
                }
            } else if content_length > 0 {
                input.read_exact(&mut body).await.unwrap();
            }
            let mut backend = Command::new("git")
                .arg("http-backend")
                .env("GIT_PROJECT_ROOT", &root)
                .env("GIT_HTTP_EXPORT_ALL", "1")
                .env("PATH_INFO", path)
                .env("QUERY_STRING", query)
                .env("REQUEST_METHOD", &method)
                .env("CONTENT_TYPE", &content_type)
                .env("CONTENT_LENGTH", body.len().to_string())
                .env("REMOTE_USER", "fixture")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            backend.stdin.take().unwrap().write_all(&body).unwrap();
            let output = backend.wait_with_output().unwrap();
            assert!(output.status.success());
            let boundary = output
                .stdout
                .windows(4)
                .position(|bytes| bytes == b"\r\n\r\n")
                .unwrap();
            let (headers, resp_body) = output.stdout.split_at(boundary);
            let headers = format!("{}\r\n", std::str::from_utf8(headers).unwrap());
            let response = format!(
                "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                resp_body.len() - 4
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.write_all(&resp_body[4..]).await;
        };
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            let root = fixture_root.clone();
            tokio::spawn(serve_one(socket, root));
        }
    });

    let local = tempfile::tempdir().unwrap();
    let repo = Repository::init(local.path()).unwrap();
    repo.set_head("refs/heads/main").unwrap();
    repo.remote("origin", &format!("http://{addr}/selected.git"))
        .unwrap();
    repo.config()
        .unwrap()
        .set_str("remote.origin.proxy", "")
        .unwrap();

    let (rewritten_tip, second_rewrite, collab_tip) = tokio::task::spawn_blocking(move || {
        remote::fetch(
            &repo,
            "origin",
            remote::SyncOperation::Fetch,
            None,
            None,
            None,
            "http-lease-fetch",
        )
        .unwrap();
        let sig = git2::Signature::now("HTTP Lease", "http-lease@localhost").unwrap();
        let base_commit = repo.find_commit(base).unwrap();
        let tree1_id = test_helpers::write_and_stage(&repo, "file.txt", "rewrite 1\n");
        let tree1 = repo.find_tree(tree1_id).unwrap();
        let rewritten_tip = repo
            .commit(None, &sig, &sig, "rewrite 1", &tree1, &[&base_commit])
            .unwrap();
        repo.reference("refs/heads/main", rewritten_tip, true, "rewrite 1")
            .unwrap();

        // AC #2: matching lease succeeds over Smart HTTP.
        remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::Expected(initial_tip)),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "http-lease-match",
        )
        .unwrap();
        assert_eq!(
            upstream.refname_to_id("refs/heads/main").unwrap(),
            rewritten_tip
        );

        // AC #3: collaborator advances remote -> rejected with PUSH_LEASE_STALE.
        let collab_tree_id = upstream.treebuilder(None).unwrap().write().unwrap();
        let collab_tree = upstream.find_tree(collab_tree_id).unwrap();
        let rewritten_on_upstream = upstream.find_commit(rewritten_tip).unwrap();
        let collab_tip = upstream
            .commit(
                None,
                &sig,
                &sig,
                "collab",
                &collab_tree,
                &[&rewritten_on_upstream],
            )
            .unwrap();
        upstream
            .reference("refs/heads/main", collab_tip, true, "collab")
            .unwrap();
        let tree2_id = test_helpers::write_and_stage(&repo, "file.txt", "rewrite 2\n");
        let tree2 = repo.find_tree(tree2_id).unwrap();
        let second_rewrite = repo
            .commit(None, &sig, &sig, "rewrite 2", &tree2, &[&base_commit])
            .unwrap();
        repo.reference("refs/heads/main", second_rewrite, true, "rewrite 2")
            .unwrap();
        let err = remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::Expected(rewritten_tip)),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "http-lease-stale",
        )
        .unwrap_err();
        assert_eq!(err.code(), codes::git::PUSH_LEASE_STALE);
        assert_eq!(
            upstream.refname_to_id("refs/heads/main").unwrap(),
            collab_tip
        );

        // AC #4: MustNotExist creates when absent, rejects when present.
        let tip_commit = repo.find_commit(second_rewrite).unwrap();
        repo.branch("http-new", &tip_commit, false).unwrap();
        remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("http-new".into()),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "http-lease-absent-create",
        )
        .unwrap();
        assert_eq!(
            upstream.refname_to_id("refs/heads/http-new").unwrap(),
            second_rewrite
        );

        repo.branch("http-exists", &tip_commit, false).unwrap();
        upstream
            .reference("refs/heads/http-exists", collab_tip, true, "exists")
            .unwrap();
        let err = remote::push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("http-exists".into()),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "http-lease-absent-exists",
        )
        .unwrap_err();
        assert_eq!(err.code(), codes::git::PUSH_LEASE_STALE);
        assert_eq!(
            upstream.refname_to_id("refs/heads/http-exists").unwrap(),
            collab_tip
        );

        (rewritten_tip, second_rewrite, collab_tip)
    })
    .await
    .unwrap();

    assert_ne!(rewritten_tip, second_rewrite);
    assert_ne!(collab_tip, second_rewrite);
    server.abort();
}

#[cfg(target_os = "linux")]
mod http {
    use super::*;
    use crate::infrastructure::git::credentials::InlineAuth;
    use crate::infrastructure::git::{remote, test_helpers};
    use git2::Repository;
    use std::{
        io::Write,
        path::Path,
        process::{Command, Stdio},
    };
    use tokio::io::{AsyncBufReadExt, BufReader};

    const PROXY_TARGET: &str = "http://gitwave-proxy.invalid";

    #[derive(Clone, Copy)]
    enum Case {
        RewrittenPath,
        DiscoveryRedirect,
        PostRedirect,
        WrongCredentials,
        Stale,
        AlreadyAbsent,
        InvalidReport,
        Complete,
    }

    struct Request {
        socket: TcpStream,
        method: String,
        path: String,
        query: String,
        content_type: String,
        content_length: usize,
        authenticated: bool,
        proxied: bool,
        chunked: bool,
        body: Vec<u8>,
    }

    async fn request(listener: &TcpListener) -> Request {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut input = BufReader::new(&mut socket);
        let request_line = read_line(&mut input).await;
        let mut parts = request_line.split_ascii_whitespace();
        let method = parts.next().unwrap().to_owned();
        let route = parts.next().unwrap();
        let (route, proxied) = route
            .strip_prefix(PROXY_TARGET)
            .map_or((route, false), |route| (route, true));
        let (path, query) = route.split_once('?').unwrap_or((route, ""));
        let mut content_length = 0;
        let mut content_type = String::new();
        let mut authenticated = false;
        let mut chunked = false;
        loop {
            let header = read_line(&mut input).await;
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap();
            match name.to_ascii_lowercase().as_str() {
                "content-length" => content_length = value.trim().parse().unwrap(),
                "content-type" => content_type = value.trim().to_owned(),
                "authorization" => authenticated = value.trim() == "Basic Zml4dHVyZTpwYXNz",
                "transfer-encoding" => chunked = value.trim().eq_ignore_ascii_case("chunked"),
                _ => {}
            }
        }
        let mut body = vec![0; content_length];
        if chunked {
            assert_eq!(content_length, 0);
            loop {
                let size = usize::from_str_radix(&read_line(&mut input).await, 16).unwrap();
                let start = body.len();
                body.resize(start + size, 0);
                input.read_exact(&mut body[start..]).await.unwrap();
                assert!(read_line(&mut input).await.is_empty());
                if size == 0 {
                    break;
                }
            }
        } else {
            input.read_exact(&mut body).await.unwrap();
        }
        Request {
            socket,
            method,
            path: path.to_owned(),
            query: query.to_owned(),
            content_type,
            content_length: body.len(),
            authenticated,
            proxied,
            chunked,
            body,
        }
    }

    async fn read_line(input: &mut BufReader<&mut TcpStream>) -> String {
        let mut line = String::new();
        assert_ne!(input.read_line(&mut line).await.unwrap(), 0);
        line.trim_end_matches(['\r', '\n']).to_owned()
    }

    impl Request {
        async fn respond(mut self, status: &str, headers: &str, bytes: &[u8]) {
            let response = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len(),
            );
            self.socket.write_all(response.as_bytes()).await.unwrap();
            self.socket.write_all(bytes).await.unwrap();
        }

        async fn backend(self, root: &Path) {
            let mut backend = Command::new("git")
                .arg("http-backend")
                .env("GIT_PROJECT_ROOT", root)
                .env("GIT_HTTP_EXPORT_ALL", "1")
                .env("PATH_INFO", &self.path)
                .env("QUERY_STRING", &self.query)
                .env("REQUEST_METHOD", &self.method)
                .env("CONTENT_TYPE", &self.content_type)
                .env("CONTENT_LENGTH", self.content_length.to_string())
                .env("REMOTE_USER", "fixture")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            backend.stdin.take().unwrap().write_all(&self.body).unwrap();
            let output = backend.wait_with_output().unwrap();
            assert!(output.status.success());
            let boundary = output
                .stdout
                .windows(4)
                .position(|bytes| bytes == b"\r\n\r\n")
                .unwrap();
            let (headers, body) = output.stdout.split_at(boundary);
            assert!(!headers.starts_with(b"Status:"), "{headers:?}");
            let headers = format!("{}\r\n", std::str::from_utf8(headers).unwrap());
            self.respond("200 OK", &headers, &body[4..]).await;
        }
    }

    #[tokio::test]
    async fn smart_http_proxy_routes_fetch_and_push_bodies() {
        let root = tempfile::tempdir().unwrap();
        let upstream = Repository::init_bare(root.path().join("selected.git")).unwrap();
        upstream.set_head("refs/heads/main").unwrap();
        let signature = git2::Signature::now("Proxy fixture", "fixture@localhost").unwrap();
        let tree = upstream.treebuilder(None).unwrap().write().unwrap();
        let upstream_tip = test_helpers::make_commit(&upstream, &signature, "upstream", tree, &[]);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = tempfile::tempdir().unwrap();
        let repo = Repository::init(local.path()).unwrap();
        repo.set_head("refs/heads/main").unwrap();
        repo.remote("origin", &format!("{PROXY_TARGET}/selected.git"))
            .unwrap();
        repo.config()
            .unwrap()
            .set_str(
                "remote.origin.proxy",
                &format!("http://{}", listener.local_addr().unwrap()),
            )
            .unwrap();

        let fixture_root = root.path().to_owned();
        let server = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(8), async move {
                for (service, chunked) in [("git-upload-pack", false), ("git-receive-pack", true)] {
                    let get = request(&listener).await;
                    assert!(get.proxied);
                    assert_eq!(get.method, "GET");
                    assert_eq!(get.path, "/selected.git/info/refs");
                    assert_eq!(get.query, format!("service={service}"));
                    get.backend(&fixture_root).await;

                    let post = request(&listener).await;
                    assert!(post.proxied);
                    assert_eq!(post.method, "POST");
                    assert_eq!(post.path, format!("/selected.git/{service}"));
                    assert_eq!(post.chunked, chunked);
                    assert!(!post.body.is_empty());
                    post.backend(&fixture_root).await;
                }
            })
            .await
            .expect("Git proxy fixture timed out");
        });

        let pushed = tokio::task::spawn_blocking(move || {
            remote::fetch(
                &repo,
                "origin",
                remote::SyncOperation::Fetch,
                None,
                None,
                None,
                "proxy-fixture",
            )
            .unwrap();
            let tip = repo.refname_to_id("refs/remotes/origin/main").unwrap();
            assert_eq!(tip, upstream_tip);
            let tree = test_helpers::write_and_stage(&repo, "fixture.txt", "proxy round trip\n");
            let signature = git2::Signature::now("Proxy fixture", "fixture@localhost").unwrap();
            let commit = test_helpers::make_commit(&repo, &signature, "pushed", tree, &[tip]);
            remote::push_with_options(
                &repo,
                "origin",
                remote::PushRequest::default(),
                &None,
                None,
                None,
                "proxy-fixture",
            )
            .unwrap();
            commit
        })
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(upstream.refname_to_id("refs/heads/main").unwrap(), pushed);
    }

    #[tokio::test]
    async fn submodule_add_binds_supplied_credentials_and_does_not_follow_auth_redirects() {
        use crate::infrastructure::git::submodule::add_submodule;
        use std::sync::{atomic::AtomicBool, Arc};

        let root = tempfile::tempdir().unwrap();
        let upstream = Repository::init_bare(root.path().join("selected.git")).unwrap();
        upstream.set_head("refs/heads/main").unwrap();
        let signature = git2::Signature::now("Submodule fixture", "fixture@localhost").unwrap();
        let tree = upstream.treebuilder(None).unwrap().write().unwrap();
        let tip = test_helpers::make_commit(&upstream, &signature, "upstream", tree, &[]);

        let local = tempfile::tempdir().unwrap();
        let repo = Repository::init(local.path()).unwrap();
        test_helpers::write_and_stage(&repo, "kept.txt", "unrelated staged changes\n");
        repo.index().unwrap().write().unwrap();
        let index = repo.path().join("index");
        let config = repo.path().join("config");
        let modules = repo.workdir().unwrap().join(".gitmodules");
        let target = repo.workdir().unwrap().join("libs/child");
        std::fs::write(&modules, "# Existing comment\n").unwrap();
        let index_before = std::fs::read(&index).unwrap();
        let config_before = std::fs::read(&config).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let url = format!("{origin}/selected.git");
        let redirect_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other_origin = format!("http://{}", redirect_listener.local_addr().unwrap());
        let location =
            format!("Location: {other_origin}/selected.git/info/refs?service=git-upload-pack\r\n");
        let fixture_root = root.path().to_owned();
        let server = tokio::spawn(async move {
            loop {
                let request = request(&listener).await;
                if request.authenticated && request.path.starts_with("/redirect.git/") {
                    request.respond("302 Found", &location, b"").await;
                } else if request.authenticated {
                    request.backend(&fixture_root).await;
                } else {
                    request
                        .respond(
                            "401 Unauthorized",
                            "WWW-Authenticate: Basic realm=\"fixture\"\r\n",
                            b"",
                        )
                        .await;
                }
            }
        });
        let worker = tokio::task::spawn_blocking(move || {
            let credentials = InlineAuth::new("fixture".into(), "pass".into(), false);
            let wrong_origin = credentials.clone().for_remote_origin(other_origin);
            let error =
                add_submodule(&repo, &url, "libs/child", None, Some(&wrong_origin)).unwrap_err();
            assert_eq!(error.code(), codes::git::SUBMODULE_AUTH_FAILED, "{error:?}");
            let correct = credentials.for_remote_origin(origin.clone());
            let cancelled = add_submodule(
                &repo,
                &url,
                "libs/child",
                Some(Arc::new(AtomicBool::new(true))),
                Some(&correct),
            )
            .unwrap_err();
            assert_eq!(cancelled.code(), codes::git::SYNC_CANCELLED);
            assert_eq!(std::fs::read(&index).unwrap(), index_before);
            assert_eq!(std::fs::read(&config).unwrap(), config_before);
            assert_eq!(
                std::fs::read_to_string(&modules).unwrap(),
                "# Existing comment\n"
            );
            assert!(!target.exists());
            assert!(repo.find_submodule("libs/child").is_err());

            add_submodule(&repo, &url, "libs/child", None, Some(&correct)).unwrap();
            let entry = repo
                .index()
                .unwrap()
                .get_path(Path::new("libs/child"), 0)
                .unwrap();
            assert_eq!(entry.id, tip);
            assert_eq!(entry.mode, 0o160000);
            let redirected = add_submodule(
                &repo,
                &format!("{origin}/redirect.git"),
                "libs/redirected",
                None,
                Some(&correct),
            )
            .unwrap_err();
            assert_eq!(
                redirected.code(),
                codes::git::SUBMODULE_CLONE_FAILED,
                "{redirected:?}"
            );
            assert!(repo
                .index()
                .unwrap()
                .get_path(Path::new("libs/redirected"), 0)
                .is_none());
        });
        let result = tokio::time::timeout(Duration::from_secs(20), worker).await;
        server.abort();
        result.expect("submodule fixture timed out").unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), redirect_listener.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn history_smart_http_delete_binds_the_endpoint_and_checks_the_stock_server_result() {
        let (path, repo, tip, head) = cherry_pick_fixture();
        let root = tempfile::tempdir().unwrap();
        let remote_path = root.path().join("selected.git");
        let remote = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &remote_path)
            .unwrap();
        remote.reference(REMOTE_REF, tip, false, "fixture").unwrap();
        repo.reference(TRACKING_REF, tip, false, "fixture").unwrap();
        repo.remote("origin", "https://example.invalid/repository")
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "History HTTP protocol delete".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();

        for case in [
            Case::RewrittenPath,
            Case::DiscoveryRedirect,
            Case::PostRedirect,
            Case::WrongCredentials,
            Case::Stale,
            Case::AlreadyAbsent,
            Case::InvalidReport,
            Case::Complete,
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let repository_path = match case {
                Case::RewrittenPath => "/directory/%2e%2e/selected.git",
                Case::Complete => "/selected.git?ignored=legacy",
                _ => "/selected.git",
            };
            let url = format!("{origin}{repository_path}");
            if matches!(case, Case::Complete) {
                let mut config = repo.config().unwrap();
                config.set_str("http.proxy", "http://127.0.0.1:1").unwrap();
                config
                    .set_str(&format!("http.{origin}/selected.git.proxy"), "")
                    .unwrap();
            }
            repo.remote_set_pushurl("origin", Some(&url)).unwrap();
            let plan = prepare_history_remote_delete(
                &ctx,
                &workspace.id,
                &selected.id,
                "origin/candidate",
                &tip.to_string(),
            );
            if matches!(case, Case::Stale) {
                remote
                    .reference(REMOTE_REF, head, true, "new remote tip")
                    .unwrap();
            } else if matches!(case, Case::AlreadyAbsent) {
                remote.find_reference(REMOTE_REF).unwrap().delete().unwrap();
            }
            let fixture_root = root.path().to_owned();
            let server = tokio::spawn(async move {
                tokio::time::timeout(Duration::from_secs(5), async move {
                    let no_more_requests = || async {
                        assert!(tokio::time::timeout(
                            Duration::from_millis(250),
                            listener.accept()
                        )
                        .await
                        .is_err());
                    };
                    if matches!(case, Case::RewrittenPath) {
                        no_more_requests().await;
                        return;
                    }
                    let get = request(&listener).await;
                    assert_eq!(get.method, "GET");
                    assert_eq!(get.path, "/selected.git/info/refs");
                    assert_eq!(get.query, "service=git-receive-pack");
                    match case {
                        Case::DiscoveryRedirect => {
                            get.respond(
                                "302 Found",
                                "Location: /other.git/info/refs?service=git-receive-pack\r\n",
                                b"",
                            )
                            .await;
                            no_more_requests().await;
                            return;
                        }
                        Case::WrongCredentials => {
                            assert!(!get.authenticated);
                            get.respond(
                                "401 Unauthorized",
                                "WWW-Authenticate: Basic realm=\"fixture\"\r\n",
                                b"",
                            )
                            .await;
                            no_more_requests().await;
                            return;
                        }
                        _ => assert!(get.authenticated),
                    }
                    get.backend(&fixture_root).await;
                    if matches!(case, Case::Stale | Case::AlreadyAbsent) {
                        no_more_requests().await;
                        return;
                    }
                    let post = request(&listener).await;
                    assert_eq!(post.method, "POST");
                    assert_eq!(post.path, "/selected.git/git-receive-pack");
                    assert!(post.query.is_empty());
                    assert!(post.authenticated);
                    let command = std::str::from_utf8(&post.body[4..]).unwrap();
                    assert!(command
                        .starts_with(&format!("{tip} {} {REMOTE_REF}\0", git2::Oid::ZERO_SHA1)));
                    assert!(command.ends_with("0000"));
                    match case {
                        Case::PostRedirect => {
                            post.respond(
                                "307 Temporary Redirect",
                                "Location: /other.git/git-receive-pack\r\n",
                                b"",
                            )
                            .await;
                            no_more_requests().await;
                        }
                        Case::InvalidReport => {
                            let report = format!(
                                "{}{}+000",
                                packet("unpack ok\n"),
                                packet(&format!("ok {REMOTE_REF}\n"))
                            );
                            post.respond(
                                "200 OK",
                                "Content-Type: application/x-git-receive-pack-result\r\n",
                                report.as_bytes(),
                            )
                            .await;
                        }
                        _ => post.backend(&fixture_root).await,
                    }
                })
                .await
                .expect("HTTP Git fixture timed out");
            });
            let worker_ctx = ctx.clone();
            let password = if matches!(case, Case::WrongCredentials) {
                "wrong"
            } else {
                "pass"
            };
            let auth = InlineAuth::new("fixture".into(), password.into(), false)
                .for_remote_origin(origin.clone());
            let result = if matches!(case, Case::RewrittenPath) {
                assert!(plan.is_err());
                plan.map(|_| ())
            } else {
                let plan = plan.unwrap();
                tokio::task::spawn_blocking(move || plan.execute(&worker_ctx, None, Some(&auth)))
                    .await
                    .unwrap()
            };
            server.await.unwrap();
            match case {
                Case::Stale => {
                    assert_eq!(
                        result.unwrap_err().code(),
                        codes::git::DELETE_REMOTE_CHANGED
                    );
                    assert_eq!(remote.refname_to_id(REMOTE_REF).unwrap(), head);
                    remote
                        .reference(REMOTE_REF, tip, true, "restored remote")
                        .unwrap();
                }
                Case::AlreadyAbsent => {
                    result.unwrap();
                    assert!(remote.find_reference(REMOTE_REF).is_err());
                    assert!(repo.find_reference(TRACKING_REF).is_err());
                    remote
                        .reference(REMOTE_REF, tip, true, "restored remote")
                        .unwrap();
                    repo.reference(TRACKING_REF, tip, true, "restored tracking")
                        .unwrap();
                }
                Case::WrongCredentials => {
                    let AppError::Credential { code, params, .. } = result.unwrap_err() else {
                        panic!("expected an HTTP authentication challenge");
                    };
                    assert_eq!(code, codes::git::PUSH_AUTH_FAILED);
                    assert!(params.contains(&("credential_origin", origin)));
                    assert_eq!(remote.refname_to_id(REMOTE_REF).unwrap(), tip);
                }
                Case::Complete => {
                    result.unwrap();
                    assert!(remote.find_reference(REMOTE_REF).is_err());
                    assert!(repo.find_reference(TRACKING_REF).is_err());
                    break;
                }
                Case::RewrittenPath
                | Case::DiscoveryRedirect
                | Case::PostRedirect
                | Case::InvalidReport => {
                    assert_eq!(
                        result.unwrap_err().code(),
                        codes::git::DELETE_REMOTE_BRANCH_FAILED
                    );
                    assert_eq!(remote.refname_to_id(REMOTE_REF).unwrap(), tip);
                }
            }
            assert_eq!(repo.refname_to_id(TRACKING_REF).unwrap(), tip);
        }
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        drop((remote, repo));
        cleanup(&path);
    }
}
