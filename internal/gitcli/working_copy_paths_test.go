package gitcli_test

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestStageAndUnstageLiteralGlob(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("asterisk is not a valid filename on Windows")
	}
	for _, head := range []bool{false, true} {
		t.Run(fmt.Sprintf("head=%t", head), func(t *testing.T) {
			dir, c := initTestRepo(t)
			if head {
				runRawGit(t, dir, "commit", "--allow-empty", "-m", "base")
			}
			for _, p := range []string{"a*.txt", "another.txt"} {
				if err := os.WriteFile(filepath.Join(dir, p), []byte("new"), 0600); err != nil {
					t.Fatal(err)
				}
			}
			if err := c.StagePaths(t.Context(), dir, []string{"a*.txt"}); err != nil {
				t.Fatal(err)
			}
			if got := runRawGit(t, dir, "diff", "--cached", "--name-only"); got != "a*.txt" {
				t.Fatalf("staged %q", got)
			}
			runRawGit(t, dir, "add", "another.txt")
			if err := c.UnstagePaths(t.Context(), dir, []string{"a*.txt"}); err != nil {
				t.Fatal(err)
			}
			if got := runRawGit(t, dir, "diff", "--cached", "--name-only"); got != "another.txt" {
				t.Fatalf("still staged %q", got)
			}
		})
	}
}

func TestBulkDiscardStartsRestoreBeforeRemovingUntracked(t *testing.T) {
	dir := t.TempDir()
	const count = 100_000
	paths := make([]string, 0, count+1)
	var status, want bytes.Buffer
	for i := range count {
		path := fmt.Sprintf("dir/item_%06d", i)
		fmt.Fprintf(&status, "1 .M N... a b c d e %s%c", path, 0)
		fmt.Fprintf(&want, ":(literal)%s%c", path, 0)
		paths = append(paths, path)
	}
	status.WriteString("? scratch\x00")
	paths = append(paths, "scratch")
	scratch := filepath.Join(dir, "scratch")
	if err := os.WriteFile(scratch, []byte("keep me"), 0600); err != nil {
		t.Fatal(err)
	}
	match := func(arg string) func(oscommands.CmdSpec) bool {
		return func(s oscommands.CmdSpec) bool { return slices.Contains(s.Args, arg) }
	}
	fake := oscommands.NewFakeRunner()
	fake.On(match("--show-toplevel"), oscommands.Result{Stdout: []byte(dir)}, nil)
	fake.On(match("rev-parse"), oscommands.Result{Stdout: []byte("false")}, nil)
	fake.On(match("status"), oscommands.Result{Stdout: status.Bytes()}, nil)
	fake.On(match("checkout"), oscommands.Result{ExitCode: -1}, errors.New("restore unavailable"))
	c, err := gitcli.NewClient(gitcli.ClientOptions{Runner: fake})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if err := c.Close(); err != nil {
			t.Errorf("close Git client: %v", err)
		}
	})
	if err := c.DiscardWorktreeChanges(t.Context(), dir, paths); err == nil {
		t.Fatal("expected checkout error")
	}
	if data, err := os.ReadFile(scratch); err != nil || string(data) != "keep me" {
		t.Fatalf("scratch after failure: %q, %v", data, err)
	}
	for _, spec := range fake.RecordedSpecs() {
		if match("checkout")(spec) {
			if !slices.Contains(spec.Args, "--pathspec-from-file=-") || !slices.Contains(spec.Args, "--pathspec-file-nul") || spec.Stdin == nil {
				t.Fatal("expected pathspec on stdin")
			}
			data, err := io.ReadAll(spec.Stdin)
			if err != nil || !bytes.Equal(data, want.Bytes()) {
				t.Fatalf("checkout stdin mismatch: size=%d err=%v", len(data), err)
			}
			return
		}
	}
	t.Fatal("checkout was not attempted")
}
