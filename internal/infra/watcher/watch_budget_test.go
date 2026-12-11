package watcher

import (
	"bytes"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"time"
)

func TestCollectWatchDirsHonorsBudget(t *testing.T) {
	root := t.TempDir()
	for _, name := range []string{"a", "b", "c", "d"} {
		if err := os.MkdirAll(filepath.Join(root, name), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.MkdirAll(filepath.Join(root, "a", "deep"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(root, ".git", "refs", "heads"), 0o755); err != nil {
		t.Fatal(err)
	}

	prev := worktreeWatchBudget
	worktreeWatchBudget = 2
	t.Cleanup(func() { worktreeWatchBudget = prev })

	var logBuf bytes.Buffer
	prevLogger := slog.Default()
	slog.SetDefault(slog.New(slog.NewTextHandler(&logBuf, &slog.HandlerOptions{Level: slog.LevelWarn})))
	t.Cleanup(func() { slog.SetDefault(prevLogger) })

	matcher := loadIgnoreMatcher(root)
	if len(matcher.dirs) < 5 {
		t.Fatalf("discovered %d dirs, want at least 5", len(matcher.dirs))
	}
	targets, worktreeDirs := collectWatchDirs(root, matcher)
	if len(worktreeDirs) != 2 {
		t.Fatalf("watched worktree dirs = %d, want budget 2", len(worktreeDirs))
	}
	for dir := range worktreeDirs {
		if watchDirDepth(root, dir) != 1 {
			t.Fatalf("budget should prefer shallow dirs first, got %q", dir)
		}
	}
	optional := 0
	for _, target := range targets {
		if _, ok := worktreeDirs[target]; ok {
			optional++
		}
	}
	if optional != 2 {
		t.Fatalf("optional targets = %d, want 2", optional)
	}
	if !strings.Contains(logBuf.String(), "worktree watch budget reached") {
		t.Fatalf("expected budget warning, log=%q", logBuf.String())
	}
}

func TestOptionalWatchSkipLogsQuotaErrors(t *testing.T) {
	var logBuf bytes.Buffer
	prevLogger := slog.Default()
	slog.SetDefault(slog.New(slog.NewTextHandler(&logBuf, &slog.HandlerOptions{Level: slog.LevelWarn})))
	t.Cleanup(func() { slog.SetDefault(prevLogger) })

	logOptionalWatchSkip("/repo", "/repo/nested", syscall.ENOSPC)
	if !strings.Contains(logBuf.String(), "filesystem watch quota exhausted") {
		t.Fatalf("expected quota warning, log=%q", logBuf.String())
	}
}

func TestWatchBudgetStillNotifiesShallowEdits(t *testing.T) {
	root := t.TempDir()
	if err := os.MkdirAll(filepath.Join(root, ".git", "refs", "heads"), 0o755); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"keep", "skip"} {
		if err := os.MkdirAll(filepath.Join(root, name), 0o755); err != nil {
			t.Fatal(err)
		}
	}

	prev := worktreeWatchBudget
	worktreeWatchBudget = 1
	t.Cleanup(func() { worktreeWatchBudget = prev })

	w := NewRepoWatcher(20 * time.Millisecond)
	t.Cleanup(func() { _ = w.Close() })
	changes := make(chan struct{}, 4)
	if err := w.Watch(root, func() {
		select {
		case changes <- struct{}{}:
		default:
		}
	}); err != nil {
		t.Fatal(err)
	}

	tracked := filepath.Join(root, "tracked.txt")
	// Windows arms the directory read asynchronously after registration.
	deadline := time.After(3 * time.Second)
	ticker := time.NewTicker(100 * time.Millisecond)
	defer ticker.Stop()
	for {
		if err := os.WriteFile(tracked, []byte(time.Now().String()), 0o644); err != nil {
			t.Fatal(err)
		}
		select {
		case <-changes:
			return
		case <-ticker.C:
		case <-deadline:
			t.Fatal("expected notification for root-level edit under watch budget")
		}
	}
}

func TestIsWatchQuotaError(t *testing.T) {
	if !isWatchQuotaError(syscall.ENOSPC) || !isWatchQuotaError(syscall.EMFILE) {
		t.Fatal("expected ENOSPC/EMFILE to count as quota errors")
	}
	if isWatchQuotaError(os.ErrNotExist) {
		t.Fatal("ErrNotExist must not count as a quota error")
	}
}
