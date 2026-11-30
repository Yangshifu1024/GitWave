import { describe, expect, it } from "vitest";

import { collectWebviewPreferences } from "./webviewPreferenceExport";

describe("collectWebviewPreferences", () => {
  it("keeps filled allowlisted values and trims them", () => {
    const stored = new Map<string, string>([
      ["gitwave.lastActiveWorkspaceId", " replay "],
      ["gitwave.lastActiveRepoId", "atlas"],
      ["gitwave.externalTool.terminal", "gnome-terminal"],
      ["gitwave.externalTool.editor", " "],
      ["gitwave.split.history-details", "42"],
      ["gitwave-theme", " dark "],
      ["gitwave.aiLanguage", "zh"],
      ["gitwave.not-a-preference", "kept-out"],
    ]);
    expect(collectWebviewPreferences((key) => stored.get(key) ?? null)).toEqual({
      "gitwave.lastActiveWorkspaceId": "replay",
      "gitwave.lastActiveRepoId": "atlas",
      "gitwave.externalTool.terminal": "gnome-terminal",
      "gitwave.split.history-details": "42",
      "gitwave-theme": "dark",
      "gitwave.aiLanguage": "zh",
    });
  });

  it("drops a repository id when the workspace is missing", () => {
    expect(
      collectWebviewPreferences((key) => (key === "gitwave.lastActiveRepoId" ? "atlas" : null)),
    ).toEqual({});
  });
});
