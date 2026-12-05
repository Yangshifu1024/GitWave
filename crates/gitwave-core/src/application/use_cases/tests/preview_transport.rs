use super::*;
use crate::application::use_cases::ai_preview::{preview, send_preview, AiTask};
use crate::domain::workspace::AiProviderConfig;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

// Recording the actual loopback HTTP bodies catches drift between preview,
// provider-specific serialization, same-provider retry, and chain failover.
async fn mock_ollama() -> (String, mpsc::UnboundedReceiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (seen, received) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut stream = BufReader::new(&mut socket);
            let mut length = None;
            let mut header = String::new();
            loop {
                header.clear();
                if stream.read_line(&mut header).await.unwrap() == 0 || header == "\r\n" {
                    break;
                }
                if let Some((name, value)) = header.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.expect("reqwest JSON has a content length")];
            stream.read_exact(&mut body).await.unwrap();
            let payload: Value = serde_json::from_slice(&body).unwrap();
            let (status, reply) = if payload["model"] == "retry" {
                ("503 Service Unavailable", "{}")
            } else {
                ("200 OK", r#"{"message":{"content":"local mock response"}}"#)
            };
            seen.send(payload).unwrap();
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (endpoint, received)
}

#[tokio::test]
async fn preview_shows_exact_retry_and_fallback_payloads_and_direct_send_uses_current_context() {
    let (endpoint, mut seen) = mock_ollama().await;
    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Preview".into()).unwrap();
    let (dir, _) = build_linear_repo(1);
    let repo_ref = add_local_repo(&ctx, ws.id.clone(), dir.to_string_lossy().into()).unwrap();
    set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

    let mut settings = ws.settings;
    settings.ai_offline = true;
    let mut providers = crate::application::ai_settings::GlobalAiSettings::default();
    providers.ai_provider = Some("ollama".into());
    providers.ai_model = Some("retry".into());
    providers.ai_base_url = Some(endpoint.clone());
    providers.ai_failover = vec![AiProviderConfig {
        provider: "ollama".into(),
        model: Some("ok".into()),
        base_url: Some(endpoint),
    }];
    let loaded = crate::application::ai_settings::get_global_settings(&ctx).unwrap();
    crate::application::ai_settings::save_global_settings(&ctx, &loaded, providers, None).unwrap();
    settings.prompt_templates.commit = Some("Ask team+git@example.org.".into());
    update_workspace_settings(&ctx, ws.id.clone(), settings.clone()).unwrap();
    let stage = |content: &str| {
        fs::write(dir.join("support.txt"), content).unwrap();
        stage_files(&ctx, &ws.id, None, vec!["support.txt".into()]).unwrap();
    };
    stage("Call (415) 555-2671\npassword=alice@example.org\n");
    let task = AiTask::CommitMessage { repo_id: None };
    let snapshot = preview(&ctx, &ws.id, &task, None, None).unwrap();
    assert!(
        seen.try_recv().is_err(),
        "local preview contacted a provider"
    );
    assert_eq!(snapshot.prompt.counts.secret_lines, 1);
    assert_eq!(snapshot.prompt.counts.emails, 1);
    assert_eq!(snapshot.prompt.counts.phones, 1);
    assert!(snapshot.prompt.system.contains("Ask [EMAIL]."));
    assert!(snapshot.prompt.user.contains("Call [PHONE]\n[REDACTED]"));
    let expected = json!([
        {"role": "system", "content": snapshot.prompt.system},
        {"role": "user", "content": snapshot.prompt.user},
    ]);

    stage("Updated contact new@example.org.\n");
    settings.prompt_templates.commit = Some("Updated admin@example.org.".into());
    update_workspace_settings(&ctx, ws.id.clone(), settings.clone()).unwrap();
    let sent = tokio::time::timeout(
        Duration::from_secs(10),
        send_preview(&ctx, &ws.id, &task, None, snapshot.id),
    )
    .await
    .expect("mock provider timed out");
    assert!(sent.is_ok(), "preview confirmation failed");
    for model in ["retry", "retry", "ok"] {
        let payload = seen.try_recv().expect("expected provider attempt");
        assert_eq!(payload["model"], model);
        assert_eq!(payload["messages"], expected);
    }
    assert!(send_preview(&ctx, &ws.id, &task, None, snapshot.id)
        .await
        .is_err());
    assert!(
        seen.try_recv().is_err(),
        "confirmation replay made a request"
    );

    let pending = preview(&ctx, &ws.id, &task, None, None).unwrap();
    let mut providers = crate::application::ai_settings::get_global_settings(&ctx).unwrap();
    providers.ai_model = Some("ok".into());
    let loaded = crate::application::ai_settings::get_global_settings(&ctx).unwrap();
    crate::application::ai_settings::save_global_settings(&ctx, &loaded, providers, None).unwrap();
    let error = send_preview(&ctx, &ws.id, &task, None, pending.id)
        .await
        .err()
        .unwrap();
    assert_eq!(error.code(), codes::usecases::AI_PREVIEW_EXPIRED);
    assert!(
        seen.try_recv().is_err(),
        "expired preview reached a provider"
    );
    let direct = generate_commit_message(&ctx, ws.id, None, None)
        .await
        .unwrap();
    assert_eq!(direct.text, "local mock response");
    let payload = seen.try_recv().expect("expected direct generation");
    assert!(payload["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("Updated [EMAIL]."));
    assert!(payload["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("+Updated contact [EMAIL]."));
    assert!(seen.try_recv().is_err());
    let second = create_workspace(&ctx, "Second workspace".into()).unwrap();
    let (second_dir, _) = build_linear_repo(1);
    let repo =
        add_local_repo(&ctx, second.id.clone(), second_dir.to_string_lossy().into()).unwrap();
    set_active_repo(&ctx, second.id.clone(), Some(repo.id)).unwrap();
    let mut settings = second.settings;
    settings.prompt_templates.commit = Some("Keep the second workspace's own wording.".into());
    update_workspace_settings(&ctx, second.id.clone(), settings).unwrap();
    fs::write(second_dir.join("support.txt"), "Second workspace file\n").unwrap();
    stage_files(&ctx, &second.id, None, vec!["support.txt".into()]).unwrap();
    generate_commit_message(&ctx, second.id, None, None)
        .await
        .unwrap();
    let payload = seen
        .try_recv()
        .expect("second workspace used the shared provider");
    assert_eq!(payload["model"], "ok");
    assert!(payload["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("second workspace's own wording"));
    cleanup(&dir);
    cleanup(&second_dir);
}

#[test]
fn every_task_prepares_a_redacted_preview_without_configuring_a_provider() {
    use crate::infrastructure::git::test_helpers::build_conflicted_merge;

    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Preview".into()).unwrap();
    let (dir, repo, _) = build_conflicted_merge();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let base = head.parent_id(0).unwrap().to_string();
    let sha = head.id().to_string();
    drop(head);
    drop(repo);
    let repo_ref = add_local_repo(&ctx, ws.id.clone(), dir.to_string_lossy().into()).unwrap();
    set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();
    let rules = "Contact team+review@example.org.";
    fs::create_dir_all(dir.join(".gitwave")).unwrap();
    fs::write(dir.join(".gitwave/AI.md"), rules).unwrap();
    fs::write(dir.join("extra.txt"), "Updated info\n").unwrap();
    stage_files(&ctx, &ws.id, None, vec!["extra.txt".into()]).unwrap();
    let mut settings = ws.settings;
    settings.prompt_templates.health = Some(rules.into());
    settings.prompt_templates.reflog = Some(rules.into());
    update_workspace_settings(&ctx, ws.id.clone(), settings).unwrap();

    let tasks = [
        AiTask::CommitMessage { repo_id: None },
        AiTask::Pr {
            base: Some(base.clone()),
        },
        AiTask::Commit { sha: sha.clone() },
        AiTask::Conflict {
            path: "file0.txt".into(),
            repo_id: None,
        },
        AiTask::Palette {
            query: "Show branches".into(),
        },
        AiTask::Health,
        AiTask::Reflog {
            old_oid: base,
            new_oid: sha,
            action: "commit".into(),
            message: "Main edit".into(),
        },
    ];
    for task in tasks {
        let result = preview(&ctx, &ws.id, &task, None, None).unwrap();
        assert!(result.prompt.system.contains("Contact [EMAIL]."));
        assert!(!result.prompt.user.is_empty());
        assert_eq!(result.prompt.counts.emails, 1);
    }
    cleanup(&dir);
}

#[tokio::test]
async fn conflict_preview_and_explanation_use_the_explicit_workspace_repository() {
    use crate::infrastructure::git::test_helpers::build_conflicted_merge;

    let (endpoint, mut seen) = mock_ollama().await;
    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Conflict explanation".into()).unwrap();
    let (conflicted, _, _) = build_conflicted_merge();
    let (other, _) = build_linear_repo(1);
    let selected =
        add_local_repo(&ctx, ws.id.clone(), conflicted.to_string_lossy().into()).unwrap();
    let active = add_local_repo(&ctx, ws.id.clone(), other.to_string_lossy().into()).unwrap();
    set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();
    let mut settings = ws.settings;
    settings.ai_offline = true;
    let mut providers = crate::application::ai_settings::GlobalAiSettings::default();
    providers.ai_provider = Some("ollama".into());
    providers.ai_model = Some("ok".into());
    providers.ai_base_url = Some(endpoint);
    let loaded = crate::application::ai_settings::get_global_settings(&ctx).unwrap();
    crate::application::ai_settings::save_global_settings(&ctx, &loaded, providers, None).unwrap();
    update_workspace_settings(&ctx, ws.id.clone(), settings).unwrap();

    let path = "file0.txt".to_owned();
    let task = AiTask::Conflict {
        path: path.clone(),
        repo_id: Some(selected.id.clone()),
    };
    let original: AiTask = serde_json::from_value(json!({"kind":"conflict","path":path})).unwrap();
    let reviewed = preview(&ctx, &ws.id, &task, None, Some(&selected.id)).unwrap();
    let other_preview = preview(&ctx, &ws.id, &original, None, Some(&active.id)).unwrap();
    assert_ne!(reviewed.prompt.user, other_preview.prompt.user);
    assert!(explain_conflict(
        &ctx,
        ws.id.clone(),
        Some(active.id.clone()),
        path.clone(),
        None
    )
    .await
    .is_err());
    assert!(seen.try_recv().is_err());

    let invalid = preview(&ctx, &ws.id, &task, None, Some(&selected.id)).unwrap();
    assert!(send_preview(&ctx, &ws.id, &original, None, invalid.id)
        .await
        .is_err());
    assert!(seen.try_recv().is_err());

    send_preview(&ctx, &ws.id, &task, None, reviewed.id)
        .await
        .unwrap();
    let reviewed_payload = seen.try_recv().unwrap();
    assert_eq!(
        reviewed_payload["messages"][1]["content"],
        reviewed.prompt.user
    );
    explain_conflict(&ctx, ws.id.clone(), Some(selected.id.clone()), path, None)
        .await
        .unwrap();
    let direct_payload = seen.try_recv().unwrap();
    assert_eq!(direct_payload["messages"], reviewed_payload["messages"]);

    let relinked = preview(&ctx, &ws.id, &task, None, Some(&selected.id)).unwrap();
    let (replacement, _) = build_linear_repo(1);
    relink_repo(
        &ctx,
        ws.id.clone(),
        selected.id,
        replacement.to_string_lossy().into(),
    )
    .unwrap();
    let error = send_preview(&ctx, &ws.id, &task, None, relinked.id)
        .await
        .err()
        .unwrap();
    assert_eq!(error.code(), codes::usecases::AI_PREVIEW_EXPIRED);
    assert!(seen.try_recv().is_err());
    assert_eq!(
        get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
        Some(active.id)
    );
    cleanup(&conflicted);
    cleanup(&other);
    cleanup(&replacement);
}

#[tokio::test]
async fn changed_object_or_repository_and_discarded_handle_cannot_be_sent() {
    use crate::application::use_cases::ai_preview::discard;

    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Preview".into()).unwrap();
    let (first, repo) = build_linear_repo(1);
    let (second, _) = build_linear_repo(1);
    let a = add_local_repo(&ctx, ws.id.clone(), first.to_string_lossy().into()).unwrap();
    let b = add_local_repo(&ctx, ws.id.clone(), second.to_string_lossy().into()).unwrap();
    set_active_repo(&ctx, ws.id.clone(), Some(a.id)).unwrap();
    let task = AiTask::Palette {
        query: "show tags".into(),
    };
    let other = AiTask::Palette {
        query: "show branches".into(),
    };
    let prepared = || preview(&ctx, &ws.id, &task, None, None).unwrap().id;

    assert_eq!(
        preview(&ctx, &ws.id, &task, None, Some(&b.id))
            .err()
            .unwrap()
            .code(),
        codes::usecases::AI_PREVIEW_EXPIRED
    );
    let id = prepared();
    let err = send_preview(&ctx, &ws.id, &other, None, id)
        .await
        .err()
        .unwrap();
    assert_eq!(err.code(), codes::usecases::AI_PREVIEW_EXPIRED);
    let id = prepared();
    discard(&ctx, id);
    let err = send_preview(&ctx, &ws.id, &task, None, id)
        .await
        .err()
        .unwrap();
    assert_eq!(err.code(), codes::usecases::AI_PREVIEW_EXPIRED);
    fs::write(first.join("new.txt"), "staged content").unwrap();
    stage_files(&ctx, &ws.id, None, vec!["new.txt".into()]).unwrap();
    let message = AiTask::CommitMessage { repo_id: None };
    let id = preview(&ctx, &ws.id, &message, None, None).unwrap().id;
    repo.branch(
        "other",
        &repo.head().unwrap().peel_to_commit().unwrap(),
        false,
    )
    .unwrap();
    repo.set_head("refs/heads/other").unwrap();
    let err = send_preview(&ctx, &ws.id, &message, None, id)
        .await
        .err()
        .unwrap();
    assert_eq!(err.code(), codes::usecases::AI_PREVIEW_EXPIRED);
    drop(repo);
    let id = prepared();
    set_active_repo(&ctx, ws.id.clone(), Some(b.id)).unwrap();
    let err = send_preview(&ctx, &ws.id, &task, None, id)
        .await
        .err()
        .unwrap();
    assert_eq!(err.code(), codes::usecases::AI_PREVIEW_EXPIRED);
    cleanup(&first);
    cleanup(&second);
}
