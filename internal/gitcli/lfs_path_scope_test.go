package gitcli

import (
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

const (
	sharedScopeMedia = "same cached media for every path\n"
	allowedScopePath = "Public/nested/keep.asset"
	blockedScopePath = "Public/nested/blocked.asset"
	outsideScopePath = "Private/outside.asset"
)

func scopeFixture(t *testing.T) (string, *Repository, CheckoutTarget, CheckoutTarget) {
	t.Helper()
	dir := newFixture(t)
	configureLFSFixture(t, dir)
	fixtureGit(t, dir, "config", "core.ignorecase", "true")
	writeFixture(t, dir, ".lfsconfig", "[lfs]\nfetchinclude = private/\n")
	fixtureGit(t, dir, "add", ".lfsconfig")
	fixtureGit(t, dir, "commit", "-m", "Source scope")
	base := gitValue(t, dir, "rev-parse", "HEAD")
	fixtureGit(t, dir, "branch", "blank")
	repo := openFixture(t, dir)
	writeFixture(t, dir, ".lfsconfig", "[lfs]\nfetchinclude = public/, uncached/**\nfetchexclude = **/blocked.asset\n")
	for _, path := range []string{allowedScopePath, blockedScopePath, outsideScopePath} {
		if err := os.MkdirAll(filepath.Dir(filepath.Join(dir, filepath.FromSlash(path))), 0o755); err != nil {
			t.Fatal(err)
		}
		writeFixture(t, dir, path, sharedScopeMedia)
	}
	status := readFixtureStatus(t, repo)
	if err := repo.SetStaged(t.Context(), status, status.Changes, true); err != nil {
		t.Fatal(err)
	}
	commit, err := repo.Commit(t.Context(), readFixtureStatus(t, repo), "Track cached assets", "")
	if err != nil {
		t.Fatal(err)
	}
	return dir, repo, CheckoutTarget{Ref: "refs/heads/blank", OID: base}, CheckoutTarget{Ref: "refs/heads/main", OID: commit.SHA}
}

func applyScopeCheckout(t *testing.T, repo *Repository, target CheckoutTarget) {
	t.Helper()
	plan, err := repo.PrepareCheckout(t.Context(), target)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := plan.Apply(t.Context()); err != nil {
		t.Fatal(err)
	}
}

func TestLFSCheckoutAppliesTargetScopeToEachPath(t *testing.T) {
	dir, repo, blank, assets := scopeFixture(t)
	pointer := fixtureGit(t, dir, "show", assets.OID+":"+blockedScopePath)
	applyScopeCheckout(t, repo, blank)
	applyScopeCheckout(t, repo, assets)
	for path, want := range map[string]string{
		allowedScopePath: sharedScopeMedia, blockedScopePath: pointer, outsideScopePath: pointer,
	} {
		if got := lfsRead(t, dir, path); got != want {
			t.Fatalf("checkout %s = %q, want %q", path, got, want)
		}
	}
	t.Run("matches Git LFS smudge", func(t *testing.T) {
		if _, err := exec.LookPath("git-lfs"); err != nil {
			t.Skip("Git LFS is unavailable")
		}
		for _, path := range []string{allowedScopePath, blockedScopePath, outsideScopePath} {
			cmd := fixtureCommand(t, dir, "lfs", "smudge", "--", path)
			cmd.Stdin = strings.NewReader(pointer)
			data, err := cmd.Output()
			if err != nil || string(data) != lfsRead(t, dir, path) {
				t.Fatalf("Git LFS smudge %s = %q, %v", path, data, err)
			}
		}
	})
	applyScopeCheckout(t, repo, blank)
	fixtureGit(t, dir, "config", "lfs.fetchinclude", "")
	fixtureGit(t, dir, "config", "lfs.fetchexclude", "")
	applyScopeCheckout(t, repo, assets)
	for _, path := range []string{allowedScopePath, blockedScopePath, outsideScopePath} {
		if got := lfsRead(t, dir, path); got != sharedScopeMedia {
			t.Fatalf("empty local scope override for %s left %q", path, got)
		}
	}
}

func TestLFSCheckoutUsesRestoredPolicyWhenCleaningDirtyConfig(t *testing.T) {
	for _, mode := range []struct {
		name  string
		value CheckoutMode
	}{{"discard", CheckoutDiscard}, {"stash", CheckoutStash}} {
		t.Run(mode.name, func(t *testing.T) {
			dir, repo, blank, assets := scopeFixture(t)
			committed := fixtureGit(t, dir, "show", assets.OID+":.lfsconfig")
			pointer := fixtureGit(t, dir, "show", assets.OID+":"+outsideScopePath)
			applyScopeCheckout(t, repo, blank)
			writeFixture(t, dir, ".lfsconfig", committed)
			fixtureGit(t, dir, "add", ".lfsconfig")
			fixtureGit(t, dir, "commit", "-m", "Use the eventual checkout rules")
			const draft = "[lfs]\nfetchinclude = private/\n"
			writeFixture(t, dir, ".lfsconfig", draft)
			plan, err := repo.PrepareCheckout(t.Context(), assets)
			if err != nil {
				t.Fatal(err)
			}
			if result, err := plan.ApplyDirty(t.Context(), mode.value, "local LFS policy"); err != nil ||
				mode.value == CheckoutStash && !result.Reapplied {
				t.Fatalf("clean and switch: %+v, %v", result, err)
			}
			if got := lfsRead(t, dir, allowedScopePath); got != sharedScopeMedia {
				t.Fatalf("checkout used the uncommitted rules: %q", got)
			}
			if got := lfsRead(t, dir, outsideScopePath); got != pointer {
				t.Fatalf("checkout hydrated a path allowed only by the draft: %q", got)
			}
			want := committed
			if mode.value == CheckoutStash {
				want = draft
			}
			if got := lfsRead(t, dir, ".lfsconfig"); got != want {
				t.Fatalf("configuration after %s = %q, want %q", mode.name, got, want)
			}
		})
	}
}

func TestLFSDiscardUsesRulesFromTheRestoredIndex(t *testing.T) {
	dir, repo, blank, assets := scopeFixture(t)
	applyScopeCheckout(t, repo, blank)
	applyScopeCheckout(t, repo, assets)
	pointer := fixtureGit(t, dir, "show", assets.OID+":"+blockedScopePath)
	writeFixture(t, dir, ".lfsconfig", "[lfs]\nfetchinclude = public/\n")
	writeFixture(t, dir, blockedScopePath, "discard this edit\n")
	status := readFixtureStatus(t, repo)
	discard, err := repo.PrepareDiscard(t.Context(), status, status.Changes)
	if err != nil {
		t.Fatal(err)
	}
	if err := discard.Apply(t.Context()); err != nil {
		t.Fatal(err)
	}
	if got := lfsRead(t, dir, blockedScopePath); got != pointer {
		t.Fatalf("discard materialized a path excluded by the restored rules: %q", got)
	}
}

func TestLFSCheckoutRejectsChangedScopeBeforeWriting(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("the fixture uses a POSIX shell Git wrapper")
	}
	dir, repo, blank, assets := scopeFixture(t)
	applyScopeCheckout(t, repo, blank)
	temp := t.TempDir()
	wrapper, marker := filepath.Join(temp, "git"), filepath.Join(temp, "scope-edited")
	t.Setenv("GITWAVE_REAL_GIT", repo.git)
	t.Setenv("GITWAVE_SCOPE_CONFIG", filepath.Join(repo.CommonDir, "config"))
	t.Setenv("GITWAVE_SCOPE_MARKER", marker)
	const script = `#!/bin/sh
for arg do
  if [ "$arg" = checkout-index ] && [ ! -f "$GITWAVE_SCOPE_MARKER" ]; then
    "$GITWAVE_REAL_GIT" config --file "$GITWAVE_SCOPE_CONFIG" lfs.fetchinclude 'private/**' || exit 90
    touch "$GITWAVE_SCOPE_MARKER" || exit 91
    break
  fi
done
exec "$GITWAVE_REAL_GIT" "$@"
`
	if err := os.WriteFile(wrapper, []byte(script), 0o700); err != nil {
		t.Fatal(err)
	}
	plan, err := repo.PrepareCheckout(t.Context(), assets)
	if err != nil {
		t.Fatal(err)
	}
	repo.git = wrapper
	if _, err := plan.Apply(t.Context()); err == nil || !strings.Contains(err.Error(), "path filters changed") {
		t.Fatalf("checkout after a scope change: %v", err)
	}
	if _, err := os.Stat(marker); err != nil {
		t.Fatalf("fixture missed private checkout: %v", err)
	}
	if got := gitValue(t, dir, "rev-parse", "HEAD"); got != blank.OID {
		t.Fatalf("scope change moved HEAD to %s", got)
	}
	if _, err := os.Stat(filepath.Join(dir, allowedScopePath)); !os.IsNotExist(err) {
		t.Fatalf("scope change touched the working copy: %v", err)
	}
}

func TestLFSCheckoutRollbackPreservesExistingPointersAndMedia(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("the fixture uses a POSIX shell Git wrapper")
	}
	dir, repo, blank, assets := scopeFixture(t)
	applyScopeCheckout(t, repo, blank)
	applyScopeCheckout(t, repo, assets)
	pointer := fixtureGit(t, dir, "show", assets.OID+":"+blockedScopePath)
	scratch := t.TempDir()
	wrapper, marker := filepath.Join(scratch, "git"), filepath.Join(scratch, "checkout-failed")
	t.Setenv("GITWAVE_REAL_GIT", repo.git)
	t.Setenv("GITWAVE_CHECKOUT_FAILED", marker)
	const script = `#!/bin/sh
for arg do
  if [ "$arg" = checkout ] && [ ! -f "$GITWAVE_CHECKOUT_FAILED" ]; then
    "$GITWAVE_REAL_GIT" "$@" || exit 90
    touch "$GITWAVE_CHECKOUT_FAILED" || exit 91
    exit 92
  fi
done
exec "$GITWAVE_REAL_GIT" "$@"
`
	if err := os.WriteFile(wrapper, []byte(script), 0o700); err != nil {
		t.Fatal(err)
	}
	plan, err := repo.PrepareCheckout(t.Context(), blank)
	if err != nil {
		t.Fatal(err)
	}
	repo.git = wrapper
	if _, err := plan.Apply(t.Context()); err == nil {
		t.Fatal("injected checkout failure was ignored")
	}
	if _, err := os.Stat(marker); err != nil {
		t.Fatalf("fixture missed live checkout: %v", err)
	}
	if got := gitValue(t, dir, "rev-parse", "HEAD"); got != assets.OID {
		t.Fatalf("rollback changed HEAD to %s", got)
	}
	if got := lfsRead(t, dir, allowedScopePath); got != sharedScopeMedia {
		t.Fatalf("rollback failed to restore hydrated content: %q", got)
	}
	if got := lfsRead(t, dir, blockedScopePath); got != pointer {
		t.Fatalf("rollback materialized a path that started as a pointer: %q", got)
	}
}
