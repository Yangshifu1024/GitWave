package gitcli

import (
	"bytes"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestInterruptedCheckoutComparesLargeChangeSetInOneGitDiff(t *testing.T) {
	const n = 100_000
	var paths, want bytes.Buffer
	for i := range n {
		name := fmt.Sprintf("dir/%06d.txt", i)
		fmt.Fprintf(&paths, "M%c%s%c", 0, name, 0)
		if i != 0 {
			want.WriteString(literalPathspec(name))
			want.WriteByte(0)
		}
	}
	fake := oscommands.NewFakeRunner()
	match := func(arg string) func(oscommands.CmdSpec) bool {
		return func(s oscommands.CmdSpec) bool { return slices.Contains(s.Args, arg) }
	}
	fake.On(match("read-tree"), oscommands.Result{}, nil)
	fake.On(match("diff-tree"), oscommands.Result{Stdout: paths.Bytes()}, nil)
	fake.On(match("--name-only"), oscommands.Result{Stdout: []byte("dir/000000.txt\x00")}, nil)
	fake.On(match("restore"), oscommands.Result{}, nil)
	c, err := NewClient(ClientOptions{Runner: fake})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = c.Close() })
	if err := c.restoreInterruptedCheckout(t.Context(), t.TempDir(), "original", "attempted"); err != nil {
		t.Fatal(err)
	}
	specs := fake.RecordedSpecs()
	if len(specs) != 4 {
		t.Fatalf("ran %d commands for %d files", len(specs), n)
	}
	got, err := io.ReadAll(specs[3].Stdin)
	if err != nil || !bytes.Equal(got, want.Bytes()) {
		t.Fatalf("restore input differed; bytes=%d, err=%v", len(got), err)
	}
}

func TestInterruptedCheckoutRepairPreservesUserChangesAndIndex(t *testing.T) {
	dir := t.TempDir()
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %s: %v", args, out, err)
		}
		return strings.TrimSpace(string(out))
	}
	write := func(name, content string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(content), 0600); err != nil {
			t.Fatal(err)
		}
	}
	git("init", "-q")
	git("config", "user.name", "Test")
	git("config", "user.email", "test@example.invalid")
	for _, name := range []string{"modified", "user edit", "deleted", "recreated", "unrelated"} {
		write(name, "original")
	}
	git("add", "-A")
	git("commit", "-qm", "original")
	original := git("rev-parse", "HEAD")
	git("rm", "-q", "deleted", "recreated")
	for _, name := range []string{"modified", "user edit", "added"} {
		write(name, "attempted")
	}
	git("add", "-A")
	git("commit", "-qm", "attempted")
	attempted := git("rev-parse", "HEAD")
	// Simulate the index remaining on the original commit after a failed read-tree.
	git("read-tree", original)
	write("user edit", "new user edit")
	write("recreated", "user replacement")
	write("unrelated", "separate edit")
	index := git("write-tree")
	c, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = c.Close() })
	if err := c.restoreInterruptedCheckout(t.Context(), dir, original, attempted); err != nil {
		t.Fatal(err)
	}
	for name, want := range map[string]string{"modified": "original", "user edit": "new user edit", "deleted": "original", "recreated": "user replacement", "unrelated": "separate edit"} {
		got, err := os.ReadFile(filepath.Join(dir, name))
		if err != nil || string(got) != want {
			t.Fatalf("%s: got %q, %v; want %q", name, got, err, want)
		}
	}
	if _, err := os.Lstat(filepath.Join(dir, "added")); !os.IsNotExist(err) {
		t.Fatalf("undo-created file still present: %v", err)
	}
	if got := git("write-tree"); got != index {
		t.Fatalf("user index changed from %s to %s", index, got)
	}
}
