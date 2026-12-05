//! Local prompt preparation and typed AI responses.

use super::ai_preview::{self, AiTask};
use super::ai_providers::AiGenerateOutcome;
use super::repositories::open_workspace_repo;
use super::AppContext;
use crate::domain::diff::{DiffLineKind, FileDiff};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::history::PrCommit;
use crate::domain::workspace::{RepoRef, WorkspaceSettings};
use crate::infrastructure::ai::{
    read_ai_rules as infra_read_ai_rules, with_reply_language, PreparedPrompt,
};
use crate::infrastructure::git::conflict::ConflictSides;
use crate::infrastructure::git::diff::{
    diff_commit_vs_parent as infra_diff_commit_vs_parent,
    diff_commit_vs_parent_files as infra_diff_commit_vs_parent_files,
    diff_index_to_head as infra_diff_index_to_head,
    diff_index_to_head_files as infra_diff_index_to_head_files, diff_paths as infra_diff_paths,
    DiffSummary,
};
use crate::infrastructure::git::health::collect_health as infra_collect_health;
use crate::infrastructure::git::history::{
    commit_details as infra_commit_details, commit_log as infra_commit_log,
    commit_recent_messages as infra_commit_recent_messages,
    commits_ahead_of as infra_commits_ahead_of, is_remote_head as infra_is_remote_head,
    resolve_ref_oid as infra_resolve_ref_oid,
};
use crate::infrastructure::git::tag::list_tags as infra_list_tags;
use gitwave_git::{backend as git2, git2_adapter::raw_git_error};

/// Generate a commit message suggestion from staged/workdir diff + recent commits.
/// Result is always returned for the user to edit — never auto-commits (P1).
pub async fn generate_commit_message(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: Option<String>,
    language: Option<String>,
) -> Result<AiGenerateOutcome> {
    let task = AiTask::CommitMessage { repo_id };
    ai_preview::direct(ctx, &workspace_id, &task, language).await
}

pub(super) fn prepare_commit_message(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let staged = infra_diff_index_to_head(repo)?;
    if staged.files.is_empty() {
        return Err(AppError::protocol(
            codes::usecases::COMMIT_NO_STAGED,
            "no staged changes — stage files before generating a commit message",
        ));
    }
    let recent = infra_commit_log(repo, 8, None)?;

    let mut user = String::new();
    user.push_str("Recent commits (newest first):\n");
    for c in &recent {
        user.push_str(&format!("- {}\n", c.message_summary));
    }
    // Full messages of the branch's last 3 commits so the model can mirror
    // the repo's actual style (language, body formatting).
    user.push_str("\nLast 3 commit messages on this branch (style reference):\n");
    for msg in infra_commit_recent_messages(repo, 3)? {
        user.push_str("---\n");
        user.push_str(&msg);
        user.push_str("\n---\n");
    }
    user.push_str("\nStaged changes:\n");
    append_diff_summary(&mut user, &staged);

    // The model must see WHAT changed, not just which files — file names
    // alone make it hallucinate plausible-sounding but wrong subjects (the
    // Aug 2026 "word wrap toggle" incident). Capped so huge diffs cannot
    // blow the context.
    let staged_files = ai_safe_diff_files(repo, infra_diff_index_to_head_files(repo)?);
    user.push_str("\nStaged diff (unified format, may be truncated):\n");
    append_diff_patch(&mut user, &staged_files, 12_000);

    let system = with_reply_language(
        with_repo_rules(
            settings.prompt_templates.commit.unwrap_or_else(|| {
                "You write concise git commit messages. Output ONLY the message text. \
                 Prefer conventional commits (type: summary). First line <= 72 chars. \
                 Base the message strictly on the provided staged diff — do not invent \
                 changes that are not visible in it. \
                 Do not wrap in markdown fences."
                    .into()
            }),
            repo.workdir().and_then(infra_read_ai_rules),
        ),
        language.as_deref(),
    );
    Ok(PreparedPrompt::new(&system, &user))
}

/// Append the repo's `.gitwave/AI.md` (when present) to a system prompt so
/// per-repo conventions ride along with every AI request.
pub(super) fn with_repo_rules(system: String, rules: Option<String>) -> String {
    match rules {
        Some(rules) if !rules.trim().is_empty() => format!(
            "{system}\n\nRepository AI rules (from .gitwave/AI.md — they refine the \
             guidance above for this repository):\n{rules}"
        ),
        _ => system,
    }
}

/// Report the active repo's per-repo AI rules content so the settings UI
/// can show whether rules are in effect. `None` when absent.
pub fn get_repo_ai_rules(ctx: &AppContext, workspace_id: &str) -> Result<Option<String>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    Ok(repo.workdir().and_then(infra_read_ai_rules))
}

fn append_diff_summary(buf: &mut String, diff: &DiffSummary) {
    if diff.files.is_empty() {
        buf.push_str("(none)\n");
        return;
    }
    for f in &diff.files {
        buf.push_str(&format!(
            "- {} (+{} -{})\n",
            f.path, f.additions, f.deletions
        ));
    }
}

/// Render the staged files as unified-diff text, stopping at `budget`
/// characters. Files without hunks (binary / mode-only) are skipped — the
/// summary section already lists them.
pub(super) fn append_diff_patch(buf: &mut String, files: &[FileDiff], budget: usize) {
    let mut written = 0usize;
    let mut truncated = false;
    'outer: for file in files {
        if file.hunks.is_empty() {
            continue;
        }
        if written + file.path.len() * 2 + 16 > budget {
            truncated = true;
            break;
        }
        buf.push_str(&format!("\n--- a/{}\n+++ b/{}\n", file.path, file.path));
        written += file.path.len() * 2 + 16;
        for hunk in &file.hunks {
            let header = format!(
                "@@ -{},{} +{},{} @@\n",
                hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
            );
            if written + header.len() > budget {
                truncated = true;
                break 'outer;
            }
            buf.push_str(&header);
            written += header.len();
            for line in &hunk.lines {
                let sign = match line.kind {
                    DiffLineKind::Added => '+',
                    DiffLineKind::Removed => '-',
                    DiffLineKind::Context => ' ',
                };
                if written + line.content.len() + 1 > budget {
                    truncated = true;
                    break 'outer;
                }
                buf.push(sign);
                buf.push_str(&line.content);
                buf.push('\n');
                written += line.content.len() + 1;
            }
        }
    }
    if truncated {
        buf.push_str("\n[diff truncated due to size]\n");
    }
}

/// Do not send any hunk from a file whose old OR new full blob contains
/// private-key material, even when the changed hunk omits its delimiters.
/// AI patches only come from committed/index blobs. An unreadable blob is
/// excluded conservatively rather than falling back to unverified hunks.
pub(super) fn ai_safe_diff_files(
    repo: &git2::Repository,
    mut files: Vec<FileDiff>,
) -> Vec<FileDiff> {
    files.retain(|file| {
        [&file.old_sha, &file.new_sha].iter().all(|sha| {
            sha.as_deref().is_none_or(|sha| {
                git2::Oid::from_str(sha)
                    .ok()
                    .and_then(|oid| repo.find_blob(oid).ok())
                    .is_some_and(|blob| {
                        !crate::infrastructure::ai::scrubber::contains_private_key(blob.content())
                    })
            })
        })
    });
    files
}

/// AI explains a conflict — never writes the resolution (P1).
pub async fn explain_conflict(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: Option<String>,
    path: String,
    language: Option<String>,
) -> Result<AiGenerateOutcome> {
    let task = AiTask::Conflict { path, repo_id };
    ai_preview::direct(ctx, &workspace_id, &task, language).await
}

pub(super) fn prepare_conflict(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    sides: ConflictSides,
    language: Option<String>,
) -> PreparedPrompt {
    let rules = repo.workdir().and_then(infra_read_ai_rules);
    let system = with_reply_language(
        with_repo_rules(
            settings.prompt_templates.conflict.unwrap_or_else(|| {
                "You explain git merge conflicts for a human developer. \
             Describe what each side intends and suggest a resolution approach. \
             Do NOT output a full rewritten file unless asked. \
             Clearly state this is advice only — the user must apply changes."
                    .into()
            }),
            rules,
        ),
        language.as_deref(),
    );
    let user = format!(
        "Conflict in `{}`\n\n=== BASE ===\n{}\n\n=== OURS ===\n{}\n\n=== THEIRS ===\n{}\n",
        sides.path,
        sides.base.as_deref().unwrap_or("(missing)"),
        sides.ours.as_deref().unwrap_or("(missing)"),
        sides.theirs.as_deref().unwrap_or("(missing)"),
    );
    PreparedPrompt::new(&system, &user)
}

// ─── AI PR description ──────────────────────────────────────────────────────

/// Generated PR title + markdown body, plus which provider served it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PrDescriptionOutcome {
    pub title: String,
    pub body: String,
    pub provider_used: String,
    pub used_fallback: bool,
}

pub const DEFAULT_PR_SYSTEM: &str =
    "You write pull request titles and descriptions for a human reviewer. \
The FIRST line of your output is the PR title: plain text, at most 72 characters, no prefix. \
After the title leave one blank line, then write the description in markdown: a short summary \
paragraph, bullet points for the notable changes, and a short 'Testing' section. \
Base everything strictly on the provided commits and diff — do not invent changes. \
Do not wrap the output in markdown fences.";

fn default_pr_base(repo: &git2::Repository) -> Result<String> {
    if let Some(base) = crate::infrastructure::git::branch::pr_base(repo) {
        return Ok(base);
    }
    Err(AppError::protocol(
        codes::usecases::PR_NO_BASE_BRANCH,
        "no base branch found (tried origin/main, origin/master, main, master) — \
         pick a base branch explicitly",
    ))
}

/// Split raw model output into title (first line) + markdown body.
pub(super) fn split_pr_text(text: &str) -> (String, String) {
    let text = text.trim();
    match text.split_once('\n') {
        Some((title, rest)) => (title.trim().to_string(), rest.trim().to_string()),
        None => (text.to_string(), String::new()),
    }
}

/// Assemble the user prompt: branch segment commits + combined diff.
pub(super) fn build_pr_user_prompt(
    branch: &str,
    base: &str,
    commits: &[PrCommit],
    files: &[FileDiff],
) -> String {
    let mut user = format!(
        "Branch: {branch}\nBase: {base}\n\nCommits ({}):\n",
        commits.len()
    );
    for c in commits {
        let short = &c.sha[..c.sha.len().min(7)];
        user.push_str(&format!("- {short} {}\n", c.subject));
    }
    user.push_str("\nFull commit messages of the branch (style reference):\n");
    for c in commits.iter().take(5) {
        user.push_str("---\n");
        user.push_str(&c.message_full);
        user.push_str("\n---\n");
    }
    user.push_str("\nCombined diff of the branch (unified format, may be truncated):\n");
    append_diff_patch(&mut user, files, 12_000);
    user
}

/// AI-generated PR description for the active branch vs `base` (default:
/// first existing of origin/main, origin/master, main, master). Never
/// creates a PR (P1) — output is copy-ready text for the user.
pub async fn generate_pr_description(
    ctx: &AppContext,
    workspace_id: String,
    base: Option<String>,
    language: Option<String>,
) -> Result<PrDescriptionOutcome> {
    let task = AiTask::Pr { base };
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, language).await?;
    Ok(pr_description(outcome))
}

pub(super) fn pr_description(outcome: AiGenerateOutcome) -> PrDescriptionOutcome {
    let (title, body) = split_pr_text(&outcome.text);
    PrDescriptionOutcome {
        title,
        body,
        provider_used: outcome.provider_used,
        used_fallback: outcome.used_fallback,
    }
}

pub(super) fn prepare_pr(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    base: Option<String>,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let (user, system) = {
        let head = match repo.head() {
            Ok(head) => head.peel_to_commit().map_err(raw_git_error)?,
            Err(e) if e.code() == git2::ErrorCode::UnbornBranch => {
                return Err(AppError::protocol(
                    codes::usecases::PR_NO_COMMITS_YET,
                    "repository has no commits yet — nothing to describe",
                ));
            }
            Err(e) => return Err(raw_git_error(e)),
        };
        let branch = repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().ok().map(str::to_string))
            .unwrap_or_else(|| "HEAD (detached)".to_string());

        let base_name = match base.filter(|b| !b.trim().is_empty()) {
            Some(b) => b,
            None => default_pr_base(repo)?,
        };
        let base_oid = infra_resolve_ref_oid(repo, &base_name)?;
        let merge_base = repo.merge_base(base_oid, head.id()).map_err(|_| {
            AppError::protocol_with(
                codes::usecases::PR_NO_COMMON_ANCESTOR,
                format!("no common ancestor between HEAD and {base_name}"),
                &[("base_name", base_name.clone())],
            )
        })?;
        let commits = infra_commits_ahead_of(repo, merge_base, head.id(), 30)?;
        if commits.is_empty() {
            return Err(AppError::protocol_with(
                codes::usecases::PR_NO_COMMITS_AHEAD,
                format!("no commits ahead of {base_name} — nothing to describe"),
                &[("base_name", base_name.clone())],
            ));
        }
        let files = ai_safe_diff_files(repo, infra_diff_paths(repo, merge_base, head.id())?);

        let user = build_pr_user_prompt(&branch, &base_name, &commits, &files);
        let system = with_reply_language(
            with_repo_rules(
                settings
                    .prompt_templates
                    .pr
                    .clone()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| DEFAULT_PR_SYSTEM.to_string()),
                repo.workdir().and_then(infra_read_ai_rules),
            ),
            language.as_deref(),
        );
        (user, system)
    };
    Ok(PreparedPrompt::new(&system, &user))
}

// ─── AI history explain ─────────────────────────────────────────────────────

pub const DEFAULT_EXPLAIN_SYSTEM: &str = "You explain git commits for a human developer. \
Describe what changed and why it likely matters: start from the commit message, then the diff. \
Keep it under 200 words, plain prose or short bullets. If the diff contradicts the message, \
say so. Base everything strictly on the provided data.";

/// Assemble the explain prompt: full message + changed-file summary + patch.
pub(super) fn build_explain_user_prompt(
    message_full: &str,
    summary: &DiffSummary,
    files: &[FileDiff],
) -> String {
    let mut user = format!("Commit message:\n{message_full}\n\nChanged files:\n");
    append_diff_summary(&mut user, summary);
    user.push_str("\nDiff (unified format, may be truncated):\n");
    append_diff_patch(&mut user, files, 12_000);
    user
}

/// AI explanation of a single commit — read-only advice, nothing is
/// applied to the repository (P1).
pub async fn explain_commit(
    ctx: &AppContext,
    workspace_id: String,
    sha: String,
    language: Option<String>,
) -> Result<AiGenerateOutcome> {
    let task = AiTask::Commit { sha };
    ai_preview::direct(ctx, &workspace_id, &task, language).await
}

pub(super) fn prepare_commit(
    repo: &git2::Repository,
    sha: String,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let (user, system) = {
        let oid = infra_resolve_ref_oid(repo, &sha)?;
        let details = infra_commit_details(repo, &sha)?;
        let summary = infra_diff_commit_vs_parent(repo, oid)?;
        let files = ai_safe_diff_files(repo, infra_diff_commit_vs_parent_files(repo, oid)?);
        let user = build_explain_user_prompt(&details.message_full, &summary, &files);
        let system = with_reply_language(
            with_repo_rules(
                DEFAULT_EXPLAIN_SYSTEM.to_string(),
                repo.workdir().and_then(infra_read_ai_rules),
            ),
            language.as_deref(),
        );
        (user, system)
    };
    Ok(PreparedPrompt::new(&system, &user))
}

// ─── AI command palette (Cmd+K) ─────────────────────────────────────────────

/// One AI-proposed palette action. Mutating actions carry
/// `requires_confirm = true` and the UI must not execute them without an
/// explicit user confirmation (P1). commit / push / merge / rebase are not
/// in the whitelist at all and are rejected server-side.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PaletteIntent {
    pub action: String,
    pub params: serde_json::Value,
    pub explanation: String,
    pub requires_confirm: bool,
}

/// Actions the palette may execute without further confirmation (read-only
/// navigation or dialogs).
pub const PALETTE_ACTIONS_IMMEDIATE: [&str; 3] = ["explain_commit", "locate_commit", "none"];
/// Actions that only run after the user confirms the intent card.
pub const PALETTE_ACTIONS_CONFIRM: [&str; 5] = [
    "create_branch",
    "checkout_branch",
    "create_tag",
    "stash_changes",
    "fetch_remotes",
];

pub const PALETTE_SYSTEM: &str = "You convert a user request into exactly ONE GitWave UI action. \
Respond with ONLY a JSON object, no prose, no markdown fences: \
{\"action\": \"...\", \"params\": {...}, \"explanation\": \"one short sentence\"}. \
Allowed actions and their params:
- explain_commit {\"sha\": string} — AI explains what a commit changed
- locate_commit {\"sha\": string} — scroll the history graph to a commit
- create_branch {\"name\": string, \"from\": string (optional sha or branch)}
- checkout_branch {\"name\": string}
- create_tag {\"name\": string, \"sha\": string (optional, defaults to current tip)}
- stash_changes {\"message\": string (optional)}
- fetch_remotes {}
- none {} — when nothing matches
Pick shas from the provided recent commits when possible. Mutating actions are shown to the \
user for confirmation first, so prefer the closest matching action over refusing. \
Never invent actions outside this list.";

fn strip_json_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    let Some(without_open) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    // Drop an optional language tag on the opening fence line.
    let body = without_open
        .split_once('\n')
        .map(|(_, rest)| rest)
        .unwrap_or(without_open);
    body.trim()
        .strip_suffix("```")
        .map(str::trim)
        .unwrap_or(body.trim())
}

/// Tolerant parse + whitelist validation of the model's JSON output.
/// Invalid shapes and non-whitelisted actions are hard errors — the palette
/// shows them as AI errors instead of executing anything.
pub(super) fn parse_palette_intent(raw: &str) -> Result<PaletteIntent> {
    let text = strip_json_fences(raw);
    let (start, end) = match (text.find('{'), text.rfind('}')) {
        (Some(s), Some(e)) if e > s => (s, e),
        _ => {
            return Err(AppError::protocol(
                codes::usecases::PALETTE_NO_JSON,
                "AI did not return a JSON action — try rephrasing the request",
            ));
        }
    };
    let value: serde_json::Value = serde_json::from_str(&text[start..=end]).map_err(|_| {
        AppError::protocol(
            codes::usecases::PALETTE_MALFORMED_JSON,
            "AI returned malformed JSON — try again",
        )
    })?;

    let action = value["action"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let explanation = value["explanation"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let params = if value["params"].is_object() {
        value["params"].clone()
    } else {
        serde_json::json!({})
    };

    let whitelisted = PALETTE_ACTIONS_IMMEDIATE.contains(&action.as_str())
        || PALETTE_ACTIONS_CONFIRM.contains(&action.as_str());
    if !whitelisted {
        let hinted = if action.is_empty() {
            "empty action".to_string()
        } else {
            format!("unsupported action: {action}")
        };
        return Err(AppError::protocol_with(
            codes::usecases::PALETTE_ACTION_FORBIDDEN,
            format!("{hinted} — commit, push, merge and rebase are never palette-driven (P1)"),
            &[("hinted", hinted)],
        ));
    }

    let require_str = |key: &str| -> Result<String> {
        params[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                AppError::protocol_with(
                    codes::usecases::PALETTE_PARAM_MISSING,
                    format!("AI action \"{action}\" is missing \"{key}\""),
                    &[("action", action.clone()), ("key", key.to_string())],
                )
            })
    };
    match action.as_str() {
        "explain_commit" | "locate_commit" => {
            require_str("sha")?;
        }
        "create_branch" | "checkout_branch" | "create_tag" => {
            require_str("name")?;
        }
        _ => {}
    }

    Ok(PaletteIntent {
        requires_confirm: PALETTE_ACTIONS_CONFIRM.contains(&action.as_str()),
        action,
        params,
        explanation,
    })
}

/// Repository context snapshot fed to the palette prompt: enough for the
/// model to resolve branch / tag / sha references, small enough to stay
/// cheap. Read-only assembly — no working-tree access.
#[derive(serde::Serialize)]
struct PaletteContext {
    current_branch: String,
    local_branches: Vec<String>,
    remote_branches: Vec<String>,
    tags: Vec<String>,
    repos: Vec<PaletteRepo>,
    recent_commits: Vec<PaletteCommit>,
}

#[derive(serde::Serialize)]
struct PaletteRepo {
    id: String,
    name: String,
}

#[derive(serde::Serialize)]
struct PaletteCommit {
    sha: String,
    subject: String,
}

/// Interpret a natural-language request as a whitelisted palette action.
/// The AI only *proposes* — execution (with confirmation for mutating
/// actions) stays in the frontend.
pub async fn ai_palette_intent(
    ctx: &AppContext,
    workspace_id: String,
    query: String,
) -> Result<PaletteIntent> {
    let task = AiTask::Palette { query };
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, None).await?;
    parse_palette_intent(&outcome.text)
}

pub(super) fn prepare_palette(
    repo: &git2::Repository,
    repos: Vec<RepoRef>,
    query: String,
) -> Result<PreparedPrompt> {
    if query.trim().is_empty() {
        return Err(AppError::protocol(
            codes::usecases::PALETTE_EMPTY_REQUEST,
            "empty palette request",
        ));
    }

    let repos = repos
        .into_iter()
        .map(|r| PaletteRepo {
            id: r.id,
            name: r.nickname.unwrap_or(r.path),
        })
        .collect();
    let tags = infra_list_tags(repo)?
        .into_iter()
        .take(20)
        .map(|t| t.name)
        .collect();

    let (current_branch, local_branches, remote_branches, recent_commits, rules) = {
        let current_branch = repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().ok().map(str::to_string))
            .unwrap_or_else(|| "HEAD (detached)".to_string());
        let mut local = Vec::new();
        let mut remote = Vec::new();
        if let Ok(branches) = repo.branches(None) {
            for item in branches.flatten() {
                let (branch, kind) = item;
                let Some(name) = branch.name().ok() else {
                    continue;
                };
                if matches!(kind, git2::BranchType::Remote) && infra_is_remote_head(name) {
                    continue;
                }
                match kind {
                    git2::BranchType::Local if local.len() < 20 => local.push(name.to_string()),
                    git2::BranchType::Remote if remote.len() < 15 => remote.push(name.to_string()),
                    _ => {}
                }
            }
        }
        let recent_commits = infra_commit_log(repo, 15, None)?
            .into_iter()
            .map(|c| PaletteCommit {
                sha: c.sha,
                subject: c.message_summary,
            })
            .collect();
        let rules = repo.workdir().and_then(infra_read_ai_rules);
        (current_branch, local, remote, recent_commits, rules)
    };

    let snapshot = PaletteContext {
        current_branch,
        local_branches,
        remote_branches,
        tags,
        repos,
        recent_commits,
    };
    let user = format!(
        "Repository context:\n{}\n\nUser request: {}",
        serde_json::to_string_pretty(&snapshot).map_err(|e| {
            AppError::unknown_with(
                codes::usecases::PALETTE_CONTEXT_SERIALIZE_FAILED,
                format!("palette context: {e}"),
                &[("error", e.to_string())],
            )
        })?,
        query.trim()
    );
    let system = with_repo_rules(PALETTE_SYSTEM.to_string(), rules);
    Ok(PreparedPrompt::new(&system, &user))
}

/// Commit subject for a reflog position, or a placeholder when the oid
/// is zero/unresolvable (branch creation, pruned commits).
fn subject_of(repo: &git2::Repository, oid: &str) -> String {
    git2::Oid::from_str(oid)
        .ok()
        .and_then(|o| repo.find_commit(o).ok())
        .and_then(|c| c.summary().ok().flatten().map(str::to_string))
        .unwrap_or_else(|| "(not resolvable — maybe zero oid or pruned)".into())
}

/// AI summary of the health report (advice only, P1).
pub async fn explain_health(
    ctx: &AppContext,
    workspace_id: String,
    language: Option<String>,
) -> Result<String> {
    let task = AiTask::Health;
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, language).await?;
    Ok(outcome.text)
}

pub(super) fn prepare_health(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let report = infra_collect_health(repo, 30)?;
    let user = format!(
        "Repo health metrics (JSON):
{}

Write a short health assessment:          what looks fine, what needs attention, and the single most          valuable next action. Plain text, no markdown fences.",
        serde_json::to_string_pretty(&report).map_err(|e| {
            AppError::unknown_with(
                codes::usecases::HEALTH_SERIALIZE_FAILED,
                format!("serialize report: {e}"),
                &[("error", e.to_string())],
            )
        })?,
    );
    let system = with_reply_language(
        settings.prompt_templates.health.clone().unwrap_or_else(|| {
            "You are a repository health assistant. You receive deterministic          metrics about a git repository and summarize them for a developer.          Advice only — you never execute anything."
                .into()
        }),
        language.as_deref(),
    );
    Ok(PreparedPrompt::new(&system, &user))
}

/// AI explanation of a reflog event + recovery advice (advice only, P1).
pub async fn explain_reflog(
    ctx: &AppContext,
    workspace_id: String,
    old_oid: String,
    new_oid: String,
    action: String,
    message: String,
    language: Option<String>,
) -> Result<String> {
    let task = AiTask::Reflog {
        old_oid,
        new_oid,
        action,
        message,
    };
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, language).await?;
    Ok(outcome.text)
}

pub(super) fn prepare_reflog(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    old_oid: String,
    new_oid: String,
    action: String,
    message: String,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let old_subject = subject_of(repo, &old_oid);
    let new_subject = subject_of(repo, &new_oid);

    let system = with_reply_language(
        settings.prompt_templates.reflog.clone().unwrap_or_else(|| {
            "You are a git recovery assistant. A single reflog entry is provided.          In 2-4 sentences: explain what happened to the branch, then give one          concrete recovery recommendation (create a recovery branch at a sha,          git reset --hard, or checkout). Advice only — you never execute          anything. Do not wrap in markdown fences."
                .into()
        }),
        language.as_deref(),
    );
    let user = format!(
        "Reflog entry\nAction: {action}\nMessage: {message}\n\nPrevious position: {old}\n  ({old_subject})\n\nNew position: {new}\n  ({new_subject})\n",
        old = old_oid,
        new = new_oid,
    );
    Ok(PreparedPrompt::new(&system, &user))
}
