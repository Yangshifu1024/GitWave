use super::*;

fn patch_fixture(long_content: Option<String>) -> Vec<FileDiff> {
    let content = long_content.unwrap_or_else(|| "new".into());
    vec![FileDiff {
        path: "a.txt".into(),
        old_sha: None,
        new_sha: None,
        additions: 1,
        deletions: 1,
        hunks: vec![DiffHunk {
            old_start: 1,
            old_lines: 2,
            new_start: 1,
            new_lines: 2,
            lines: vec![
                DiffLine {
                    kind: DiffLineKind::Context,
                    content: "keep".into(),
                    old_line_no: Some(1),
                    new_line_no: Some(1),
                },
                DiffLine {
                    kind: DiffLineKind::Removed,
                    content: "old".into(),
                    old_line_no: Some(2),
                    new_line_no: None,
                },
                DiffLine {
                    kind: DiffLineKind::Added,
                    content,
                    old_line_no: None,
                    new_line_no: Some(2),
                },
            ],
        }],
        staged: None,
        untracked: None,
    }]
}

#[test]
fn diff_patch_renders_unified_lines() {
    let mut buf = String::new();
    append_diff_patch(&mut buf, &patch_fixture(None), 10_000);
    assert!(buf.contains("--- a/a.txt\n+++ b/a.txt\n"));
    assert!(buf.contains("@@ -1,2 +1,2 @@\n"));
    assert!(buf.contains("\n keep\n") && buf.contains("\n-old\n") && buf.contains("\n+new\n"));
    assert!(!buf.contains("truncated"));
}

#[test]
fn diff_patch_truncates_at_budget() {
    let mut buf = String::new();
    append_diff_patch(&mut buf, &patch_fixture(Some("x".repeat(500))), 40);
    assert!(buf.contains("[diff truncated due to size]"));
    assert!(buf.len() < 500, "budget must bound output: {}", buf.len());
}

#[test]
fn ai_patch_excludes_body_only_changes_using_both_full_blobs() {
    let path = std::env::temp_dir().join(format!(
        "gitwave-ai-key-blobs-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = git2::Repository::init(&path).unwrap();
    let key = repo
        .blob(
            b"-----BEGIN OPENSSH PRIVATE KEY-----\nveryShort\n-----END OPENSSH PRIVATE KEY-----\n",
        )
        .unwrap()
        .to_string();
    let plain = repo.blob(b"ordinary text\n").unwrap().to_string();
    for (old, new) in [
        (Some(key.clone()), Some(plain.clone())),
        (Some(plain.clone()), Some(key.clone())),
        (None, Some(key)),
        (
            Some("0000000000000000000000000000000000000001".into()),
            Some(plain.clone()),
        ),
    ] {
        let mut files = patch_fixture(Some("tiny".into()));
        files[0].old_sha = old;
        files[0].new_sha = new;
        assert!(ai_safe_diff_files(&repo, files).is_empty());
    }
    let mut ordinary = patch_fixture(None);
    ordinary[0].new_sha = Some(plain);
    assert_eq!(ai_safe_diff_files(&repo, ordinary).len(), 1);
    drop(repo);
    cleanup(&path);
}

// ── AI provider chain ──

use crate::domain::workspace::AiProviderConfig;

fn chain_settings(
    primary: Option<&str>,
    failover: Vec<AiProviderConfig>,
    offline: bool,
) -> WorkspaceSettings {
    WorkspaceSettings {
        ai_provider: primary.map(str::to_string),
        ai_failover: failover,
        ai_offline: offline,
        ..WorkspaceSettings::default()
    }
}

fn key_lookup_for(
    keys: &[(&str, Option<&str>)],
) -> impl Fn(&str) -> Result<Option<String>> + use<> {
    let keys: std::collections::HashMap<String, Option<String>> = keys
        .iter()
        .map(|(p, k)| (p.to_string(), k.map(str::to_string)))
        .collect();
    move |provider: &str| {
        keys.get(provider).cloned().ok_or_else(|| {
            AppError::unknown(
                codes::usecases::TEST_KEYCHAIN_UNAVAILABLE,
                "keychain unavailable",
            )
        })
    }
}

#[test]
fn failover_policy_only_walks_network_errors() {
    assert!(should_failover(&AppError::network(
        codes::usecases::TEST_NETWORK,
        "timeout",
    )));
    assert!(!should_failover(&AppError::protocol(
        codes::usecases::TEST_PROTOCOL,
        "bad prompt",
    )));
    assert!(!should_failover(&AppError::credential(
        codes::usecases::TEST_CREDENTIAL,
        "no key",
    )));
    assert!(!should_failover(&AppError::unknown(
        codes::usecases::TEST_UNKNOWN,
        "empty content",
    )));
}

#[test]
fn repo_rules_are_appended_only_when_present() {
    let base = "Base prompt.".to_string();
    assert_eq!(with_repo_rules(base.clone(), None), base);
    assert_eq!(with_repo_rules(base.clone(), Some("   ".into())), base);
    let with = with_repo_rules(base, Some("Keep subjects short.".into()));
    assert!(with.starts_with("Base prompt."));
    assert!(with.contains(".gitwave/AI.md"));
    assert!(with.contains("Keep subjects short."));
}

#[test]
fn split_pr_text_separates_title_and_body() {
    let (title, body) = split_pr_text("feat: add LFS support\n\nSummary.\n- item");
    assert_eq!(title, "feat: add LFS support");
    assert_eq!(body, "Summary.\n- item");
    let (title, body) = split_pr_text("  title only  ");
    assert_eq!(title, "title only");
    assert_eq!(body, "");
    let (title, body) = split_pr_text("\n\ntitle\n");
    assert_eq!(title, "title");
    assert_eq!(body, "");
}

#[test]
fn pr_user_prompt_lists_commits_and_diff() {
    let commits = vec![PrCommit {
        sha: "1234567890abcdef".into(),
        subject: "feat: a".into(),
        message_full: "feat: a\n\nbody".into(),
    }];
    let prompt = build_pr_user_prompt("feature/x", "origin/main", &commits, &patch_fixture(None));
    assert!(prompt.contains("Branch: feature/x"));
    assert!(prompt.contains("Base: origin/main"));
    assert!(prompt.contains("Commits (1):"));
    assert!(prompt.contains("- 1234567 feat: a"));
    assert!(
        prompt.contains("feat: a\n\nbody"),
        "style reference included"
    );
    assert!(prompt.contains("--- a/a.txt"), "diff patch included");
}

#[test]
fn explain_prompt_carries_message_files_and_patch() {
    let summary = DiffSummary {
        files: vec![],
        total_additions: 0,
        total_deletions: 0,
    };
    let prompt = build_explain_user_prompt("feat: a\n\nbody", &summary, &patch_fixture(None));
    assert!(prompt.starts_with("Commit message:\nfeat: a\n\nbody\n"));
    assert!(prompt.contains("Changed files:"));
    assert!(prompt.contains("(none)"));
    assert!(prompt.contains("--- a/a.txt"));
}

#[test]
fn palette_intent_parses_tolerantly() {
    let intent = parse_palette_intent(
        "```json\n{\"action\": \"create_branch\", \"params\": {\"name\": \"fix/auth\"}, \
         \"explanation\": \"create a branch\"}\n```",
    )
    .expect("fenced json");
    assert_eq!(intent.action, "create_branch");
    assert!(intent.requires_confirm);
    assert_eq!(intent.params["name"], "fix/auth");

    let intent =
        parse_palette_intent("Sure! {\"action\":\"locate_commit\",\"params\":{\"sha\":\"abc1234\"},\"explanation\":\"jump\"}")
            .expect("prose-wrapped json");
    assert!(!intent.requires_confirm);
    assert_eq!(intent.params["sha"], "abc1234");

    // Missing params object defaults to {} for param-less actions.
    let intent = parse_palette_intent("{\"action\":\"fetch_remotes\",\"explanation\":\"fetch\"}")
        .expect("no params");
    assert_eq!(intent.action, "fetch_remotes");
}

#[test]
fn palette_intent_rejects_non_whitelisted_and_malformed() {
    // P1: commit / push / merge / rebase are never palette-driven.
    for action in ["commit", "push", "merge", "rebase", "force_push"] {
        let raw = format!("{{\"action\":\"{action}\",\"params\":{{}},\"explanation\":\"x\"}}");
        let err = parse_palette_intent(&raw).expect_err(action);
        assert!(err.to_string().contains("unsupported action"), "{err}");
    }
    assert!(parse_palette_intent("no json here").is_err());
    assert!(parse_palette_intent("{\"action\":\"locate_commit\"}").is_err());
    let err =
        parse_palette_intent("{\"action\":\"explain_commit\",\"params\":{},\"explanation\":\"x\"}")
            .expect_err("missing sha");
    assert!(err.to_string().contains("missing \"sha\""), "{err}");
}

#[test]
fn ai_chain_preserves_explicit_models() {
    let settings = WorkspaceSettings {
        ai_provider: Some("anthropic".into()),
        ai_model: Some("claude-custom".into()),
        ..chain_settings(None, vec![], false)
    };
    let lookup = key_lookup_for(&[("anthropic", Some("k"))]);
    let chain = resolve_ai_chain(&settings, &lookup).expect("chain");
    assert_eq!(chain[0].model, "claude-custom");
}

#[test]
fn ai_chain_primary_without_key_is_a_hard_error() {
    let settings = chain_settings(Some("openai"), vec![], false);
    // openai is known to the keychain but has no stored key.
    let lookup = key_lookup_for(&[("openai", None)]);
    let err = resolve_ai_chain(&settings, &lookup).expect_err("no key");
    assert!(matches!(err, AppError::Credential { .. }), "got: {err:?}");
}

#[test]
fn ai_chain_requires_primary_provider() {
    let settings = chain_settings(None, vec![], false);
    let lookup = key_lookup_for(&[]);
    let err = resolve_ai_chain(&settings, &lookup).expect_err("no provider");
    assert!(
        err.to_string().contains("AI provider not configured"),
        "got: {err}"
    );
}

#[test]
fn ai_chain_offline_keeps_only_ollama() {
    let settings = chain_settings(
        Some("openai"),
        vec![AiProviderConfig {
            provider: "ollama".into(),
            model: None,
            base_url: None,
        }],
        true,
    );
    let lookup = key_lookup_for(&[("openai", Some("sk-test"))]);
    let chain = resolve_ai_chain(&settings, &lookup).expect("chain");
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].provider, "ollama");

    let cloud_only = chain_settings(Some("openai"), vec![], true);
    let err = resolve_ai_chain(&cloud_only, &lookup).expect_err("offline");
    assert!(err.to_string().contains("offline mode"), "got: {err}");
}

#[test]
fn ai_chain_offline_does_not_demand_cloud_key() {
    // Offline + cloud primary without a stored key must still reach the
    // Ollama fallback — the user disabled cloud calls on purpose.
    let settings = chain_settings(
        Some("openai"),
        vec![AiProviderConfig {
            provider: "ollama".into(),
            model: None,
            base_url: None,
        }],
        true,
    );
    let lookup = key_lookup_for(&[("openai", None)]);
    let chain = resolve_ai_chain(&settings, &lookup).expect("chain reaches ollama");
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].provider, "ollama");
}

#[test]
fn ai_chain_offline_skips_remote_primary_and_fallback() {
    let mut settings = chain_settings(
        Some("ollama"),
        vec![
            AiProviderConfig {
                provider: "ollama".into(),
                model: None,
                base_url: Some("https://remote.example".into()),
            },
            AiProviderConfig {
                provider: "ollama".into(),
                model: None,
                base_url: None,
            },
        ],
        true,
    );
    settings.ai_base_url = Some("http://192.168.1.20:11434".into());
    let lookup = key_lookup_for(&[]);
    let chain = resolve_ai_chain(&settings, &lookup).unwrap();
    assert_eq!(chain.len(), 1);
    assert!(chain[0].offline);
    assert!(chain[0].base_url.is_none());
    settings.ai_failover.pop();
    assert_eq!(
        resolve_ai_chain(&settings, &lookup).unwrap_err().code(),
        codes::usecases::AI_OFFLINE_MODE
    );
    settings.ai_offline = false;
    assert_eq!(resolve_ai_chain(&settings, &lookup).unwrap().len(), 2);
}

#[test]
fn ollama_probe_gate_allows_loopback_only() {
    assert!(ollama_probe_allowed(None));
    assert!(ollama_probe_allowed(Some("http://127.0.0.1:11434")));
    assert!(ollama_probe_allowed(Some("http://localhost:11434/v1")));
    assert!(ollama_probe_allowed(Some("http://[::1]:11434")));
    assert!(ollama_probe_allowed(Some("127.0.0.1:11434")));
    assert!(!ollama_probe_allowed(Some("http://192.168.1.10:11434")));
    assert!(!ollama_probe_allowed(Some("http://evil.com")));
    assert!(!ollama_probe_allowed(Some("not a url at all")));
    // Fragment/userinfo tricks must not smuggle a loopback label past
    // the real request host.
    assert!(!ollama_probe_allowed(Some("http://evil.com#@127.0.0.1")));
    assert!(!ollama_probe_allowed(Some("http://evil.com?x=127.0.0.1")));
    assert!(!ollama_probe_allowed(Some("http://user:pass@evil.com/")));
}

#[tokio::test]
async fn probe_ollama_rejects_non_loopback_at_use_case_entry() {
    let err = probe_ollama(Some("http://evil.com".to_string()))
        .await
        .expect_err("non-loopback probe must be rejected before any IO");
    assert_eq!(err.code(), codes::infra::UNSUPPORTED_PROVIDER);
}
