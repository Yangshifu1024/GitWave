use super::*;
use crate::application::branch_delete::prepare_history_network_remote_delete;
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
    let plan = prepare_history_network_remote_delete(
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
