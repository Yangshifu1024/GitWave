// Typed wrappers around Tauri commands. Mirrors the Rust types in
// src-tauri/core/src/domain/workspace.rs, ssh/keys.rs, and error.rs.
//
// Errors thrown by invoke follow `AppError`'s serialized shape:
//   { category: string, message: string, trace_id: string }
//
// Tauri command argument names are camelCase by default (Tauri converts
// `workspace_id` Rust field to `workspaceId` JS key).

import { invoke } from "@tauri-apps/api/core";
import i18next from "i18next";

import { readStoredAiLanguage } from "@/i18n/aiLanguage";
import { collectWebviewPreferences } from "@/lib/webviewPreferenceExport";

/**
 * The AI reply-language preference rides every prose-producing AI command
 * (F010); Rust sanitizes and appends a reply directive to the prompt.
 */
function aiLanguage(): string | null {
  return readStoredAiLanguage();
}

/** Write the allowlisted WebView preferences beside the GPUI preview layout database. */
export async function exportGpuiPreferences(): Promise<void> {
  try {
    const entries = collectWebviewPreferences((key) => {
      try {
        return localStorage.getItem(key);
      } catch {
        return null;
      }
    });
    await invoke("cmd_export_gpui_preferences", { entries });
  } catch {
    // A browser preview, or a missing preference directory, still leaves the session usable.
  }
}

export interface PromptTemplates {
  commit: string | null;
  conflict: string | null;
  pr: string | null;
  /** M2 recovery assistant (reflog explanation). */
  reflog?: string | null;
  /** M3 health report summarizer. */
  health?: string | null;
}

/** One fallback entry in the workspace AI provider chain. */
export interface AiProviderConfig {
  provider: string;
  model?: string | null;
  base_url?: string | null;
}

export interface WorkspaceSettings {
  ai_provider: string | null;
  ai_model?: string | null;
  ai_base_url?: string | null;
  /** PM 1.6 offline mode: refuse cloud AI calls (Ollama keeps working). */
  ai_offline?: boolean;
  /** Ordered fallback providers tried on network-level failures. */
  ai_failover?: AiProviderConfig[];
  prompt_templates: PromptTemplates;
  commit_convention: string | null;
  theme_override: string | null;
  key_binding_profile: string | null;
}

/** AI generation result plus which provider served it (failover chain). */
export interface AiGenerateOutcome {
  text: string;
  provider_used: string;
  used_fallback: boolean;
}

/** Proxy source selection (F013): follow the OS proxy, a manual URL, or none. */
export type ProxyMode = "system" | "manual" | "off";

export interface ProxySettings {
  mode: ProxyMode;
  /** Proxy URL for mode "manual", e.g. "http://127.0.0.1:7890". */
  manual_url: string | null;
}

/** AI-generated PR description (title + markdown body). Never creates a PR. */
export interface PrDescriptionOutcome {
  title: string;
  body: string;
  provider_used: string;
  used_fallback: boolean;
}

export interface RepoRef {
  id: string;
  workspace_id: string;
  path: string;
  nickname: string | null;
  settings_override: WorkspaceSettings | null;
  status: "active" | "missing";
  missing_since: number | null;
  added_at: number;
}

export interface Workspace {
  id: string;
  name: string;
  repos: RepoRef[];
  settings: WorkspaceSettings;
  last_active_repo_id: string | null;
  created_at: number;
  updated_at: number;
}

export interface WorkspaceSummary {
  id: string;
  name: string;
  last_active_repo_id: string | null;
  updated_at: number;
}

export interface AppError {
  category: string;
  message: string;
  trace_id: string;
  /** Stable i18n code ("area.name") from src-tauri error_codes; optional. */
  code?: string;
  /** Interpolation params for the translated message. */
  params?: Record<string, string>;
}

export interface SshKey {
  path: string;
  fingerprint: string;
  comment: string;
}

/** Snapshot of the agent — an unreachable agent is distinct from "no keys". */
export interface SshKeyList {
  agent_running: boolean;
  keys: SshKey[];
}

export interface SshTestResult {
  host: string;
  user: string;
  success: boolean;
  message: string;
}

/**
 * i18next `t()` option names that change key lookup / post-processing.
 * A hostile or misaligned backend param with one of these names would
 * hijack the lookup (e.g. `keySeparator` re-splits the key), so they are
 * stripped from interpolation params. `count` is deliberately absent:
 * plural templates (`_one` / `_other`) need it.
 */
const RESERVED_I18NEXT_OPTIONS: ReadonlySet<string> = new Set([
  "ns",
  "lng",
  "nsSeparator",
  "keySeparator",
  "postProcess",
  "postProcessor",
  "returnObjects",
  "returnDetails",
  "returnEmptyString",
  "returnNull",
  "joinArrays",
  "fallbackLng",
  "fallbackNS",
  "parseMissingKeyHandler",
  "appendNamespaceToMissingKey",
  "appendNamespaceToCIMode",
  "defaultValue",
  "interpolation",
  "context",
  "ordinal",
  "needsPlural",
  "skipInterpolation",
  "overloadTranslationOptionHandler",
  "tDescription",
]);

/**
 * Single rendering point for backend errors (ADR-0006): with a stable
 * `code`, look up `errors.<code>` in the active locale (interpolating
 * `params`); anything without a translation falls back to the English
 * `category: message` text from Rust. I18next reserved option names are
 * stripped so a hostile/misaligned param cannot hijack the lookup.
 */
export function formatAppError(err: unknown): string {
  if (err && typeof err === "object") {
    const e = err as Partial<AppError>;
    if (typeof e.message === "string" && typeof e.category === "string") {
      const fallback = `${e.category}: ${e.message}`;
      if (typeof e.code === "string" && e.code.length > 0) {
        // Strip i18next lookup directives: option names are plain words, so
        // an allowlist cannot catch them — enumerate the directives instead.
        // `count` stays (plural templates need it, and it must survive as a
        // number for plural-rule selection).
        const params: Record<string, string | number> = {};
        for (const [key, value] of Object.entries(e.params ?? {})) {
          // Backend params are strings, but tolerate runtime numbers (plural
          // `count` needs a number for rule selection).
          const v: unknown = value;
          if (
            !RESERVED_I18NEXT_OPTIONS.has(key) &&
            (typeof v === "string" || typeof v === "number")
          ) {
            params[key] = v;
          }
        }
        return i18next.t(`errors.${e.code}`, { ...params, defaultValue: fallback });
      }
      return fallback;
    }
  }
  return String(err);
}

export function getAppVersion(): Promise<string> {
  return invoke<string>("get_app_version");
}

/** Whether the app runs from an AppImage bundle (updater can self-replace it). */
export function isAppimage(): Promise<boolean> {
  return invoke<boolean>("is_appimage");
}

/** Open the platform state directory (SQLite home) in the OS file manager. */
export function openDataDir(): Promise<void> {
  return invoke<void>("open_data_dir");
}

/** Open a repo working tree in the OS file manager (Finder / Explorer / …). */
export function openInFileManager(path: string): Promise<void> {
  return invoke<void>("open_in_file_manager", { path });
}

export interface DetectedTool {
  id: string;
  name: string;
}

export function listTerminals(): Promise<DetectedTool[]> {
  return invoke<DetectedTool[]>("list_terminals");
}

/** Omitting terminalId preserves the platform's automatic choice. */
export function openInTerminal(path: string, terminalId?: string): Promise<void> {
  return invoke<void>("open_in_terminal", { path, terminalId });
}

export function listEditors(): Promise<DetectedTool[]> {
  return invoke<DetectedTool[]>("list_editors");
}

/** Open a repo working tree in the chosen editor. */
export function openInEditor(path: string, editorId: string): Promise<void> {
  return invoke<void>("open_in_editor", { path, editorId });
}

/** Quit the whole application (File → Exit; not tied to window close). */
export function quitApp(): Promise<void> {
  return invoke<void>("quit_app");
}

// ─── Workspace commands ───────────────────────────────────────────────────

export function listWorkspaces(): Promise<WorkspaceSummary[]> {
  return invoke<WorkspaceSummary[]>("cmd_list_workspaces");
}

export function createWorkspace(name: string): Promise<Workspace> {
  return invoke<Workspace>("cmd_create_workspace", { name });
}

export function renameWorkspace(id: string, newName: string): Promise<void> {
  return invoke<void>("cmd_rename_workspace", { id, newName });
}

export function deleteWorkspace(id: string): Promise<void> {
  return invoke<void>("cmd_delete_workspace", { id });
}

export function setActiveRepo(workspaceId: string, repoId: string | null): Promise<void> {
  return invoke<void>("cmd_set_active_repo", { workspaceId, repoId });
}

export function getWorkspace(id: string): Promise<Workspace> {
  return invoke<Workspace>("cmd_get_workspace", { id });
}

export function updateWorkspaceSettings(id: string, settings: WorkspaceSettings): Promise<void> {
  return invoke<void>("cmd_update_workspace_settings", { id, settings });
}

/** Read the app-wide proxy settings (F013). */
export function getProxySettings(): Promise<ProxySettings> {
  return invoke<ProxySettings>("cmd_get_proxy_settings");
}

/**
 * Save the app-wide proxy settings. The backend applies the env bridge and
 * rebuilds its AI client immediately; the returned value is normalized.
 */
export function updateProxySettings(settings: ProxySettings): Promise<ProxySettings> {
  return invoke<ProxySettings>("cmd_set_proxy_settings", { settings });
}

export interface AiKeyStatus {
  provider: string;
  has_key: boolean;
}

export function setAiApiKey(workspaceId: string, provider: string, apiKey: string): Promise<void> {
  return invoke<void>("cmd_set_ai_api_key", { workspaceId, provider, apiKey });
}

export function clearAiApiKey(workspaceId: string, provider: string): Promise<void> {
  return invoke<void>("cmd_clear_ai_api_key", { workspaceId, provider });
}

export function getAiKeyStatus(workspaceId: string, provider: string): Promise<AiKeyStatus> {
  return invoke<AiKeyStatus>("cmd_get_ai_key_status", { workspaceId, provider });
}

export function probeOllama(baseUrl?: string): Promise<string[]> {
  return invoke<string[]>("cmd_probe_ollama", { baseUrl: baseUrl ?? null });
}

export type AiTask =
  | { kind: "commit_message"; repo_id?: string | null }
  | { kind: "pr"; base?: string }
  | { kind: "commit"; sha: string }
  | { kind: "conflict"; path: string }
  | { kind: "palette"; query: string }
  | { kind: "health" }
  | ({ kind: "reflog" } & Pick<ReflogEntry, "old_oid" | "new_oid" | "action" | "message">);

export interface AiPreview {
  id: number;
  prompt: {
    system: string;
    user: string;
    counts: { secret_lines: number; emails: number; phones: number };
  };
}

export function previewAi(
  workspaceId: string,
  task: AiTask,
  repoId: string | null,
): Promise<AiPreview> {
  return invoke("cmd_preview_ai", {
    workspaceId,
    repoId,
    task,
    language: task.kind === "palette" ? null : aiLanguage(),
  });
}

export function discardAiPreview(id: number): Promise<void> {
  return invoke("cmd_discard_ai_preview", { id });
}

type AiResult<T extends AiTask> = T["kind"] extends "pr"
  ? PrDescriptionOutcome
  : T["kind"] extends "palette"
    ? PaletteIntent
    : T["kind"] extends "reflog" | "health"
      ? string
      : AiGenerateOutcome;
export function sendAiPreview<T extends AiTask>(
  workspaceId: string,
  task: T,
  id: number,
): Promise<AiResult<T>> {
  return invoke("cmd_send_ai_preview", {
    workspaceId,
    task,
    id,
    language: task.kind === "palette" ? null : aiLanguage(),
  });
}

export function generateCommitMessage(
  workspaceId: string,
  repoId?: string,
): Promise<AiGenerateOutcome> {
  return invoke<AiGenerateOutcome>("cmd_generate_commit_message", {
    workspaceId,
    repoId: repoId ?? null,
    language: aiLanguage(),
  });
}

/** Active repo's `.gitwave/AI.md` content, or null when absent. */
export function getRepoAiRules(workspaceId: string): Promise<string | null> {
  return invoke<string | null>("cmd_get_repo_ai_rules", { workspaceId });
}

/**
 * AI PR description for the active branch vs `base` (default: first of
 * origin/main, origin/master, main, master). Copy-ready output only.
 */
export function generatePrDescription(
  workspaceId: string,
  base?: string,
): Promise<PrDescriptionOutcome> {
  return invoke<PrDescriptionOutcome>("cmd_generate_pr_description", {
    workspaceId,
    base: base ?? null,
    language: aiLanguage(),
  });
}

/** AI explanation of a single commit (read-only advice). */
export function explainCommit(workspaceId: string, sha: string): Promise<AiGenerateOutcome> {
  return invoke<AiGenerateOutcome>("cmd_explain_commit", {
    workspaceId,
    sha,
    language: aiLanguage(),
  });
}

/**
 * One AI-proposed palette action. `requires_confirm` marks mutating
 * actions — the UI must not execute those without explicit confirmation.
 */
export interface PaletteIntent {
  action: string;
  params: Record<string, unknown>;
  explanation: string;
  requires_confirm: boolean;
}

/** Natural-language request → whitelisted palette action proposal. */
export function aiPaletteIntent(workspaceId: string, query: string): Promise<PaletteIntent> {
  return invoke<PaletteIntent>("cmd_ai_palette_intent", { workspaceId, query });
}

/** Git LFS state of the active repository. */
export interface LfsStatus {
  available: boolean;
  installed: boolean;
  patterns: string[];
}

export function lfsStatus(workspaceId: string): Promise<LfsStatus> {
  return invoke<LfsStatus>("cmd_lfs_status", { workspaceId });
}

/** Wire LFS filters into the active repo (`git lfs install --local`). */
export function lfsInstall(workspaceId: string): Promise<string> {
  return invoke<string>("cmd_lfs_install", { workspaceId });
}

export function lfsTrack(workspaceId: string, pattern: string): Promise<void> {
  return invoke<void>("cmd_lfs_track", { workspaceId, pattern });
}

export function lfsUntrack(workspaceId: string, pattern: string): Promise<void> {
  return invoke<void>("cmd_lfs_untrack", { workspaceId, pattern });
}

// ─── Repo commands ───────────────────────────────────────────────────────

export function listRepos(workspaceId: string): Promise<RepoRef[]> {
  return invoke<RepoRef[]>("cmd_list_repos", { workspaceId });
}

/** Persist Repository Tab order (F005): `repoIds` must list every repo of
 * the workspace exactly once, in the desired order. */
export function reorderRepos(workspaceId: string, repoIds: string[]): Promise<void> {
  return invoke<void>("cmd_reorder_repos", { workspaceId, repoIds });
}

export function initRepo(workspaceId: string, path: string): Promise<RepoRef> {
  return invoke<RepoRef>("cmd_init_repo", { workspaceId, path });
}

export interface CloneProgress {
  receivedObjects: number;
  totalObjects: number;
  indexedDeltas: number;
  totalDeltas: number;
  receivedBytes: number;
}

export type SyncOperation = "fetch" | "pull" | "push";

export interface SyncProgress {
  operation: SyncOperation;
  receivedObjects: number;
  totalObjects: number;
  receivedBytes: number;
  /** Backend invocation id (one operation instance); empty on legacy events. */
  requestId: string;
}

export function cloneRepo(
  workspaceId: string,
  url: string,
  destPath: string,
  replaceDest = false,
  auth?: InlineAuth,
): Promise<RepoRef> {
  return invoke<RepoRef>("cmd_clone_repo", {
    workspaceId,
    url,
    destPath,
    replaceDest,
    auth: auth ?? null,
  });
}

export function addLocalRepo(workspaceId: string, path: string): Promise<RepoRef> {
  return invoke<RepoRef>("cmd_add_local_repo", { workspaceId, path });
}

/** One path in a batch add that is not a usable git repository. */
export interface AddRepoFailure {
  path: string;
  error: AppError;
}

/** Best-effort result of a batch add: `skipped` lists paths already in the
 *  workspace (or repeated in the request); `failed` lists invalid paths. */
export interface AddReposSummary {
  added: RepoRef[];
  skipped: string[];
  failed: AddRepoFailure[];
}

export function addLocalRepos(workspaceId: string, paths: string[]): Promise<AddReposSummary> {
  return invoke<AddReposSummary>("cmd_add_local_repos", { workspaceId, paths });
}

export function removeRepo(workspaceId: string, repoId: string): Promise<void> {
  return invoke<void>("cmd_remove_repo", { workspaceId, repoId });
}

export function relinkRepo(workspaceId: string, repoId: string, newPath: string): Promise<void> {
  return invoke<void>("cmd_relink_repo", {
    workspaceId,
    repoId,
    newPath,
  });
}

// ─── SSH commands ─────────────────────────────────────────────────────────

export function listSshKeys(): Promise<SshKeyList> {
  return invoke<SshKeyList>("cmd_list_ssh_keys");
}

export function addSshKey(path: string): Promise<void> {
  return invoke<void>("cmd_add_ssh_key", { path });
}

export function deleteSshKey(path: string): Promise<void> {
  return invoke<void>("cmd_delete_ssh_key", { path });
}

export function testSshConnection(host: string, user: string): Promise<SshTestResult> {
  return invoke<SshTestResult>("cmd_test_ssh_connection", { host, user });
}

/** Windows only: enable + start the OpenSSH Agent service via one UAC prompt. */
export function startSshAgentService(): Promise<void> {
  return invoke<void>("cmd_start_ssh_agent_service");
}

// ─── History / Diff / Blame / Branch commands (Sprint 3) ─────────────────

export type FileStatus = "added" | "modified" | "deleted" | "renamed" | "copied" | "untracked";

export interface FileSummary {
  path: string;
  old_path: string | null;
  kind: FileStatus;
  additions: number;
  deletions: number;
}

export interface CommitRef {
  name: string;
  kind: "local_branch" | "remote_branch" | "tag";
}

export interface CommitSummary {
  sha: string;
  author: string;
  author_email: string;
  time: number; // unix epoch seconds
  message_summary: string;
  lane: number;
  parents: string[];
  refs: CommitRef[];
}

export interface CommitDetails {
  sha: string;
  author: string;
  author_email: string;
  time: number;
  message_full: string;
  parents: string[];
  files: FileSummary[];
}

export type DiffLineKind = "added" | "removed" | "context";

export interface DiffLine {
  kind: DiffLineKind;
  content: string;
  old_line_no: number | null;
  new_line_no: number | null;
}

export interface DiffHunk {
  old_start: number;
  old_lines: number;
  new_start: number;
  new_lines: number;
  lines: DiffLine[];
}

export interface FileDiff {
  path: string;
  old_sha: string | null;
  new_sha: string | null;
  additions: number;
  deletions: number;
  hunks: DiffHunk[];
  /** Working-copy only: true = index vs HEAD, false = worktree vs index. */
  staged?: boolean | null;
  /** Stash diffs only: true for entries restored from the stash's untracked
   *  tree (stash^3). Undefined / null for every other diff source. */
  untracked?: boolean | null;
}

export interface DiffSummary {
  files: FileDiff[];
  total_additions: number;
  total_deletions: number;
}

export interface BlameLine {
  line_no: number;
  sha: string;
  author: string;
  author_email: string;
  time: number;
  content: string;
}

export type BranchKind = "local" | "remote";

export interface BranchInfo {
  name: string;
  kind: BranchKind;
  is_current: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  last_commit_sha: string;
  last_commit_time: number;
}

export interface AheadBehind {
  ahead: number;
  behind: number;
}

/** Result of the F012 DWIM checkout of a remote-tracking branch. */
export interface CheckoutRemoteOutcome {
  /** True when a local branch was created from the remote tip (+ upstream). */
  created: boolean;
  /** True when the target local branch was already HEAD — nothing happened. */
  alreadyCurrent: boolean;
  /** Local branch the repository is on after the call, e.g. `feat/x`. */
  localName: string;
}

export type MergeKind = "fast_forward" | "three_way" | "already_up_to_date";

export interface MergeResult {
  kind: MergeKind;
  conflicts: string[];
  new_head: string;
}

export type RebaseKind = "already_up_to_date" | "fast_forward" | "clean" | "conflicts";

export interface RebaseResult {
  kind: RebaseKind;
  conflicts: string[];
  new_head: string | null;
}

// ─── API wrappers ──────────────────────────────────────────────────────────

export function getCommitLog(
  workspaceId: string,
  max: number,
  filter?: string | null,
): Promise<CommitSummary[]> {
  return invoke<CommitSummary[]>("cmd_get_commit_log", {
    workspaceId,
    max,
    filter: filter || null,
  });
}

export function getWorkdirDiff(workspaceId: string): Promise<DiffSummary> {
  return invoke<DiffSummary>("cmd_get_workdir_diff", { workspaceId });
}

export function getCommitDiff(workspaceId: string, commitOid: string): Promise<DiffSummary> {
  return invoke<DiffSummary>("cmd_get_commit_diff", { workspaceId, commitOid });
}

export function getCommitDetails(
  workspaceId: string,
  commitOid: string,
  repoId?: string,
): Promise<CommitDetails> {
  return invoke<CommitDetails>("cmd_get_commit_details", {
    workspaceId,
    commitOid,
    repoId: repoId ?? null,
  });
}

export function getFileDiff(
  workspaceId: string,
  fromOid: string,
  toOid: string,
): Promise<FileDiff[]> {
  return invoke<FileDiff[]>("cmd_get_file_diff", { workspaceId, fromOid, toOid });
}

/** Raw bytes of one file version for the image diff view (F016), base64. */
export interface ImageContent {
  base64: string;
  size: number;
}

/** Read one file version for the image diff: `oid` = committed/index blob,
 * omitted = working-tree file (an unstaged delta's new OID is a "ghost" hash
 * libgit2 never wrote to the ODB, so it cannot be looked up). */
export function getImageContent(
  workspaceId: string,
  path: string,
  oid?: string,
  repoId?: string,
): Promise<ImageContent> {
  return invoke<ImageContent>("cmd_get_image_content", {
    workspaceId,
    path,
    oid: oid ?? null,
    repoId: repoId ?? null,
  });
}

/** Stable backend code reported when a version exceeds the image preview cap. */
const IMAGE_TOO_LARGE_CODE = "usecases.image.too_large";

export function isImageTooLargeError(err: unknown): boolean {
  return (
    !!err && typeof err === "object" && (err as Partial<AppError>).code === IMAGE_TOO_LARGE_CODE
  );
}

export function getBlame(workspaceId: string, path: string, repoId?: string): Promise<BlameLine[]> {
  return invoke<BlameLine[]>("cmd_get_blame", { workspaceId, path, repoId });
}

export function getBranches(workspaceId: string): Promise<BranchInfo[]> {
  return invoke<BranchInfo[]>("cmd_get_branches", { workspaceId });
}

export function createBranch(
  workspaceId: string,
  name: string,
  fromSha: string,
): Promise<BranchInfo> {
  return invoke<BranchInfo>("cmd_create_branch", { workspaceId, name, fromSha });
}

export function deleteBranch(workspaceId: string, name: string): Promise<void> {
  return invoke<void>("cmd_delete_branch", { workspaceId, name });
}

export function checkoutBranch(workspaceId: string, name: string, force = false): Promise<void> {
  return invoke<void>("cmd_checkout_branch", { workspaceId, name, force });
}

/** F012 DWIM checkout: `name` is the remote shorthand, e.g. `origin/feat/x`. */
export function checkoutRemoteBranch(
  workspaceId: string,
  name: string,
  force = false,
): Promise<CheckoutRemoteOutcome> {
  return invoke<CheckoutRemoteOutcome>("cmd_checkout_remote_branch", { workspaceId, name, force });
}

/** Detached checkout of an arbitrary commit (UI must gate dirty worktrees). */
export function checkoutCommit(workspaceId: string, oid: string, force = false): Promise<void> {
  return invoke<void>("cmd_checkout_commit", { workspaceId, oid, force });
}

export function getAheadBehind(workspaceId: string, branchName: string): Promise<AheadBehind> {
  return invoke<AheadBehind>("cmd_get_ahead_behind", { workspaceId, branchName });
}

export function mergeBranch(
  workspaceId: string,
  branchName: string,
  noFf = false,
): Promise<MergeResult> {
  return invoke<MergeResult>("cmd_merge_branch", { workspaceId, branchName, noFf });
}

export interface MergePreview {
  up_to_date: boolean;
  fast_forward: boolean;
  conflicts: string[];
}

export function mergePreview(workspaceId: string, branchName: string): Promise<MergePreview> {
  return invoke<MergePreview>("cmd_merge_preview", { workspaceId, branchName });
}

export function rebaseBranch(workspaceId: string, upstream: string): Promise<RebaseResult> {
  return invoke<RebaseResult>("cmd_rebase_branch", { workspaceId, upstream });
}

export function revertCommit(workspaceId: string, commitOid: string): Promise<string> {
  return invoke<string>("cmd_revert_commit", { workspaceId, commitOid });
}

export function cherryPickCommit(workspaceId: string, commitOid: string): Promise<string> {
  return invoke<string>("cmd_cherry_pick_commit", { workspaceId, commitOid });
}

// ─── Tags (S3) ───────────────────────────────────────────────────────────────

export interface TagInfo {
  name: string;
  sha: string;
  annotation: string | null;
}

export function listTags(workspaceId: string): Promise<TagInfo[]> {
  return invoke<TagInfo[]>("cmd_list_tags", { workspaceId });
}

export function createTag(
  workspaceId: string,
  name: string,
  targetOid: string | null,
  message: string | null,
): Promise<string> {
  return invoke<string>("cmd_create_tag", { workspaceId, name, targetOid, message });
}

export function deleteTag(workspaceId: string, name: string): Promise<void> {
  return invoke<void>("cmd_delete_tag", { workspaceId, name });
}

// ─── Submodules (S1) ─────────────────────────────────────────────────────────

export interface SubmoduleInfo {
  name: string;
  path: string;
  url: string | null;
  initialized: boolean;
  head_sha: string | null;
  /** Checked-out HEAD matches the sha recorded in the parent index. */
  in_sync: boolean;
}

// --- Reflog (M0 foundation for M2 recovery) ---------------------------------

export interface ReflogEntry {
  old_oid: string;
  new_oid: string;
  /** Semantic action class from the backend (commit/reset/checkout/...). */
  action: string;
  message: string;
  committer: string;
  time: number;
}

// --- Repo health (M3) -------------------------------------------------------

export interface LargeFile {
  path: string;
  size_bytes: number;
}

export interface HealthReport {
  unpushed: number | null;
  conflict_residue: string[];
  dirty_files: number;
  stale_branches: string[];
  large_files: LargeFile[];
  branch_count: number;
  tag_count: number;
}

export function getHealth(workspaceId: string): Promise<HealthReport> {
  return invoke<HealthReport>("cmd_get_health", { workspaceId });
}

export function explainHealth(workspaceId: string): Promise<string> {
  return invoke<string>("cmd_explain_health", { workspaceId, language: aiLanguage() });
}

export function listReflog(workspaceId: string, reference?: string): Promise<ReflogEntry[]> {
  return invoke<ReflogEntry[]>("cmd_list_reflog", { workspaceId, reference: reference ?? null });
}

export function resetHeadHard(workspaceId: string, oid: string): Promise<void> {
  return invoke<void>("cmd_reset_hard", { workspaceId, oid });
}

export function explainReflog(
  workspaceId: string,
  entry: Pick<ReflogEntry, "old_oid" | "new_oid" | "action" | "message">,
): Promise<string> {
  return invoke<string>("cmd_explain_reflog", {
    workspaceId,
    oldOid: entry.old_oid,
    newOid: entry.new_oid,
    action: entry.action,
    message: entry.message,
    language: aiLanguage(),
  });
}

// --- Remotes (M1) -----------------------------------------------------------

export interface RemoteInfo {
  name: string;
  fetch_url: string | null;
  push_url: string | null;
}

export function listRemoteDetails(workspaceId: string): Promise<RemoteInfo[]> {
  return invoke<RemoteInfo[]>("cmd_list_remote_details", { workspaceId });
}

export function addRemote(workspaceId: string, name: string, url: string): Promise<void> {
  return invoke<void>("cmd_add_remote", { workspaceId, name, url });
}

export function setRemoteUrl(workspaceId: string, name: string, url: string): Promise<void> {
  return invoke<void>("cmd_set_remote_url", { workspaceId, name, url });
}

export function setRemotePushUrl(
  workspaceId: string,
  name: string,
  url: string | null,
): Promise<void> {
  return invoke<void>("cmd_set_remote_push_url", { workspaceId, name, url });
}

export function renameRemote(workspaceId: string, name: string, newName: string): Promise<void> {
  return invoke<void>("cmd_rename_remote", { workspaceId, name, newName });
}

export function removeRemote(workspaceId: string, name: string): Promise<void> {
  return invoke<void>("cmd_remove_remote", { workspaceId, name });
}

export function listSubmodules(workspaceId: string): Promise<SubmoduleInfo[]> {
  return invoke<SubmoduleInfo[]>("cmd_list_submodules", { workspaceId });
}

export function initSubmodule(workspaceId: string, name: string): Promise<void> {
  return invoke<void>("cmd_init_submodule", { workspaceId, name });
}

export function updateSubmodule(
  workspaceId: string,
  name: string,
  recursive = false,
  auth?: InlineAuth,
): Promise<void> {
  return invoke<void>("cmd_update_submodule", {
    workspaceId,
    name,
    recursive,
    auth: auth ?? null,
  });
}

/** `git submodule add` — clones and stages gitlink + .gitmodules. */
export function addSubmodule(
  workspaceId: string,
  url: string,
  path: string,
  auth?: InlineAuth,
): Promise<void> {
  return invoke<void>("cmd_add_submodule", { workspaceId, url, path, auth: auth ?? null });
}

/** `git submodule deinit` — unregisters; the worktree is left untouched. */
export function deinitSubmodule(workspaceId: string, name: string): Promise<void> {
  return invoke<void>("cmd_deinit_submodule", { workspaceId, name });
}

// ─── Git hooks editor (v0.2) ────────────────────────────────────────────────

/** One known git hook and whether it is present in `.git/hooks`. */
export interface HookInfo {
  actual_path: string;
  name: string;
  exists: boolean;
  executable: boolean;
}

export function listHooks(workspaceId: string): Promise<HookInfo[]> {
  return invoke<HookInfo[]>("cmd_list_hooks", { workspaceId });
}

/** Read a hook's script (empty when the hook does not exist yet). */
export function getHook(workspaceId: string, name: string): Promise<string> {
  return invoke<string>("cmd_get_hook", { workspaceId, name });
}

/** Write a hook script (on unix it is made executable). */
export function saveHook(workspaceId: string, name: string, content: string): Promise<void> {
  return invoke<void>("cmd_save_hook", { workspaceId, name, content });
}

// --- .gitignore editor (S2) -------------------------------------------------

export function getGitignore(workspaceId: string): Promise<string> {
  return invoke<string>("cmd_get_gitignore", { workspaceId });
}

export function writeGitignore(workspaceId: string, content: string): Promise<void> {
  return invoke<void>("cmd_write_gitignore", { workspaceId, content });
}

// --- Workspace transfer (S6, .gitwave-workspace.json) ------------------------

export function exportWorkspace(workspaceId: string, destPath: string): Promise<string> {
  return invoke<string>("cmd_export_workspace", { workspaceId, destPath });
}

export function importWorkspace(
  srcPath: string,
  newName: string | null,
): Promise<WorkspaceSummary> {
  return invoke<WorkspaceSummary>("cmd_import_workspace", { srcPath, newName });
}

// ─── Interactive rebase ──────────────────────────────────────────────────────

export type InteractiveRebaseAction = "pick" | "reword" | "edit" | "squash" | "fixup" | "drop";

export interface InteractiveRebaseTodo {
  oid: string;
  summary: string;
  action: InteractiveRebaseAction;
  message: string | null;
}

export type InteractiveRebaseKind =
  "clean" | "already_up_to_date" | "conflicts" | "paused_for_edit" | "auto_aborted";

export interface InteractiveRebaseResult {
  kind: InteractiveRebaseKind;
  conflicts: string[];
  new_head: string | null;
}

export function planInteractiveRebase(
  workspaceId: string,
  upstream: string,
): Promise<InteractiveRebaseTodo[]> {
  return invoke<InteractiveRebaseTodo[]>("cmd_plan_interactive_rebase", {
    workspaceId,
    upstream,
  });
}

export function executeInteractiveRebase(
  workspaceId: string,
  upstream: string,
  todos: InteractiveRebaseTodo[],
): Promise<InteractiveRebaseResult> {
  return invoke<InteractiveRebaseResult>("cmd_execute_interactive_rebase", {
    workspaceId,
    upstream,
    todos,
  });
}

export function continueInteractiveRebase(workspaceId: string): Promise<InteractiveRebaseResult> {
  return invoke<InteractiveRebaseResult>("cmd_continue_interactive_rebase", { workspaceId });
}

export function abortInteractiveRebasePause(workspaceId: string): Promise<void> {
  return invoke<void>("cmd_abort_interactive_rebase_pause", { workspaceId });
}

export function interactiveRebasePaused(workspaceId: string): Promise<boolean> {
  return invoke<boolean>("cmd_interactive_rebase_paused", { workspaceId });
}

// ─── Conflicts ───────────────────────────────────────────────────────────────

export interface ConflictFile {
  path: string;
  has_ours: boolean;
  has_theirs: boolean;
  has_base: boolean;
}

export interface ConflictSides {
  path: string;
  ours: string | null;
  theirs: string | null;
  base: string | null;
  working: string | null;
}

export function listConflicts(workspaceId: string): Promise<ConflictFile[]> {
  return invoke<ConflictFile[]>("cmd_list_conflicts", { workspaceId });
}

export function getConflictSides(workspaceId: string, path: string): Promise<ConflictSides> {
  return invoke<ConflictSides>("cmd_get_conflict_sides", { workspaceId, path });
}

export function resolveConflict(workspaceId: string, path: string, content: string): Promise<void> {
  return invoke<void>("cmd_resolve_conflict", { workspaceId, path, content });
}

export function abortMerge(workspaceId: string): Promise<void> {
  return invoke<void>("cmd_abort_merge", { workspaceId });
}

export function mergeInProgress(workspaceId: string): Promise<boolean> {
  return invoke<boolean>("cmd_merge_in_progress", { workspaceId });
}

export function explainConflict(workspaceId: string, path: string): Promise<AiGenerateOutcome> {
  return invoke<AiGenerateOutcome>("cmd_explain_conflict", {
    workspaceId,
    path,
    language: aiLanguage(),
  });
}

// ─── Working copy ────────────────────────────────────────────────────────────

export type FileStatusKind = "modified" | "added" | "deleted" | "untracked" | "renamed" | "copied";

export interface FileChange {
  path: string;
  old_path?: string | null;
  kind: FileStatusKind;
  staged: boolean;
  additions: number;
  deletions: number;
}

export interface WorkingCopy {
  repo_id: string;
  branch: string;
  upstream: string | null;
  sha: string;
  /** Full HEAD message (Amend prefill); null when HEAD is unborn/detached. */
  head_message: string | null;
  ahead: number;
  behind: number;
  files: FileChange[];
}

export function getWorkingCopy(workspaceId: string, repoId?: string): Promise<WorkingCopy> {
  return invoke<WorkingCopy>("cmd_get_working_copy", { workspaceId, repoId: repoId ?? null });
}

export interface DirtyRepoSummary {
  repo_id: string;
  nickname: string | null;
  path: string;
  file_count: number;
}

/** Repos in the workspace with uncommitted changes (quit guard). */
export function getDirtyRepos(workspaceId: string): Promise<DirtyRepoSummary[]> {
  return invoke<DirtyRepoSummary[]>("cmd_get_dirty_repos", { workspaceId });
}

export function stageFiles(workspaceId: string, paths: string[], repoId?: string): Promise<void> {
  return invoke<void>("cmd_stage_files", { workspaceId, paths, repoId: repoId ?? null });
}

export function unstageFiles(workspaceId: string, paths: string[], repoId?: string): Promise<void> {
  return invoke<void>("cmd_unstage_files", { workspaceId, paths, repoId: repoId ?? null });
}

export function stageAll(workspaceId: string): Promise<void> {
  return invoke<void>("cmd_stage_all", { workspaceId });
}

export function commit(workspaceId: string, message: string, repoId?: string): Promise<string> {
  return invoke<string>("cmd_commit", { workspaceId, message, repoId: repoId ?? null });
}

/** Amend HEAD (rewrites history — caller must have confirmed upstream). */
export function amendCommit(
  workspaceId: string,
  message: string,
  repoId?: string,
): Promise<string> {
  return invoke<string>("cmd_amend_commit", { workspaceId, message, repoId: repoId ?? null });
}

export function discardChanges(
  workspaceId: string,
  paths: string[],
  repoId?: string,
): Promise<void> {
  return invoke<void>("cmd_discard_changes", { workspaceId, paths, repoId: repoId ?? null });
}

export function ignorePath(workspaceId: string, pattern: string, repoId?: string): Promise<void> {
  return invoke<void>("cmd_ignore_path", { workspaceId, pattern, repoId: repoId ?? null });
}

export interface PushOptions {
  remote?: string;
  tags?: boolean;
  force?: boolean;
  /** Push this local branch instead of the current HEAD branch. */
  branch?: string;
  /** In-app credentials (F012) used verbatim for this operation. */
  auth?: InlineAuth;
  /** Caller-generated instance id; the store matches progress events by it. */
  requestId?: string;
}

/** Credentials entered in the auth prompt (F012). `remember` persists them
 *  through the system credential helper and the app keyring fallback so
 *  later operations fill again. */
export interface InlineAuth {
  username: string;
  password: string;
  remember: boolean;
}

/** How accepted credentials were persisted during a sync op
 *  (`credential-storage` event): `stored` — the system helper confirmed;
 *  `fallback` — the helper did not, but the app keyring now holds the
 *  credential; `failed` — neither storage accepted it. */
export type CredentialStorageOutcome = "stored" | "fallback" | "failed";

export interface FetchOptions {
  remote?: string;
  auth?: InlineAuth;
  /** Caller-generated instance id; the store matches progress events by it. */
  requestId?: string;
}

export function fetchRemote(workspaceId: string, options?: FetchOptions): Promise<void> {
  return invoke<void>("cmd_fetch", {
    workspaceId,
    remote: options?.remote ?? null,
    auth: options?.auth ?? null,
    requestId: options?.requestId ?? null,
  });
}

/** Best-effort outcome of fetching every repo in a workspace. `total` is the
 *  number of repos attempted and equals `succeeded + failed`. */
export interface WorkspaceFetchSummary {
  total: number;
  succeeded: number;
  failed: number;
}

export interface FetchWorkspaceOptions {
  /** Caller-generated instance id; the store matches progress events by it. */
  requestId?: string;
}

/** Fetch every present repo in the workspace (auto-refresh). Never prompts
 *  for credentials — a repo that needs them is counted as `failed`. */
export function fetchWorkspaceRepos(
  workspaceId: string,
  options?: FetchWorkspaceOptions,
): Promise<WorkspaceFetchSummary> {
  return invoke<WorkspaceFetchSummary>("cmd_fetch_workspace_repos", {
    workspaceId,
    requestId: options?.requestId ?? null,
  });
}

export interface PullOptions {
  remote?: string;
  /** Remote-tracking branch short name (e.g. `main`); defaults to the configured upstream. */
  branch?: string;
  rebase?: boolean;
  stash?: boolean;
  auth?: InlineAuth;
  /** Caller-generated instance id; the store matches progress events by it. */
  requestId?: string;
}

export function pullRemote(workspaceId: string, options?: PullOptions): Promise<void> {
  return invoke<void>("cmd_pull", {
    workspaceId,
    remote: options?.remote ?? null,
    branch: options?.branch ?? null,
    rebase: options?.rebase ?? false,
    stash: options?.stash ?? false,
    auth: options?.auth ?? null,
    requestId: options?.requestId ?? null,
  });
}

export function listRemotes(workspaceId: string): Promise<string[]> {
  return invoke<string[]>("cmd_list_remotes", { workspaceId });
}

export function deleteRemoteBranch(
  workspaceId: string,
  remote: string,
  branch: string,
  auth?: InlineAuth,
): Promise<void> {
  return invoke<void>("cmd_delete_remote_branch", {
    workspaceId,
    remote,
    branch,
    auth: auth ?? null,
  });
}

/** Tags that diverged from the remote and were skipped by the push
 *  recovery (surfaced so the user knows what did not land). */
export interface PushSummary {
  skippedTags: string[];
}

export function pushRemote(workspaceId: string, options?: PushOptions): Promise<PushSummary> {
  return invoke<PushSummary>("cmd_push", {
    workspaceId,
    remote: options?.remote ?? null,
    tags: options?.tags ?? false,
    force: options?.force ?? false,
    branch: options?.branch ?? null,
    auth: options?.auth ?? null,
    requestId: options?.requestId ?? null,
  });
}

/** Rename a local branch (HEAD follows when renaming the current branch). */
export function renameBranch(
  workspaceId: string,
  oldName: string,
  newName: string,
  force = false,
): Promise<void> {
  return invoke<void>("cmd_rename_branch", { workspaceId, oldName, newName, force });
}

/** Set (or clear, null) the upstream a local branch tracks, e.g. "origin/main". */
export function setBranchUpstream(
  workspaceId: string,
  branch: string,
  upstream: string | null,
): Promise<void> {
  return invoke<void>("cmd_set_branch_upstream", { workspaceId, branch, upstream });
}

/** Ask the backend to abort the workspace's in-flight sync operation
 * (fetch / pull / push / clone / delete-remote-branch / submodule
 * update/add). Resolves to false when no cancellable
 * operation was active. */
export function cancelSync(workspaceId: string): Promise<boolean> {
  return invoke<boolean>("cmd_cancel_sync", { workspaceId });
}

/** Stable code the backend reports for a user-cancelled sync operation. */
export const SYNC_CANCELLED_CODE = "git.sync_cancelled";

/** Whether `err` is the backend's "sync cancelled by user" result. */
export function isCancelledSyncError(err: unknown): boolean {
  return (
    !!err && typeof err === "object" && (err as Partial<AppError>).code === SYNC_CANCELLED_CODE
  );
}

/** Backend codes for sync operations refused on authentication — the F012
 *  auth prompt's trigger. */
const AUTH_FAILED_CODES = new Set([
  "git.push_auth_failed",
  "git.pull_auth_failed",
  "git.fetch_auth_failed",
  "git.clone.auth_failed",
  "git.submodule.auth_failed",
]);

/** Whether `err` means the operation needs credentials (re-)entered. */
export function isAuthError(err: unknown): boolean {
  const code = !!err && typeof err === "object" ? (err as Partial<AppError>).code : undefined;
  return code !== undefined && AUTH_FAILED_CODES.has(code);
}

/** Read one interpolation param off a structured backend error. */
export function errorParam(err: unknown, key: string): string | undefined {
  return !!err && typeof err === "object" ? (err as Partial<AppError>).params?.[key] : undefined;
}

// ─── Stash ───────────────────────────────────────────────────────────────────

export interface StashEntry {
  index: number;
  message: string;
  oid: string;
}

export function listStashes(workspaceId: string): Promise<StashEntry[]> {
  return invoke<StashEntry[]>("cmd_list_stashes", { workspaceId });
}

export function saveStash(
  workspaceId: string,
  message?: string,
  includeUntracked = true,
): Promise<string> {
  return invoke<string>("cmd_save_stash", {
    workspaceId,
    message: message ?? null,
    includeUntracked,
  });
}

export function applyStash(workspaceId: string, index: number): Promise<void> {
  return invoke<void>("cmd_apply_stash", { workspaceId, index });
}

export function popStash(workspaceId: string, index: number): Promise<void> {
  return invoke<void>("cmd_pop_stash", { workspaceId, index });
}

export function dropStash(workspaceId: string, index: number): Promise<void> {
  return invoke<void>("cmd_drop_stash", { workspaceId, index });
}

/**
 * Diff one stash entry. `includeUntracked` maps to the backend's
 * `include_untracked: Option<bool>`, where null keeps the backend default
 * (`true`, i.e. the stash's untracked tree / stash^3 is included). The UI has
 * no switch for it — it is part of the command contract, not a user setting.
 */
export function getStashDiff(
  workspaceId: string,
  oid: string,
  includeUntracked?: boolean,
): Promise<DiffSummary> {
  return invoke<DiffSummary>("cmd_get_stash_diff", {
    workspaceId,
    oid,
    includeUntracked: includeUntracked ?? null,
  });
}

// ─── Worktree ────────────────────────────────────────────────────────────────

export interface WorktreeInfo {
  name: string;
  path: string;
  is_main: boolean;
  is_locked: boolean;
  branch: string | null;
}

export function listWorktrees(workspaceId: string): Promise<WorktreeInfo[]> {
  return invoke<WorktreeInfo[]>("cmd_list_worktrees", { workspaceId });
}

export function addWorktree(
  workspaceId: string,
  name: string,
  path: string,
  branch: string,
  createBranch: boolean,
  startPoint?: string,
): Promise<WorktreeInfo> {
  return invoke<WorktreeInfo>("cmd_add_worktree", {
    workspaceId,
    name,
    path,
    branch,
    createBranch,
    startPoint: startPoint ?? null,
  });
}

export function removeWorktree(workspaceId: string, name: string): Promise<void> {
  return invoke<void>("cmd_remove_worktree", { workspaceId, name });
}

export interface CommitPage {
  commits: CommitSummary[];
  next_cursor: string | null;
  has_more: boolean;
  scanned: number;
  snapshot_size: number;
  snapshot_truncated: boolean;
}
export function getCommitPage(
  workspaceId: string,
  repoId: string,
  limit: number,
  filter: string | null = null,
  cursor: string | null = null,
): Promise<CommitPage> {
  return invoke("cmd_get_commit_page", { workspaceId, repoId, limit, filter, cursor });
}
export interface DiffPreview {
  diff: DiffSummary;
  truncated: boolean;
  too_large: boolean;
}
export interface DiffPreviewRequest {
  compare?: [string, string];
  path?: string;
  staged?: boolean | null;
  commit_oid?: string;
  stash_oid?: string;
  expanded?: boolean;
}
export function getDiffPreview(
  workspaceId: string,
  repoId: string,
  request: DiffPreviewRequest,
): Promise<DiffPreview> {
  return invoke("cmd_get_diff_preview", { workspaceId, repoId, request });
}
