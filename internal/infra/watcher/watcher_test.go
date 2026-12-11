package watcher_test

import (
	"os"
	"path/filepath"
	"sync/atomic"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/infra/watcher"
)

func TestRepoWatcherDebouncesAndRespectsSuppress(t *testing.T) {
	dir := t.TempDir()
	_ = os.MkdirAll(filepath.Join(dir, ".git", "refs", "heads"), 0o755)

	w := watcher.NewRepoWatcher(80 * time.Millisecond)
	defer func() { _ = w.Close() }()

	var count atomic.Int32
	if err := w.Watch(dir, func() {
		count.Add(1)
	}); err != nil {
		t.Fatalf("Watch: %v", err)
	}

	// Suppressed write must NOT fire callback
	w.Suppress(func() {
		_ = os.WriteFile(filepath.Join(dir, "internal.txt"), []byte("x"), 0o644)
	})
	time.Sleep(180 * time.Millisecond)
	if count.Load() != 0 {
		t.Fatalf("expected 0 callbacks during Suppress, got %d", count.Load())
	}

	// External burst of writes coalesces into callback(s)
	for i := range 3 {
		_ = os.WriteFile(filepath.Join(dir, "external.txt"), []byte{byte('a' + i)}, 0o644)
		time.Sleep(15 * time.Millisecond)
	}

	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if count.Load() >= 1 {
			break
		}
		time.Sleep(25 * time.Millisecond)
	}
	if count.Load() == 0 {
		t.Fatal("expected debounced watcher notification after external writes")
	}
}

func TestRepoWatcherIgnoresChmodAndNoisyPaths(t *testing.T) {
	dir := t.TempDir()
	_ = os.MkdirAll(filepath.Join(dir, ".git", "refs", "heads"), 0o755)
	_ = os.MkdirAll(filepath.Join(dir, ".git", "info"), 0o755)
	_ = os.MkdirAll(filepath.Join(dir, ".git", "gk"), 0o755)

	tracked := filepath.Join(dir, "tracked.txt")
	gitIndex := filepath.Join(dir, ".git", "index")
	if err := os.WriteFile(tracked, []byte("init"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(gitIndex, []byte("idx"), 0o644); err != nil {
		t.Fatal(err)
	}

	w := watcher.NewRepoWatcher(40 * time.Millisecond)
	defer func() { _ = w.Close() }()

	var count atomic.Int32
	if err := w.Watch(dir, func() {
		count.Add(1)
	}); err != nil {
		t.Fatalf("Watch: %v", err)
	}

	// Chmod-only events (such as macOS kqueue NOTE_ATTRIB on .git/index) must not trigger callbacks.
	if err := os.Chmod(gitIndex, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Chmod(tracked, 0o600); err != nil {
		t.Fatal(err)
	}

	// Noisy metadata/editor swap/temp files must not trigger callbacks.
	for _, noisy := range []string{
		filepath.Join(dir, ".DS_Store"),
		filepath.Join(dir, "draft.tmp"),
		filepath.Join(dir, ".tracked.txt.swp"),
		filepath.Join(dir, ".tracked.txt.swo"),
		filepath.Join(dir, "tracked.txt~"),
		filepath.Join(dir, ".git", "info", "exclude"),
		filepath.Join(dir, ".git", "gk", "cache"),
		filepath.Join(dir, ".git", "FETCH_HEAD"),
		filepath.Join(dir, ".git", "COMMIT_EDITMSG"),
		filepath.Join(dir, ".git", "ORIG_HEAD"),
	} {
		if err := os.WriteFile(noisy, []byte("noise"), 0o644); err != nil {
			t.Fatal(err)
		}
	}

	time.Sleep(180 * time.Millisecond)
	if got := count.Load(); got != 0 {
		t.Fatalf("expected 0 callbacks for chmod and noisy files, got %d", got)
	}

	// Real content write must still fire.
	if err := os.WriteFile(tracked, []byte("changed"), 0o600); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if count.Load() >= 1 {
			break
		}
		time.Sleep(25 * time.Millisecond)
	}
	if count.Load() == 0 {
		t.Fatal("expected watcher notification after real tracked file write")
	}
}

func TestRepoWatcherRespectsGitignoreGlobalExcludesAndHotReload(t *testing.T) {
	tmp := t.TempDir()
	globalIgnore := filepath.Join(tmp, "global_ignore")
	globalCfg := filepath.Join(tmp, "gitconfig")
	if err := os.WriteFile(globalIgnore, []byte("*.global\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(globalCfg, []byte("[core]\n\texcludesfile = "+filepath.ToSlash(globalIgnore)+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("GIT_CONFIG_GLOBAL", globalCfg)

	dir := filepath.Join(tmp, "repo")
	_ = os.MkdirAll(filepath.Join(dir, ".git", "refs", "heads"), 0o755)
	_ = os.MkdirAll(filepath.Join(dir, ".git", "info"), 0o755)
	_ = os.MkdirAll(filepath.Join(dir, "ignored_dir"), 0o755)
	_ = os.MkdirAll(filepath.Join(dir, "sub"), 0o755)

	if err := os.WriteFile(filepath.Join(dir, ".git", "info", "exclude"), []byte("*.localexc\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, ".gitignore"), []byte("*.log\n!important.log\nignored_dir/\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "sub", ".gitignore"), []byte("*.subign\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	w := watcher.NewRepoWatcher(40 * time.Millisecond)
	defer func() { _ = w.Close() }()

	var count atomic.Int32
	if err := w.Watch(dir, func() {
		count.Add(1)
	}); err != nil {
		t.Fatalf("Watch: %v", err)
	}

	// Writes matching global excludes, .git/info/exclude, root .gitignore, and subdir .gitignore
	// must all be suppressed without firing callbacks.
	for _, ignored := range []string{
		filepath.Join(dir, "a.global"),
		filepath.Join(dir, "sub", "b.localexc"),
		filepath.Join(dir, "debug.log"),
		filepath.Join(dir, "ignored_dir", "out.txt"),
		filepath.Join(dir, "sub", "tmp.subign"),
	} {
		if err := os.WriteFile(ignored, []byte("ignored"), 0o644); err != nil {
			t.Fatal(err)
		}
	}

	time.Sleep(180 * time.Millisecond)
	if got := count.Load(); got != 0 {
		t.Fatalf("expected 0 callbacks for ignored paths, got %d", got)
	}

	// Negated file must still notify.
	if err := os.WriteFile(filepath.Join(dir, "important.log"), []byte("keep"), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) && count.Load() < 1 {
		time.Sleep(20 * time.Millisecond)
	}
	if got := count.Load(); got < 1 {
		t.Fatalf("expected callback for negated !important.log, got %d", got)
	}

	// Editing .gitignore should fire a callback AND hot-reload rules for subsequent writes.
	beforeEdit := count.Load()
	if err := os.WriteFile(filepath.Join(dir, ".gitignore"), []byte("*.log\n!important.log\nignored_dir/\n*.hotgen\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline = time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) && count.Load() <= beforeEdit {
		time.Sleep(20 * time.Millisecond)
	}
	afterEdit := count.Load()
	if afterEdit <= beforeEdit {
		t.Fatalf("expected callback when .gitignore itself changes (before=%d after=%d)", beforeEdit, afterEdit)
	}

	if err := os.WriteFile(filepath.Join(dir, "generated.hotgen"), []byte("noise"), 0o644); err != nil {
		t.Fatal(err)
	}
	time.Sleep(180 * time.Millisecond)
	if got := count.Load(); got != afterEdit {
		t.Fatalf("expected hot-reloaded *.hotgen rule to suppress callback (before=%d after=%d)", afterEdit, got)
	}
}

func TestDeepDirectoryEditsBeforeAndAfterWatch(t *testing.T) {
	root := t.TempDir()
	deep := filepath.Join(root, "src", "feature", "detail")
	if err := os.MkdirAll(deep, 0755); err != nil {
		t.Fatal(err)
	}
	w := watcher.NewRepoWatcher(20 * time.Millisecond)
	t.Cleanup(func() { _ = w.Close() })
	changes := make(chan struct{}, 8)
	if err := w.Watch(root, func() {
		select {
		case changes <- struct{}{}:
		default:
		}
	}); err != nil {
		t.Fatal(err)
	}
	await := func() {
		t.Helper()
		select {
		case <-changes:
		case <-time.After(3 * time.Second):
			t.Fatal("no notification for deep edit")
		}
	}
	write := func(dir string) {
		t.Helper()
		// Windows arms the directory read asynchronously after registration.
		deadline := time.After(3 * time.Second)
		ticker := time.NewTicker(100 * time.Millisecond)
		defer ticker.Stop()
		for {
			if err := os.WriteFile(filepath.Join(dir, "f"), []byte(time.Now().String()), 0600); err != nil {
				t.Fatal(err)
			}
			select {
			case <-changes:
				return
			case <-ticker.C:
			case <-deadline:
				t.Fatal("no notification for deep file")
			}
		}
	}
	write(deep)
	newDir := filepath.Join(deep, "later", "inner")
	if err := os.MkdirAll(newDir, 0755); err != nil {
		t.Fatal(err)
	}
	await()
	write(newDir)
	renamed := filepath.Join(root, "renamed")
	if err := os.Rename(filepath.Join(root, "src"), renamed); err != nil {
		t.Fatal(err)
	}
	await()
	write(filepath.Join(renamed, "feature", "detail", "later", "inner"))
}
