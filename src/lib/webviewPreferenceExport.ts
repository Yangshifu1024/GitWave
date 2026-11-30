/** Keys the GPUI preview can import. Kept in step with the shared Rust allowlist. */
const SPLIT_IDS = [
  "history-details",
  "history-files",
  "navigator",
  "changes-files",
  "changes-editor",
] as const;

const WORKSPACE = "gitwave.lastActiveWorkspaceId";
const REPOSITORY = "gitwave.lastActiveRepoId";

const MIGRATION_KEYS = [
  WORKSPACE,
  REPOSITORY,
  "gitwave.externalTool.terminal",
  "gitwave.externalTool.editor",
  ...SPLIT_IDS.map((id) => `gitwave.split.${id}`),
];

/** Snapshot of allowlisted localStorage values. Empty values and a lone repository id are omitted. */
export function collectWebviewPreferences(
  read: (key: string) => string | null,
): Record<string, string> {
  const entries: Record<string, string> = {};
  for (const key of MIGRATION_KEYS) {
    const value = read(key)?.trim();
    if (value) entries[key] = value;
  }
  if (!entries[WORKSPACE]) delete entries[REPOSITORY];
  return entries;
}
