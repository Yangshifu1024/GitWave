import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const fixture = fileURLToPath(new URL("fixture.mjs", import.meta.url));

test("both desktop entries can replay identical Git data in separate directories", (t) => {
  const root = mkdtempSync(join(tmpdir(), "gitwave-replay-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const env = Object.fromEntries(
    Object.entries(process.env).filter(([key]) => !key.toUpperCase().startsWith("GIT_")),
  );
  env.XDG_CONFIG_HOME = join(root, "config");
  mkdirSync(join(env.XDG_CONFIG_HOME, "git"), { recursive: true });
  writeFileSync(join(env.XDG_CONFIG_HOME, "git", "ignore"), "notes.txt\n");
  const emptyConfig = join(root, "empty-global-config");
  writeFileSync(emptyConfig, "");
  Object.assign(env, { GIT_CONFIG_GLOBAL: emptyConfig, GIT_CONFIG_NOSYSTEM: "1" });
  for (const name of ["baseline", "candidate"]) {
    const target = join(root, name);
    // Hooks, repository-local state and config from an invoking Git process must not leak in.
    execFileSync(process.execPath, [fixture, target], {
      env: {
        ...env,
        GIT_DIR: join(root, "missing-git-dir"),
        GIT_CONFIG_COUNT: "1",
        GIT_CONFIG_KEY_0: "init.defaultObjectFormat",
        GIT_CONFIG_VALUE_0: "sha256",
      },
    });
    const git = (repo, ...args) =>
      execFileSync("git", ["-C", join(target, repo), ...args], { encoding: "utf8", env });
    assert.equal(
      git("Atlas", "rev-parse", "HEAD").trim(),
      "b59c34ff50588753c15fc75a31ed9d8594069fff",
    );
    assert.equal(
      git("Beacon", "rev-parse", "HEAD").trim(),
      "a14dadada2a66ff7d0e44f796e96bf0c6a9f004f",
    );
    assert.equal(git("Atlas", "rev-list", "--count", "HEAD").trim(), "315");
    assert.equal(
      git("Atlas", "rev-parse", "review-base^2"),
      git("Atlas", "rev-parse", "feature/localize"),
    );
    assert.equal(
      git("Atlas", "status", "--porcelain=v1"),
      "M  README.md\n M docs/checklist.txt\n?? notes.txt\n",
    );
    assert.equal(git("Atlas", "diff", "--", "docs/checklist.txt").match(/^@@ /gm)?.length, 2);
    assert.equal(git("Atlas", "show", "HEAD:docs/greeting.txt"), "Hello · 您好\n");
    assert.equal(git("Beacon", "status", "--porcelain=v1"), "");
    assert.equal(git("Beacon", "show", "HEAD:status.txt"), "ready\n");
    writeFileSync(join(target, "marker.txt"), "keep");
    assert.notEqual(spawnSync(process.execPath, [fixture, target], { env }).status, 0);
    assert.equal(readFileSync(join(target, "marker.txt"), "utf8"), "keep");
  }
});
