package gitcli

import (
	"context"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func TestHistorySnapshotHitDoesNotStatLooseRefs(t *testing.T) {
	dir := t.TempDir()
	git := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = os.Environ()
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("one\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "one")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("two\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "two")
	for i := 0; i < 20; i++ {
		git("branch", fmt.Sprintf("loose-%02d", i))
	}

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil {
		t.Fatalf("page1: %+v err=%v", page, err)
	}
	count := page.SnapshotSize

	var stats []string
	var walks int
	prevStat := historyStat
	prevWalk := historyWalk
	historyStat = func(path string) (os.FileInfo, error) {
		stats = append(stats, path)
		return os.Stat(path)
	}
	historyWalk = func(root string, fn fs.WalkDirFunc) error {
		walks++
		return filepath.WalkDir(root, fn)
	}
	t.Cleanup(func() {
		historyStat = prevStat
		historyWalk = prevWalk
	})

	page2, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	if err != nil {
		t.Fatalf("page2: %v", err)
	}
	if page2.SnapshotSize != count {
		t.Fatalf("count changed on an unchanged repository: %d -> %d", count, page2.SnapshotSize)
	}
	if walks != 0 {
		t.Fatalf("cache hit walked ref directories %d times", walks)
	}
	for _, path := range stats {
		info, statErr := os.Stat(path)
		if statErr != nil || info.IsDir() {
			continue
		}
		if strings.Contains(path, string(filepath.Separator)+"refs"+string(filepath.Separator)) {
			t.Fatalf("cache hit stated loose ref %s", path)
		}
	}

	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("three\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "three")
	_, err = client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	if err == nil {
		t.Fatal("ref change kept the old cursor")
	}
	refreshed, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if refreshed.SnapshotSize != count+1 {
		t.Fatalf("count after ref change = %d, want %d", refreshed.SnapshotSize, count+1)
	}
}

func TestHistorySnapshotDoesNotCacheStaleSignal(t *testing.T) {
	dir := t.TempDir()
	git := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("one\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "one")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("two\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "two")

	moved := false
	prev := historyAfterSnapshotRead
	historyAfterSnapshotRead = func() {
		if moved {
			return
		}
		moved = true
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("three\n"), 0o644); err != nil {
			t.Errorf("write: %v", err)
			return
		}
		cmd := exec.Command("git", "add", "f.txt")
		cmd.Dir = dir
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Errorf("add: %v\n%s", err, out)
			return
		}
		cmd = exec.Command("git", "commit", "-m", "three")
		cmd.Dir = dir
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Errorf("commit: %v\n%s", err, out)
		}
	}
	t.Cleanup(func() { historyAfterSnapshotRead = prev })

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	if _, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1}); err != nil {
		t.Fatal(err)
	}
	cmd := exec.Command("git", "rev-list", "--count", "--all")
	cmd.Dir = dir
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatal(err)
	}
	want := strings.TrimSpace(string(out))
	again, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if again.SnapshotSize != 3 || want != "3" {
		t.Fatalf("cached count %d, repo has %s; stale snapshot was stored under the new signal", again.SnapshotSize, want)
	}
}

func TestHistoryNestedRefDirCreatedDuringSnapshotInvalidates(t *testing.T) {
	dir := t.TempDir()
	git := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("one\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "one")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("two\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "two")

	created := false
	prev := historyAfterSnapshotRead
	historyAfterSnapshotRead = func() {
		if created {
			return
		}
		created = true
		cmd := exec.Command("git", "branch", "feature/nested")
		cmd.Dir = dir
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Errorf("branch: %v\n%s", err, out)
		}
	}
	t.Cleanup(func() { historyAfterSnapshotRead = prev })

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil {
		t.Fatalf("page: %+v err=%v", page, err)
	}
	// A new commit object moved only under refs/heads/feature, not refs/heads.
	tree := exec.Command("git", "rev-parse", "HEAD^{tree}")
	tree.Dir = dir
	treeOut, err := tree.CombinedOutput()
	if err != nil {
		t.Fatal(err)
	}
	commit := exec.Command("git", "commit-tree", strings.TrimSpace(string(treeOut)), "-p", "HEAD", "-m", "nested")
	commit.Dir = dir
	commitOut, err := commit.CombinedOutput()
	if err != nil {
		t.Fatalf("commit-tree: %v\n%s", err, commitOut)
	}
	update := exec.Command("git", "update-ref", "refs/heads/feature/nested", strings.TrimSpace(string(commitOut)))
	update.Dir = dir
	if out, err := update.CombinedOutput(); err != nil {
		t.Fatalf("update-ref: %v\n%s", err, out)
	}
	_, err = client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	if err == nil {
		t.Fatal("update under the nested ref directory did not invalidate the snapshot")
	}
}
