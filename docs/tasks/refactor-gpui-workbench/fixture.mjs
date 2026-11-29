// Create disposable repositories for the desktop workbench parity replay.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import process from "node:process";

const [target, mode, ...extra] = process.argv.slice(2);
if (!target || (mode && mode !== "--merge-conflict") || extra.length) {
  console.error("Usage: node fixture.mjs <new-directory> [--merge-conflict]");
  process.exit(2);
}
const root = resolve(target);
// Git for Windows rejects the Win32 device path returned by node:os.devNull.
const emptyConfig = join(root, ".empty-git-config");
const env = Object.fromEntries(
  Object.entries(process.env).filter(([key]) => !key.toUpperCase().startsWith("GIT_")),
);
Object.assign(env, {
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_CONFIG_GLOBAL: emptyConfig,
  GIT_ATTR_NOSYSTEM: "1",
});

function git(cwd, args, input) {
  return execFileSync("git", args, { cwd, env, input, encoding: "utf8" }).trim();
}

function init(name) {
  const dir = join(root, name);
  mkdirSync(dir);
  git(dir, ["init", "--quiet", "--initial-branch=main", "--object-format=sha1", "--template="]);
  git(dir, ["config", "core.autocrlf", "false"]);
  git(dir, ["config", "core.attributesFile", emptyConfig]);
  git(dir, ["config", "core.excludesFile", emptyConfig]);
  return dir;
}

// git fast-import counts bytes, including the final LF of a file or commit message.
function data(value) {
  return `data ${Buffer.byteLength(value)}\n${value}\n`;
}

function commit({ mark, branch = "main", parent, merge, title, files = {} }) {
  const time = 1704067200 + mark * 60;
  let entry = `commit refs/heads/${branch}\nmark :${mark}\ncommitter GitWave Fixture <fixture@example.invalid> ${time} +0000\n`;
  entry += data(`${title}\n`);
  if (parent) entry += `from :${parent}\n`;
  if (merge) entry += `merge :${merge}\n`;
  for (const [path, contents] of Object.entries(files)) {
    entry += `M 100644 inline ${path}\n${data(contents)}`;
  }
  return `${entry}\n`;
}

function checkout(dir, entries) {
  git(dir, ["fast-import", "--quiet", "--done"], entries.join("") + "done\n");
  git(dir, ["reset", "--quiet", "--hard", "main"]);
}

function createAtlas() {
  const dir = init("Atlas");
  const checklist = Array.from({ length: 24 }, (_, i) => `item ${i + 1}: pending\n`).join("");
  const history = [
    commit({
      mark: 1,
      title: "Initialize Atlas",
      files: { "README.md": "# Atlas\n", "docs/checklist.txt": checklist },
    }),
  ];
  // The baseline History view loads 300 rows per page.
  for (let mark = 2; mark <= 311; mark++) {
    history.push(
      commit({
        mark,
        parent: mark - 1,
        title: `Atlas checkpoint ${String(mark).padStart(3, "0")}`,
        files: { "sequence.txt": `${mark}\n` },
      }),
    );
  }
  history.push(
    commit({
      mark: 312,
      branch: "feature/localize",
      parent: 311,
      title: "Add bilingual greeting",
      files: { "docs/greeting.txt": "Hello · 你好\n" },
    }),
    commit({
      mark: 313,
      parent: 311,
      title: "Describe Atlas",
      files: { "README.md": "# Atlas\nHistory and changes\n" },
    }),
    commit({
      mark: 314,
      parent: 313,
      merge: 312,
      title: "Merge bilingual greeting",
      files: { "docs/greeting.txt": "Hello · 你好\n" },
    }),
    commit({
      mark: 315,
      parent: 314,
      title: "Review bilingual wording",
      files: {
        "docs/greeting.txt": "Hello · 您好\n",
        "README.md": "# Atlas\nReview history and changes\n",
      },
    }),
  );
  if (mode === "--merge-conflict") {
    history.push(
      commit({
        mark: 316,
        parent: 315,
        title: "Add conflict fixture",
        files: { "conflict-demo.txt": "shared line\n" },
      }),
      commit({
        mark: 317,
        branch: "fixture-branch",
        parent: 316,
        title: "Update incoming fixture",
        files: { "conflict-demo.txt": "incoming line\n" },
      }),
      commit({
        mark: 318,
        parent: 316,
        title: "Update local fixture",
        files: { "conflict-demo.txt": "local line\n" },
      }),
    );
  }
  checkout(dir, history);
  git(dir, ["tag", "review-base", "HEAD~1"]);
  if (mode === "--merge-conflict") {
    writeFileSync(join(dir, "notes.txt"), "Untracked note\n");
    try {
      git(dir, [
        "-c",
        "user.name=GitWave Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "merge",
        "--no-edit",
        "fixture-branch",
      ]);
    } catch (error) {
      const entries = git(dir, ["ls-files", "--unmerged"]).split("\n");
      const stages = entries.map((entry) => entry.match(/ ([123])\tconflict-demo\.txt$/)?.[1]);
      if (
        error.status === 1 &&
        existsSync(join(dir, ".git", "MERGE_HEAD")) &&
        stages.join("") === "123"
      ) {
        return;
      }
      throw error;
    }
    throw new Error("Atlas fixture merged without a conflict");
  }
  writeFileSync(join(dir, "README.md"), "# Atlas\nReview staged changes\n");
  git(dir, ["add", "--", "README.md"]);
  writeFileSync(
    join(dir, "docs/checklist.txt"),
    checklist.replace("1: pending", "1: ready").replace("24: pending", "24: ready"),
  );
  writeFileSync(join(dir, "notes.txt"), "Untracked note\n");
}

function createBeacon() {
  const dir = init("Beacon");
  checkout(dir, [
    commit({ mark: 1, title: "Initialize Beacon", files: { "status.txt": "idle\n" } }),
    commit({ mark: 2, parent: 1, title: "Beacon ready", files: { "status.txt": "ready\n" } }),
  ]);
}

// Atomically claim a new directory before writing. A repeated run leaves it intact.
mkdirSync(root);
try {
  writeFileSync(emptyConfig, "");
  createAtlas();
  createBeacon();
  for (const name of ["Atlas", "Beacon"]) {
    console.log(`${name} ${git(join(root, name), ["rev-parse", "HEAD"])}`);
  }
} catch (error) {
  rmSync(root, { recursive: true, force: true });
  throw error;
}
