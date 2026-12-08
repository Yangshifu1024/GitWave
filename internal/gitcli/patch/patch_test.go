package patch_test

import (
	"errors"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
)

func TestParseUnifiedDiffMultiHunkRenameAndBinary(t *testing.T) {
	raw := strings.Join([]string{
		"diff --git a/old.txt b/new.txt",
		"similarity index 90%",
		"rename from old.txt",
		"rename to new.txt",
		"index 1111111..2222222 100644",
		"--- a/old.txt",
		"+++ b/new.txt",
		"@@ -1,3 +1,4 @@",
		" line1",
		"-line2",
		"+line2_edited",
		"+line2_extra",
		" line3",
		"@@ -10,2 +11,1 @@",
		" line10",
		"-line11",
		"diff --git a/img.png b/img.png",
		"index 0000000..3333333 100644",
		"Binary files /dev/null and b/img.png differ",
		"",
	}, "\n")

	files, err := patch.ParseUnifiedDiff([]byte(raw))
	if err != nil {
		t.Fatalf("ParseUnifiedDiff: %v", err)
	}
	if len(files) != 2 {
		t.Fatalf("got %d files, want 2", len(files))
	}

	f0 := files[0]
	if f0.Path != "new.txt" || f0.Additions != 2 || f0.Deletions != 2 || len(f0.Hunks) != 2 {
		t.Fatalf("unexpected file[0]: %+v", f0)
	}
	if f0.OldSHA == nil || *f0.OldSHA != "1111111" || f0.NewSHA == nil || *f0.NewSHA != "2222222" {
		t.Fatalf("unexpected SHAs: old=%v new=%v", f0.OldSHA, f0.NewSHA)
	}
	if f0.Hunks[0].Lines[1].Kind != domain.DiffLineRemoved || *f0.Hunks[0].Lines[1].OldLineNo != 2 || f0.Hunks[0].Lines[1].NewLineNo != nil {
		t.Fatalf("unexpected removed line: %+v", f0.Hunks[0].Lines[1])
	}
	if f0.Hunks[0].Lines[2].Kind != domain.DiffLineAdded || f0.Hunks[0].Lines[2].OldLineNo != nil || *f0.Hunks[0].Lines[2].NewLineNo != 2 {
		t.Fatalf("unexpected added line: %+v", f0.Hunks[0].Lines[2])
	}

	f1 := files[1]
	if f1.Path != "img.png" || f1.OldSHA != nil || f1.NewSHA == nil || len(f1.Hunks) != 0 {
		t.Fatalf("unexpected binary file[1]: %+v", f1)
	}
}

func assertPartialUnavailable(t *testing.T, err error) {
	t.Helper()
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr.Code != errcodes.GitPartialUnavailable {
		t.Fatalf("expected %s, got %v", errcodes.GitPartialUnavailable, err)
	}
}

func TestParsePartialSnapshotRejections(t *testing.T) {
	valid := "diff --git a/a.txt b/a.txt\nindex 1111111..2222222 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n-old\n+new\n ctx\n"
	snap, err := patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte(valid))
	if err != nil {
		t.Fatalf("valid snapshot failed: %v", err)
	}

	// Stale token rejection
	_, err = patch.BuildPartialPatch(snap, patch.Selection{Token: "stale", Hunk: 0, Lines: []int{1}})
	assertPartialUnavailable(t, err)

	// New file mode rejection
	newFile := "diff --git a/a.txt b/a.txt\nnew file mode 100644\nindex 0000000..2222222\n--- /dev/null\n+++ b/a.txt\n@@ -0,0 +1 @@\n+hi\n"
	_, err = patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte(newFile))
	assertPartialUnavailable(t, err)

	// Mode change rejection
	modeChange := "diff --git a/a.txt b/a.txt\nold mode 100644\nnew mode 100755\nindex 1111111..2222222 100755\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n"
	_, err = patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte(modeChange))
	assertPartialUnavailable(t, err)

	// No newline at EOF marker rejection
	noNewline := valid + "\\ No newline at end of file\n"
	_, err = patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte(noNewline))
	assertPartialUnavailable(t, err)

	// Binary rejection
	binPatch := "diff --git a/a.txt b/a.txt\nindex 1111111..2222222 100644\nBinary files a/a.txt and b/a.txt differ\n"
	_, err = patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte(binPatch))
	assertPartialUnavailable(t, err)

	// Size > 2 MiB rejection
	huge := make([]byte, patch.MaxPartialPatchBytes+1)
	for i := range huge {
		huge[i] = 'a'
	}
	_, err = patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", huge)
	assertPartialUnavailable(t, err)

	// Non-UTF8 rejection
	_, err = patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte{0xff, 0xfe})
	assertPartialUnavailable(t, err)
}

func TestBuildPartialPatchRecomputesCountsAndOffsets(t *testing.T) {
	raw := strings.Join([]string{
		"diff --git a/a.txt b/a.txt",
		"index 1111111..2222222 100644",
		"--- a/a.txt",
		"+++ b/a.txt",
		"@@ -5,3 +5,4 @@",
		" ctx1",
		"-del1",
		"+add1",
		"+add2",
		" ctx2",
		"",
	}, "\n")

	snap, err := patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte(raw))
	if err != nil {
		t.Fatalf("ParsePartialSnapshot: %v", err)
	}

	// Select only "+add1" (line index 3). Unselected "-del1" (index 2) becomes context.
	builtAddOnly, err := patch.BuildPartialPatch(snap, patch.Selection{
		Token: snap.Preview.Token,
		Hunk:  0,
		Lines: []int{3},
	})
	if err != nil {
		t.Fatalf("BuildPartialPatch addOnly: %v", err)
	}
	if !strings.Contains(builtAddOnly, "@@ -5,3 +5,4 @@\n ctx1\n del1\n+add1\n ctx2\n") {
		t.Fatalf("unexpected addOnly patch:\n%s", builtAddOnly)
	}

	// Pure insertion case with oldCount == 0 when selecting only "+add" from a hunk with no context/deletions
	pureRaw := "diff --git a/a.txt b/a.txt\nindex 1111111..2222222 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -4,0 +5,2 @@\n+x\n+y\n"
	pureSnap, err := patch.ParsePartialSnapshot("/repo/.git", false, "a.txt", []byte(pureRaw))
	if err != nil {
		t.Fatalf("ParsePartialSnapshot pure: %v", err)
	}
	builtPure, err := patch.BuildPartialPatch(pureSnap, patch.Selection{
		Token: pureSnap.Preview.Token,
		Hunk:  0,
		Lines: []int{1},
	})
	if err != nil {
		t.Fatalf("BuildPartialPatch pure: %v", err)
	}
	if !strings.Contains(builtPure, "@@ -4,0 +5,1 @@\n+x\n") {
		t.Fatalf("unexpected pure insertion patch:\n%s", builtPure)
	}
}
