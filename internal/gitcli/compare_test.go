package gitcli_test

import (
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestCompareRefsPinsTreesAndUsesMergeBase(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()
	write := func(name, text string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(text), 0644); err != nil {
			t.Fatal(err)
		}
	}
	commit := func(msg string) { runRawGit(t, dir, "add", "-A"); runRawGit(t, dir, "commit", "-m", msg) }
	write("old name", "one\ntwo\nthree\n")
	commit("base")
	runRawGit(t, dir, "branch", "feature")
	write("only-on-main", "main\n")
	commit("main")
	runRawGit(t, dir, "checkout", "feature")
	runRawGit(t, dir, "mv", "old name", "new[1]")
	write("new[1]", "one\ntwo\nthree\nfour\n")
	write("new1", "literal paths\n")
	commit("rename")
	runRawGit(t, dir, "tag", "-a", "v1", "-m", "release")
	tip := runRawGit(t, dir, "rev-parse", "HEAD")
	two, err := client.CompareRefs(ctx, dir, "main", "v1", false)
	if err != nil || len(two.Files) != 3 {
		t.Fatalf("two-dot %+v %v", two, err)
	}
	three, err := client.CompareRefs(ctx, dir, "main", "v1", true)
	if err != nil || len(three.Files) != 2 || three.Target != tip || three.Base != runRawGit(t, dir, "merge-base", "main", "feature") {
		t.Fatalf("three-dot %+v %v", three, err)
	}
	var rename domain.FileSummary
	for _, f := range three.Files {
		if f.Kind == domain.FileStatusRenamed {
			rename = f
		}
	}
	if rename.OldPath == nil || *rename.OldPath != "old name" || rename.Path != "new[1]" || rename.Additions != 1 {
		t.Fatalf("rename %+v", rename)
	}
	preview, err := client.ComparisonPatch(ctx, dir, three.Base, three.Target, rename)
	if err != nil || len(preview.Diff.Files) != 1 || preview.Diff.Files[0].Additions != 1 {
		t.Fatalf("rename patch %+v %v", preview, err)
	}
	runRawGit(t, dir, "checkout", "main")
	page, err := client.FileHistory(ctx, dir, "new[1]", "", 0)
	if err != nil || len(page.Commits) != 0 {
		t.Fatalf("main history %+v %v", page, err)
	}
	page, err = client.FileHistory(ctx, dir, "new[1]", tip, 0)
	if err != nil || len(page.Commits) != 1 || page.Commits[0].SHA != tip || page.PreviousPath != "old name" {
		t.Fatalf("file history %+v %v", page, err)
	}
}

func TestComparisonPreviewLimitAndCancellation(t *testing.T) {
	dir, client := initTestRepo(t)
	if err := os.WriteFile(filepath.Join(dir, "large.txt"), []byte(strings.Repeat("text line\n", 240000)), 0644); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, dir, "add", ".")
	runRawGit(t, dir, "commit", "-m", "root")
	head := runRawGit(t, dir, "rev-parse", "HEAD")
	f := domain.FileSummary{Path: "large.txt"}
	p, err := client.ComparisonPatch(context.Background(), dir, "", head, f)
	if err != nil || !p.TooLarge || len(p.Diff.Files) != 0 {
		t.Fatalf("expected bounded root patch: %+v %v", p, err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := client.ComparisonPatch(ctx, dir, "", head, f); err == nil {
		t.Fatal("canceled patch returned success")
	}
}

// A single fast-import process builds the history without checking out 10,000 files.
func TestComparisonLargeFileListAndPinnedPathPagination(t *testing.T) {
	dir, c := initTestRepo(t)
	var input strings.Builder
	for i := 0; i <= 101; i++ {
		fmt.Fprintf(&input, "commit refs/heads/main\ncommitter Test <test@example.com> %d +0000\ndata 4\nedit\n", 1000000+i)
		if i == 1 {
			for n := 0; n < 10000; n++ {
				fmt.Fprintf(&input, "M 100644 inline path-%05d\ndata 2\nx\n", n)
			}
		}
		body := strconv.Itoa(i)
		fmt.Fprintf(&input, "M 100644 inline tracked\ndata %d\n%s\n\n", len(body), body)
	}
	cmd := exec.Command("git", "-C", dir, "fast-import", "--quiet")
	cmd.Stdin = strings.NewReader(input.String())
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("fixture: %v: %s", err, out)
	}
	ctx := context.Background()
	comparison, err := c.CompareRefs(ctx, dir, "HEAD~101", "HEAD", false)
	if err != nil || comparison.TooLarge || len(comparison.Files) != 10001 {
		t.Fatalf("files=%d truncated=%v error=%v", len(comparison.Files), comparison.TooLarge, err)
	}
	first, err := c.FileHistory(ctx, dir, "tracked", "", 0)
	if err != nil || !first.More || len(first.Commits) != 100 {
		t.Fatalf("first page len=%d more=%v: %v", len(first.Commits), first.More, err)
	}
	runRawGit(t, dir, "update-ref", "refs/heads/main", runRawGit(t, dir, "rev-parse", "HEAD~100"))
	second, err := c.FileHistory(ctx, dir, "tracked", first.Head, len(first.Commits))
	if err != nil || second.More || len(second.Commits) != 2 {
		t.Fatalf("second page len=%d more=%v: %v", len(second.Commits), second.More, err)
	}
	if second.Commits[0].SHA != runRawGit(t, dir, "rev-parse", first.Head+"~100") {
		t.Fatal("file history moved after branch update")
	}
}
