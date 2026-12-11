package app_test

import (
	"context"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/askpass"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

// Interactive rebase invokes the test binary as GitWave's sequence editor.
func TestMain(m *testing.M) {
	if handled, code := askpass.DispatchInternalMode(os.Args[1:]); handled {
		os.Exit(code)
	}
	os.Exit(m.Run())
}

func TestUndoRecordedOperations(t *testing.T) {
	for _, op := range []string{"commit", "amend", "reset soft", "reset mixed", "reset hard", "rebase", "interactive rebase", "merge", "cherry-pick", "revert", "delete branch"} {
		t.Run(op, func(t *testing.T) {
			a := setupTestApp(t)
			ctx := context.Background()
			ws, e := a.CreateWorkspace(ctx, "undo")
			if e != nil {
				t.Fatal(e)
			}
			dir := t.TempDir()
			repo, e := a.InitRepo(ctx, ws.ID, dir)
			if e != nil {
				t.Fatal(e)
			}
			run := func(args ...string) { runGit(t, dir, args...) }
			read := func(ref string) string {
				out, e := exec.Command("git", "-C", dir, "rev-parse", "--verify", "--quiet", ref).Output()
				if e != nil {
					return ""
				}
				return strings.TrimSpace(string(out))
			}
			write := func(name string) {
				if e := os.WriteFile(filepath.Join(dir, name), []byte(name), 0600); e != nil {
					t.Fatal(e)
				}
				run("add", name)
			}
			run("config", "user.name", "Undo Test")
			run("config", "user.email", "undo@example.invalid")
			run("symbolic-ref", "HEAD", "refs/heads/main")
			if op == "amend" {
				run("config", "core.logAllRefUpdates", "false")
			}
			write("base")
			run("commit", "-m", "base")
			run("switch", "-c", "side")
			write("side")
			run("commit", "-m", "side")
			side := read("HEAD")
			run("switch", "main")
			write("main")
			run("commit", "-m", "main")
			target := "refs/heads/main"
			if op == "delete branch" {
				target = "refs/heads/side"
			}
			before := read(target)
			if _, e := a.PreviewUndo(ctx, ws.ID, repo.ID, false); e == nil {
				t.Fatal("external operations entered the journal")
			}
			switch op {
			case "commit":
				write("new")
				_, e = a.Commit(ctx, ws.ID, repo.ID, "new")
			case "amend":
				// Use the same guarded entry point as the composer. A rejected amend
				// must not create an undo record for a ref the user never reviewed.
				stale := gitcli.AmendTarget{Branch: "main", SHA: side}
				if _, err := a.AmendCommitAt(ctx, ws.ID, repo.ID, "wrong target", stale); err == nil {
					t.Fatal("accepted a stale amend")
				}
				if _, err := a.PreviewUndo(ctx, ws.ID, repo.ID, false); err == nil {
					t.Fatal("failed amend created an undo record")
				}
				current := gitcli.AmendTarget{Branch: "main", SHA: before}
				_, e = a.AmendCommitAt(ctx, ws.ID, repo.ID, "updated", current)
			case "reset soft", "reset mixed", "reset hard":
				e = a.ResetCommit(ctx, ws.ID, repo.ID, read("HEAD^"), strings.TrimPrefix(op, "reset "))
			case "rebase":
				_, e = a.RebaseBranch(ctx, ws.ID, repo.ID, "side")
			case "interactive rebase":
				base := read("HEAD^")
				todos, err := a.PlanInteractiveRebase(ctx, ws.ID, repo.ID, base)
				if err != nil || len(todos) != 1 {
					t.Fatalf("plan: %v %v", todos, err)
				}
				msg := "rewritten"
				todos[0].Action = gitcli.IRebaseReword
				todos[0].NewMessage = &msg
				_, e = a.ExecuteInteractiveRebase(ctx, ws.ID, repo.ID, base, todos)
			case "merge":
				_, e = a.MergeBranch(ctx, ws.ID, repo.ID, "side", true)
			case "cherry-pick":
				e = a.CherryPickCommit(ctx, ws.ID, repo.ID, side)
			case "revert":
				e = a.RevertCommit(ctx, ws.ID, repo.ID, before)
			case "delete branch":
				e = a.DeleteBranch(ctx, ws.ID, repo.ID, "side", true)
			}
			if e != nil {
				t.Fatal(e)
			}
			after := read(target)
			if after == before {
				t.Fatal("operation did not change target")
			}
			preview, e := a.PreviewUndo(ctx, ws.ID, repo.ID, false)
			if e != nil {
				t.Fatal(e)
			}
			if preview.Change.Ref != target || preview.Change.Before != after || preview.Change.After != before {
				t.Fatalf("wrong preview: %+v", preview)
			}
			if op == "amend" {
				marker := filepath.Join(dir, ".git", "MERGE_HEAD")
				if err := os.WriteFile(marker, []byte(side+"\n"), 0600); err != nil {
					t.Fatal(err)
				}
				if _, err := a.PreviewUndo(ctx, ws.ID, repo.ID, false); err == nil {
					t.Fatal("undo offered during merge")
				}
				if err := a.ApplyUndo(ctx, ws.ID, repo.ID, preview); err == nil {
					t.Fatal("pending confirmation bypassed active merge")
				}
				if err := os.Remove(marker); err != nil {
					t.Fatal(err)
				}
			}
			if op == "merge" {
				run("update-ref", "refs/remotes/origin/main", after)
				if e = a.ApplyUndo(ctx, ws.ID, repo.ID, preview); e == nil {
					t.Fatal("remote change bypassed warning")
				}
				preview, e = a.PreviewUndo(ctx, ws.ID, repo.ID, false)
				if e != nil || !preview.Published {
					t.Fatal("missing published warning", e)
				}
				dirty := filepath.Join(dir, "local-only")
				if e := os.WriteFile(dirty, []byte("keep"), 0600); e != nil {
					t.Fatal(e)
				}
				if e = a.ApplyUndo(ctx, ws.ID, repo.ID, preview); e == nil {
					t.Fatal("dirty checkout allowed")
				}
				if e = os.Remove(dirty); e != nil {
					t.Fatal(e)
				}
				run("update-ref", "refs/heads/main", before, after)
				if e = a.ApplyUndo(ctx, ws.ID, repo.ID, preview); e == nil {
					t.Fatal("stale preview applied")
				}
				run("update-ref", "refs/heads/main", after, before)
			}
			if e = a.ApplyUndo(ctx, ws.ID, repo.ID, preview); e != nil || read(target) != before {
				t.Fatal("undo", e, read(target))
			}
			if preview.Change.Checkout {
				out, e := exec.Command("git", "-C", dir, "status", "--porcelain").Output()
				if e != nil || len(out) > 0 {
					t.Fatalf("dirty after undo: %s, %v", out, e)
				}
			}
			redo, e := a.PreviewUndo(ctx, ws.ID, repo.ID, true)
			if e != nil {
				t.Fatal(e)
			}
			if e = a.ApplyUndo(ctx, ws.ID, repo.ID, redo); e != nil || read(target) != after {
				t.Fatal("redo", e, read(target))
			}
		})
	}
}

func TestUndoChecksForInterleavedRefUpdates(t *testing.T) {
	a := setupTestApp(t)
	ctx := context.Background()
	dir := t.TempDir()
	runGit(t, dir, "init", "-b", "main")
	runGit(t, dir, "config", "user.name", "Undo")
	runGit(t, dir, "config", "user.email", "undo@example.invalid")
	runGit(t, dir, "commit", "--allow-empty", "-m", "base")
	before, err := a.Git.LocalBranchOID(ctx, dir, "refs/heads/main")
	if err != nil {
		t.Fatal(err)
	}
	ctx = gitcli.WithUndoAction(ctx, "commit")
	if err := os.WriteFile(filepath.Join(dir, "a"), []byte("a"), 0600); err != nil {
		t.Fatal(err)
	}
	runGit(t, dir, "add", "a")
	own, err := a.Git.Commit(ctx, dir, "local")
	if err != nil {
		t.Fatal(err)
	}
	if ok, err := a.Git.SingleRefMove(ctx, dir, "refs/heads/main", before, own); !ok || err != nil {
		t.Fatalf("own move missing: %v %v", ok, err)
	}
	runGit(t, dir, "commit", "--allow-empty", "-m", "external")
	after, err := a.Git.LocalBranchOID(ctx, dir, "refs/heads/main")
	if err != nil {
		t.Fatal(err)
	}
	ok, err := a.Git.SingleRefMove(ctx, dir, "refs/heads/main", before, after)
	if err != nil || ok {
		t.Fatalf("recorded external ref move: %v, %v", ok, err)
	}
}

func TestUndoRepairsPartiallyWrittenCheckout(t *testing.T) {
	if runtime.GOOS == "windows" || os.Geteuid() == 0 {
		t.Skip("requires POSIX directory write permissions")
	}
	a := setupTestApp(t)
	ctx := context.Background()
	dir := t.TempDir()
	runGit(t, dir, "init", "-b", "main")
	runGit(t, dir, "config", "user.name", "Undo")
	runGit(t, dir, "config", "user.email", "undo@example.invalid")
	for _, parent := range []string{"aaa", "zzz"} {
		if err := os.Mkdir(filepath.Join(dir, parent), 0700); err != nil {
			t.Fatal(err)
		}
	}
	commit := func(content string) string {
		for _, parent := range []string{"aaa", "zzz"} {
			if err := os.WriteFile(filepath.Join(dir, parent, "file"), []byte(content), 0600); err != nil {
				t.Fatal(err)
			}
		}
		runGit(t, dir, "add", "-A")
		runGit(t, dir, "commit", "-m", content)
		oid, err := a.Git.LocalBranchOID(ctx, dir, "refs/heads/main")
		if err != nil {
			t.Fatal(err)
		}
		return oid
	}
	first := commit("first")
	second := commit("second")
	locked := filepath.Join(dir, "zzz")
	if err := os.Chmod(locked, 0500); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.Chmod(locked, 0700) })
	if err := a.Git.MoveForUndo(ctx, dir, "refs/heads/main", second, first, "rebase", true, false); err == nil {
		t.Fatal("checkout unexpectedly succeeded")
	}
	for _, parent := range []string{"aaa", "zzz"} {
		raw, err := os.ReadFile(filepath.Join(dir, parent, "file"))
		if err != nil || string(raw) != "second" {
			t.Fatalf("partial checkout left %s=%q err=%v", parent, raw, err)
		}
	}
	if oid, err := a.Git.LocalBranchOID(ctx, dir, "refs/heads/main"); err != nil || oid != second {
		t.Fatal("ref rollback", oid, err)
	}
}
