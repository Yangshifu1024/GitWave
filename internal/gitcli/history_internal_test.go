package gitcli

import (
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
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

func TestCommitLogPageFirstPageDoesNotReadWholeWalk(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	const total = 40
	for i := 0; i < total; i++ {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(fmt.Sprintf("%d\n", i)), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", fmt.Sprintf("c%02d", i))
	}
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil || len(page.Commits) != 1 {
		t.Fatalf("page1: %+v err=%v", page, err)
	}
	stats := copyStats()
	if stats.buffered > 2 || stats.copied != 1 {
		t.Fatalf("first page parsed buffered=%d copied=%d, want at most the page and one lookahead", stats.buffered, stats.copied)
	}
	if stats.buffered >= total {
		t.Fatal("first page waited for the rest of the history")
	}
	page2, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	if err != nil || len(page2.Commits) != 1 {
		t.Fatalf("page2: %+v err=%v", page2, err)
	}
	if page2.Commits[0].SHA == page.Commits[0].SHA {
		t.Fatal("continuation replayed the first row")
	}
	again := copyStats()
	id := strings.Split(*page.NextCursor, "|")[2]
	if again.id != id || again.id != stats.id {
		t.Fatalf("continuation walk %s, cursor %s, first %s", again.id, id, stats.id)
	}
	if again.pos != 1 || again.copied != 1 || again.buffered <= again.copied {
		t.Fatalf("continuation copy = %+v, want position 1 and only this page", again)
	}
}

func TestHistoryWalkRetentionDropsCursor(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	for _, msg := range []string{"keep-1", "keep-2"} {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(msg+"\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", msg)
	}
	prev := historyWalkCap
	historyWalkCap = 2
	t.Cleanup(func() { historyWalkCap = prev })

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	first, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: "keep"})
	if err != nil || first.NextCursor == nil {
		t.Fatalf("first: %+v err=%v", first, err)
	}
	if _, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: "eep"}); err != nil {
		t.Fatal(err)
	}
	if _, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: "e"}); err != nil {
		t.Fatal(err)
	}
	_, err = client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: "keep", Cursor: *first.NextCursor})
	requireHistoryExpired(t, err)
	if len(walksForRepo(dir)) > historyWalkCap {
		t.Fatalf("retained %d walks, cap %d", len(walksForRepo(dir)), historyWalkCap)
	}
}

func TestHistoryWalkNotCachedUnderStaleFingerprint(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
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

	var oldFp string
	moved := false
	prev := historyAroundWalk
	historyAroundWalk = func() {
		if moved {
			return
		}
		moved = true
		historySnapMu.Lock()
		oldFp = historySnaps[historyRepoKey(dir)].snap.fp
		historySnapMu.Unlock()
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("three\n"), 0o644); err != nil {
			t.Errorf("write: %v", err)
			return
		}
		git("add", "f.txt")
		git("commit", "-m", "three")
	}
	t.Cleanup(func() { historyAroundWalk = prev })

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	page, err := client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if oldFp == "" {
		t.Fatal("walk started before a snapshot fingerprint existed")
	}
	if page.SnapshotSize == 2 {
		for _, commit := range page.Commits {
			if commit.MessageSummary == "three" {
				t.Fatal("returned the newer walk under the fingerprint from before the ref change")
			}
		}
	}
	for _, walk := range walksForRepo(dir) {
		if walk.fp == oldFp {
			t.Fatalf("cached walk %s under fingerprint %s from before the ref change", walk.id, oldFp)
		}
	}
	again, err := client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if again.SnapshotSize != 3 {
		t.Fatalf("snapshot size = %d, want 3", again.SnapshotSize)
	}
}

func TestHistoryWalkKeyIgnoresNewlinePlacement(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("a\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "alpha")

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	left := HistoryPageOptions{Limit: 1, Query: "a\nb", Author: "c"}
	right := HistoryPageOptions{Limit: 1, Query: "a", Author: "b\nc"}
	if _, err := client.CommitLogPage(ctx, dir, left); err != nil {
		t.Fatal(err)
	}
	if _, err := client.CommitLogPage(ctx, dir, right); err != nil {
		t.Fatal(err)
	}
	var got []historyLogWalkKey
	for _, walk := range walksForRepo(dir) {
		if walk.query == left.Query || walk.query == right.Query {
			got = append(got, walk.key)
		}
	}
	if len(got) != 2 || got[0] == got[1] {
		t.Fatalf("filters that differ by newline placement shared a cache entry: %+v", got)
	}
}

func TestHistoryCursorRejectsDifferentFilter(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	for _, msg := range []string{"keep-old", "keep-new"} {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(msg+"\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", msg)
	}
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	kept, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: "keep"})
	if err != nil || kept.NextCursor == nil || kept.Commits[0].MessageSummary != "keep-new" {
		t.Fatalf("keep page: %+v err=%v", kept, err)
	}
	_, err = client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: "k", Cursor: *kept.NextCursor})
	requireHistoryExpired(t, err)
	plain, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: "k"})
	if err != nil || len(plain.Commits) != 1 || plain.Commits[0].MessageSummary != "keep-new" {
		t.Fatalf("other filter started at %+v, want keep-new", plain.Commits)
	}
}

func TestCommitLogPageKeepsOutputAfterGitExits(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	const total = 20
	for i := 0; i < total; i++ {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(fmt.Sprintf("%d\n", i)), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", fmt.Sprintf("c%02d", i))
	}
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil || len(page.Commits) != 1 {
		t.Fatalf("page1: %+v err=%v", page, err)
	}
	time.Sleep(oscommands.DrainJoinGrace + time.Second)
	var got []string
	got = append(got, page.Commits[0].MessageSummary)
	cursor := *page.NextCursor
	for pageN := 0; pageN < total; pageN++ {
		next, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 5, Cursor: cursor})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		if len(next.Commits) == 0 {
			t.Fatal("continuation was truncated to the commits already buffered")
		}
		for _, commit := range next.Commits {
			got = append(got, commit.MessageSummary)
		}
		if !next.HasMore {
			break
		}
		cursor = *next.NextCursor
	}
	if len(got) != total {
		t.Fatalf("after Git exited, history has %d commits, want %d (%v)", len(got), total, got)
	}
}

func TestHistoryWalkDelayedStartDoesNotPublishOldCount(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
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

	var oldFp string
	var hookErr error
	moved := false
	prev := historyBeforeGitStart
	historyBeforeGitStart = func() {
		if moved {
			return
		}
		moved = true
		historySnapMu.Lock()
		oldFp = historySnaps[historyRepoKey(dir)].snap.fp
		historySnapMu.Unlock()
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("three\n"), 0o644); err != nil {
			hookErr = err
			return
		}
		add := exec.Command("git", "add", "f.txt")
		add.Dir = dir
		if out, err := add.CombinedOutput(); err != nil {
			hookErr = fmt.Errorf("add: %v\n%s", err, out)
			return
		}
		commit := exec.Command("git", "commit", "-m", "three")
		commit.Dir = dir
		if out, err := commit.CombinedOutput(); err != nil {
			hookErr = fmt.Errorf("commit: %v\n%s", err, out)
		}
	}
	t.Cleanup(func() { historyBeforeGitStart = prev })

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	page, err := client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1})
	if hookErr != nil {
		t.Fatal(hookErr)
	}
	if err != nil {
		t.Fatal(err)
	}
	if oldFp == "" {
		t.Fatal("Git started before the delaying hook")
	}
	if page.SnapshotSize == 2 {
		t.Fatal("returned the old count after Git started late")
	}
	for _, commit := range page.Commits {
		if commit.MessageSummary == "three" && page.SnapshotSize < 3 {
			t.Fatal("returned the new tip under the old count")
		}
	}
	for _, walk := range walksForRepo(dir) {
		if walk.fp == oldFp {
			t.Fatalf("cached walk %s under the fingerprint from before Git started", walk.id)
		}
	}
}

func TestCommitLogPageCancelLeavesWalkUsable(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	for i := 0; i < 5; i++ {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(fmt.Sprintf("%d\n", i)), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", fmt.Sprintf("c%d", i))
	}
	stopGate := blockStdoutAfter(2)
	t.Cleanup(func() {
		stopGate()
		historyOnReadWait = nil
	})
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	page, err := client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil {
		t.Fatalf("page1: %+v err=%v", page, err)
	}
	walks := walksForRepo(dir)
	if len(walks) != 1 || walks[0].stdout.release == nil {
		t.Fatal("walk writer was not blocked")
	}
	waited := make(chan struct{})
	var once sync.Once
	historyOnReadWait = func() {
		once.Do(func() { close(waited) })
	}
	ctx, cancel := context.WithCancel(context.Background())
	errCh := make(chan error, 1)
	go func() {
		_, callErr := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
		errCh <- callErr
	}()
	select {
	case <-waited:
	case <-time.After(5 * time.Second):
		t.Fatal("canceled page was not blocked reading stdout")
	}
	cancel()
	select {
	case callErr := <-errCh:
		if !errors.Is(callErr, context.Canceled) {
			t.Fatalf("canceled page returned %v", callErr)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("canceled page stayed blocked")
	}
	close(walks[0].stdout.release)
	next, err := client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	if err != nil || len(next.Commits) != 1 || next.Commits[0].SHA == page.Commits[0].SHA {
		t.Fatalf("saved walk was not usable after cancel: %+v err=%v", next.Commits, err)
	}
}

func TestHistoryWalkEvictionUnblocksWriter(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	for i := 0; i < 4; i++ {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(fmt.Sprintf("%d\n", i)), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", fmt.Sprintf("c%d", i))
	}
	other := t.TempDir()
	gitOther := historyGit(t, other)
	gitOther("init", "-b", "main")
	gitOther("config", "user.name", "Test User")
	gitOther("config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(other, "f.txt"), []byte("o\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	gitOther("add", "f.txt")
	gitOther("commit", "-m", "other")

	prevCap := historyWalkCap
	historyWalkCap = 1
	stopGate := blockStdoutAfter(2)
	t.Cleanup(func() {
		historyWalkCap = prevCap
		stopGate()
	})
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	if _, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1}); err != nil {
		t.Fatal(err)
	}
	walks := walksForRepo(dir)
	if len(walks) != 1 {
		t.Fatalf("walks = %d", len(walks))
	}
	blocked := walks[0]
	if _, err := client.CommitLogPage(ctx, other, HistoryPageOptions{Limit: 1}); err != nil {
		t.Fatal(err)
	}
	select {
	case <-blocked.doneCh:
	default:
		t.Fatal("eviction left the stream writer blocked")
	}
}

func TestCommitLogPageCancelWhileWaitingForWalkLock(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	for i := 0; i < 4; i++ {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(fmt.Sprintf("%d\n", i)), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", fmt.Sprintf("c%d", i))
	}
	stopGate := blockStdoutAfter(1)
	inRead := make(chan struct{}, 1)
	prevRead := historyOnReadWait
	historyOnReadWait = func() {
		select {
		case inRead <- struct{}{}:
		default:
		}
	}
	t.Cleanup(func() {
		stopGate()
		historyOnReadWait = prevRead
	})
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	pageErr := make(chan error, 1)
	var page domain.CommitPage
	go func() {
		var callErr error
		page, callErr = client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1})
		pageErr <- callErr
	}()
	select {
	case <-inRead:
	case <-time.After(5 * time.Second):
		t.Fatal("first page did not hold the walk during a read")
	}
	walks := walksForRepo(dir)
	if len(walks) != 1 {
		t.Fatalf("walks = %d", len(walks))
	}
	cursor := encodeHistoryCursor(walks[0].fp, walks[0].id, 0, nil)
	lockWait := make(chan struct{})
	var once sync.Once
	prevLock := historyOnLockWait
	historyOnLockWait = func() {
		once.Do(func() { close(lockWait) })
	}
	t.Cleanup(func() { historyOnLockWait = prevLock })
	ctx, cancel := context.WithCancel(context.Background())
	contErr := make(chan error, 1)
	go func() {
		_, callErr := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Cursor: cursor})
		contErr <- callErr
	}()
	select {
	case <-lockWait:
	case <-time.After(5 * time.Second):
		t.Fatal("continuation did not wait for the walk lock")
	}
	cancel()
	select {
	case callErr := <-contErr:
		if !errors.Is(callErr, context.Canceled) {
			t.Fatalf("canceled continuation returned %v", callErr)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("canceled continuation stayed blocked on the walk lock")
	}
	close(walks[0].stdout.release)
	if callErr := <-pageErr; callErr != nil {
		t.Fatal(callErr)
	}
	if page.NextCursor == nil {
		t.Fatal("first page finished without a cursor")
	}
	next, err := client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	if err != nil || len(next.Commits) != 1 {
		t.Fatalf("walk was not usable after the canceled waiter: %+v err=%v", next.Commits, err)
	}
}

func TestHistoryEmptySnapshotDoesNotAdoptNewTip(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	var noted [][]string
	prevNote := historyNoteWalkArgs
	historyNoteWalkArgs = func(args []string) {
		noted = append(noted, append([]string(nil), args...))
	}
	t.Cleanup(func() { historyNoteWalkArgs = prevNote })
	empty, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if len(empty.Commits) != 0 || empty.SnapshotSize != 0 || empty.NextCursor != nil || empty.HasMore {
		t.Fatalf("empty roots returned %+v", empty)
	}
	if len(noted) != 0 {
		t.Fatalf("empty roots started git: %q", noted)
	}

	var refreshed bool
	prev := historyBeforeWalkCheck
	historyBeforeWalkCheck = func() {
		if refreshed {
			return
		}
		refreshed = true
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("three\n"), 0o644); err != nil {
			t.Errorf("write: %v", err)
			return
		}
		add := exec.Command("git", "add", "f.txt")
		add.Dir = dir
		if out, err := add.CombinedOutput(); err != nil {
			t.Errorf("add: %v\n%s", err, out)
			return
		}
		commit := exec.Command("git", "commit", "-m", "three")
		commit.Dir = dir
		if out, err := commit.CombinedOutput(); err != nil {
			t.Errorf("commit: %v\n%s", err, out)
			return
		}
		if _, err := client.historySnapshot(ctx, dir); err != nil {
			t.Errorf("refresh: %v", err)
		}
	}
	t.Cleanup(func() { historyBeforeWalkCheck = prev })
	noted = nil
	dropWalksForRepo(dir)
	page, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if page.SnapshotSize == 0 {
		t.Fatalf("returned a cursor under the empty snapshot: %+v", page)
	}
	for _, commit := range page.Commits {
		if commit.MessageSummary == "three" && page.SnapshotSize == 0 {
			t.Fatal("new tip was returned with the old count of zero")
		}
	}
	if page.SnapshotSize != 1 || len(page.Commits) != 1 || page.Commits[0].MessageSummary != "three" {
		t.Fatalf("page after refresh = %+v size %d", page.Commits, page.SnapshotSize)
	}
	for _, args := range noted {
		for _, arg := range args {
			if arg == "--all" {
				t.Fatalf("empty snapshot fell back to --all: %q", args)
			}
		}
	}
}

func TestCommitLogPageBoundsIdleReadAhead(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	const total = 30
	for i := 0; i < total; i++ {
		if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte(fmt.Sprintf("row-%02d\n", i)), 0o644); err != nil {
			t.Fatal(err)
		}
		git("add", "f.txt")
		git("commit", "-m", fmt.Sprintf("c%02d", i))
	}
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil || len(page.Commits) != 1 {
		t.Fatalf("page1: %+v err=%v", page, err)
	}
	walks := walksForRepo(dir)
	if len(walks) != 1 {
		t.Fatalf("walks = %d", len(walks))
	}
	deadline := time.Now().Add(2 * time.Second)
	pending := walks[0].stdout.pendingRecords()
	for time.Now().Before(deadline) && pending < historyReadAhead {
		time.Sleep(10 * time.Millisecond)
		pending = walks[0].stdout.pendingRecords()
	}
	if pending > historyReadAhead || pending >= total {
		t.Fatalf("idle walk retained %d records, bound is %d", pending, historyReadAhead)
	}
	readBefore := walks[0].bytesRead.Load()
	time.Sleep(oscommands.DrainJoinGrace + time.Second)
	if got := walks[0].bytesRead.Load(); got != readBefore {
		t.Fatalf("idle walk kept reading after the page returned: %d -> %d", readBefore, got)
	}
	if got := walks[0].stdout.pendingRecords(); got > historyReadAhead {
		t.Fatalf("after Git exited, retained %d records", got)
	}
	got := []string{page.Commits[0].MessageSummary}
	cursor := *page.NextCursor
	for pageN := 0; pageN < total; pageN++ {
		next, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 5, Cursor: cursor})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		for _, commit := range next.Commits {
			got = append(got, commit.MessageSummary)
		}
		if !next.HasMore {
			break
		}
		cursor = *next.NextCursor
	}
	if len(got) != total {
		t.Fatalf("unread remainder after exit = %d commits, want %d", len(got), total)
	}
	readAfter := walks[0].bytesRead.Load()
	if readBefore <= 0 || readBefore*2 >= readAfter {
		t.Fatalf("first page read %d bytes of %d; the bounded queue did not stop the pipe read", readBefore, readAfter)
	}
}

type blockingCloser struct {
	entered chan struct{}
	release chan struct{}
	once    sync.Once
}

func (b *blockingCloser) Read([]byte) (int, error) { return 0, io.EOF }
func (b *blockingCloser) Close() error {
	b.once.Do(func() { close(b.entered) })
	<-b.release
	return nil
}

func TestEvictBlockingCloseDoesNotTrapCanceledLookup(t *testing.T) {
	prevHook := historyOnMapLockWait
	t.Cleanup(func() { historyOnMapLockWait = prevHook })

	historyOrdMu.Lock()
	waited := make(chan struct{})
	var once sync.Once
	historyOnMapLockWait = func() {
		once.Do(func() { close(waited) })
	}
	ctx, cancel := context.WithCancel(context.Background())
	errCh := make(chan error, 1)
	go func() {
		_, err := historyLogWalkByID(ctx, "missing")
		errCh <- err
	}()
	select {
	case <-waited:
	case <-time.After(2 * time.Second):
		historyOrdMu.Unlock()
		t.Fatal("lookup did not wait for the global mutex")
	}
	cancel()
	select {
	case err := <-errCh:
		if !errors.Is(err, context.Canceled) {
			historyOrdMu.Unlock()
			t.Fatalf("canceled lookup returned %v", err)
		}
	case <-time.After(500 * time.Millisecond):
		historyOrdMu.Unlock()
		t.Fatal("canceled lookup stayed blocked on the global mutex")
	}
	historyOrdMu.Unlock()

	release := make(chan struct{})
	closer := &blockingCloser{entered: make(chan struct{}), release: release}
	stuck := &historyLogWalk{
		id:         "wblock",
		repo:       "block-repo",
		fp:         "fp",
		stdoutPipe: closer,
		stdout:     newRetainBuf(nil),
		doneCh:     make(chan struct{}),
		started:    make(chan struct{}),
		exitCh:     make(chan walkExit, 1),
		cancel:     func() {},
	}
	close(stuck.started)
	close(stuck.doneCh)
	stuck.used.Store(1)
	fresh := &historyLogWalk{
		id:      "wkeep",
		repo:    "keep-repo",
		fp:      "fp",
		stdout:  newRetainBuf(nil),
		doneCh:  make(chan struct{}),
		started: make(chan struct{}),
		exitCh:  make(chan walkExit, 1),
		cancel:  func() {},
	}
	close(fresh.started)
	close(fresh.doneCh)
	fresh.stdout.Close()
	fresh.used.Store(2)
	prevCap := historyWalkCap
	historyWalkCap = 1
	t.Cleanup(func() {
		select {
		case <-release:
		default:
			close(release)
		}
		historyWalkCap = prevCap
		historyOrdMu.Lock()
		delete(historyLogWalksByID, stuck.id)
		delete(historyLogWalksByKey, historyLogWalkKey{repo: stuck.repo, fp: stuck.fp})
		delete(historyLogWalksByID, fresh.id)
		delete(historyLogWalksByKey, historyLogWalkKey{repo: fresh.repo, fp: fresh.fp})
		historyOrdMu.Unlock()
	})
	historyOrdMu.Lock()
	historyLogWalksByID[stuck.id] = stuck
	historyLogWalksByKey[historyLogWalkKey{repo: stuck.repo, fp: stuck.fp}] = stuck
	historyLogWalksByID[fresh.id] = fresh
	historyLogWalksByKey[historyLogWalkKey{repo: fresh.repo, fp: fresh.fp}] = fresh
	stopped := evictHistoryWalks(fresh.id)
	historyOrdMu.Unlock()
	doneClose := make(chan struct{})
	go func() {
		stopWalks(stopped)
		close(doneClose)
	}()
	select {
	case <-closer.entered:
	case <-time.After(2 * time.Second):
		t.Fatal("eviction did not close the pipe")
	}
	lookCtx, lookCancel := context.WithCancel(context.Background())
	lookCancel()
	started := time.Now()
	_, lookErr := historyLogWalkByID(lookCtx, stuck.id)
	if elapsed := time.Since(started); elapsed > 200*time.Millisecond {
		t.Fatalf("lookup waited %s for pipe Close", elapsed)
	}
	if !errors.Is(lookErr, context.Canceled) {
		t.Fatalf("lookup err = %v, want context.Canceled", lookErr)
	}
	select {
	case <-doneClose:
		t.Fatal("stream join finished while Close was still blocked")
	default:
	}
	close(release)
	select {
	case <-doneClose:
	case <-time.After(2 * time.Second):
		t.Fatal("stream join did not finish after Close unblocked")
	}
}

func TestEvictStuckPipeDoesNotBlockCanceledLookup(t *testing.T) {
	readEnd, writeEnd, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = writeEnd.Close() })
	stuck := &historyLogWalk{
		id:         "wstuck",
		repo:       "stuck-repo",
		fp:         "fp",
		stdoutPipe: readEnd,
		stdout:     newRetainBuf(nil),
		doneCh:     make(chan struct{}),
		started:    make(chan struct{}),
		exitCh:     make(chan walkExit, 1),
		cancel:     func() {},
	}
	close(stuck.started)
	stuck.used.Store(1)
	unblocked := make(chan struct{})
	go func() {
		defer close(stuck.doneCh)
		buf := make([]byte, 1)
		_, _ = readEnd.Read(buf)
		close(unblocked)
		time.Sleep(300 * time.Millisecond)
	}()
	fresh := &historyLogWalk{
		id:      "wfresh",
		repo:    "fresh-repo",
		fp:      "fp",
		stdout:  newRetainBuf(nil),
		doneCh:  make(chan struct{}),
		started: make(chan struct{}),
		exitCh:  make(chan walkExit, 1),
		cancel:  func() {},
	}
	close(fresh.started)
	close(fresh.doneCh)
	fresh.stdout.Close()
	fresh.used.Store(2)

	prev := historyWalkCap
	historyWalkCap = 1
	t.Cleanup(func() {
		historyWalkCap = prev
		historyOrdMu.Lock()
		delete(historyLogWalksByID, stuck.id)
		delete(historyLogWalksByKey, historyLogWalkKey{repo: stuck.repo, fp: stuck.fp})
		delete(historyLogWalksByID, fresh.id)
		delete(historyLogWalksByKey, historyLogWalkKey{repo: fresh.repo, fp: fresh.fp})
		historyOrdMu.Unlock()
	})
	historyOrdMu.Lock()
	historyLogWalksByID[stuck.id] = stuck
	historyLogWalksByKey[historyLogWalkKey{repo: stuck.repo, fp: stuck.fp}] = stuck
	historyLogWalksByID[fresh.id] = fresh
	historyLogWalksByKey[historyLogWalkKey{repo: fresh.repo, fp: fresh.fp}] = fresh
	stopped := evictHistoryWalks(fresh.id)
	historyOrdMu.Unlock()
	// Production closes evicted pipes after releasing the walk lock.
	for _, walk := range stopped {
		if walk != nil {
			walk.beginStop()
		}
	}

	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	started := time.Now()
	_, lookErr := historyLogWalkByID(ctx, stuck.id)
	if elapsed := time.Since(started); elapsed > 200*time.Millisecond {
		t.Fatalf("canceled lookup blocked for %s", elapsed)
	}
	if !errors.Is(lookErr, context.Canceled) {
		t.Fatalf("lookup err = %v, want context.Canceled", lookErr)
	}
	select {
	case <-unblocked:
	case <-time.After(2 * time.Second):
		t.Fatal("closing the native pipe did not unblock the stream")
	}
	joinWalks(stopped)
	select {
	case <-stuck.doneCh:
	default:
		t.Fatal("stream join did not finish after the pipes were closed")
	}
}

func TestProductionWalkDoesNotTouchTestGate(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("one\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "one")
	historyTestGate = 11
	prev := historyConfigureStdout
	historyConfigureStdout = nil
	t.Cleanup(func() {
		historyTestGate = 0
		historyConfigureStdout = prev
	})
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	if _, err := client.CommitLogPage(context.Background(), dir, HistoryPageOptions{Limit: 1}); err != nil {
		t.Fatal(err)
	}
	if historyTestGate != 11 {
		t.Fatalf("production reset the test gate to %d", historyTestGate)
	}
	walks := walksForRepo(dir)
	if len(walks) != 1 || walks[0].stdout.blockAfter != 0 {
		t.Fatal("production applied a test writer gate")
	}
}

func blockStdoutAfter(n int) func() {
	prev := historyConfigureStdout
	historyConfigureStdout = func(b *retainBuf) {
		b.blockAfter = n
		b.release = make(chan struct{})
	}
	return func() { historyConfigureStdout = prev }
}

func historyGit(t *testing.T, dir string) func(args ...string) {
	t.Helper()
	return func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
}

func copyStats() historyCopyStats {
	historyCopyMu.Lock()
	defer historyCopyMu.Unlock()
	return historyCopy
}

func dropWalksForRepo(repo string) {
	key := historyRepoKey(repo)
	historyOrdMu.Lock()
	var stopped []*historyLogWalk
	for id, walk := range historyLogWalksByID {
		if walk.repo == key {
			delete(historyLogWalksByID, id)
			delete(historyLogWalksByKey, walk.key)
			stopped = append(stopped, walk)
		}
	}
	historyOrdMu.Unlock()
	stopWalks(stopped)
}

func walksForRepo(repo string) []*historyLogWalk {
	key := historyRepoKey(repo)
	historyOrdMu.Lock()
	defer historyOrdMu.Unlock()
	var out []*historyLogWalk
	for _, walk := range historyLogWalksByID {
		if walk.repo == key {
			out = append(out, walk)
		}
	}
	return out
}

func requireHistoryExpired(t *testing.T, err error) {
	t.Helper()
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr.Code != errcodes.GitHistoryCursorExpired {
		t.Fatalf("err = %v, want cursor expired", err)
	}
}

func TestHistorySearchReplacementPreservesMainCursor(t *testing.T) {
	dir := t.TempDir()
	git := historyGit(t, dir)
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	for i := 0; i < 4; i++ {
		git("commit", "--allow-empty", "-m", fmt.Sprintf("abcdefgh %d", i))
	}
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	main := &HistorySession{}
	defer main.Close()
	opts := HistoryPageOptions{Limit: 1, Session: main}
	first, err := client.CommitLogPage(ctx, dir, opts)
	if err != nil || first.NextCursor == nil {
		t.Fatalf("first %+v, %v", first, err)
	}
	for _, q := range "abcdefgh" {
		search := &HistorySession{}
		if _, err := client.CommitLogPage(ctx, dir, HistoryPageOptions{Limit: 1, Query: string(q), Session: search}); err != nil {
			t.Fatal(err)
		}
		search.Close()
		if kept := len(walksForRepo(dir)); kept != 1 {
			t.Fatalf("retained %d walks after search close", kept)
		}
	}
	opts.Cursor = *first.NextCursor
	seen := map[string]bool{first.Commits[0].SHA: true}
	for i := 0; i < 2; i++ {
		more, err := client.CommitLogPage(ctx, dir, opts)
		if err != nil || len(more.Commits) != 1 || seen[more.Commits[0].SHA] || more.NextCursor == nil {
			t.Fatalf("page %d: %+v %v", i, more, err)
		}
		seen[more.Commits[0].SHA] = true
		opts.Cursor = *more.NextCursor
	}
	git("commit", "--allow-empty", "-m", "ref moved")
	_, err = client.CommitLogPage(ctx, dir, opts)
	requireHistoryExpired(t, err)
}
