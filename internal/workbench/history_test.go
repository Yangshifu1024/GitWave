package workbench

import (
	"image"
	"image/color"
	"image/png"
	"os"
	"path/filepath"
	"slices"
	"testing"
	"time"

	"gitwave.work/internal/gitcli"

	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/nsgotest"
)

func TestMain(m *testing.M) {
	if gitcli.LocalLFSFilter() || gitcli.LFSPrePush() {
		return
	}
	if gitcli.CredentialHelper(os.Args[1:], os.Stdin, os.Stdout) {
		return
	}
	nsgotest.Main(m)
}

func TestGraphRoutesMergeAcrossPages(t *testing.T) {
	commits := []commit{
		{SHA: "merge", Parents: []string{"main", "branch"}},
		{SHA: "main", Parents: []string{"root"}},
		{SHA: "branch", Lane: 1, Parents: []string{"root"}},
		{SHA: "root"},
	}
	prefix := computeGraph(commits[:2])
	if !prefix[0].stub || len(prefix[0].outgoing) != 0 {
		t.Fatalf("first page: %#v", prefix)
	}
	rows := computeGraph(commits)
	if !slices.Equal(rows[0].outgoing, []int{1}) || !slices.Equal(rows[1].through, []int{1}) ||
		!slices.Equal(rows[2].incoming, []int{1}) || !slices.Equal(rows[3].incoming, []int{0, 1}) {
		t.Fatalf("merge edges: %#v", rows)
	}
}

func TestNativeHistoryKeepsDetailsWhenDiffFails(t *testing.T) {
	repo, git := historyRepository(t)
	if err := os.WriteFile(filepath.Join(repo, "tracked.txt"), []byte("content\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	git("", "add", ".")
	git("", "commit", "-m", "Readable commit")
	tree := git("", "rev-parse", "HEAD^{tree}")
	if err := os.Rename(filepath.Join(repo, ".git", "objects", tree[:2], tree[2:]), filepath.Join(t.TempDir(), "tree")); err != nil {
		t.Fatal(err)
	}
	app := nsgotest.Start(t, func(cx *core.Scope) core.Node {
		w := newWorkbench(cx)
		w.open(repo)
		return w.view()
	}, nsgotest.Size(1200, 800), nsgotest.Environment(core.Environment{
		OS: core.OSMacOS, Idiom: core.IdiomDesktop, Locale: "en",
	}))
	const timeout = 5 * time.Second
	app.WaitFor("label:/Readable commit/", timeout)
	app.Press("label:/Readable commit/")
	app.WaitFor("text:/read changed files/", timeout)
	app.WaitFor("id:commit-header", timeout)
}

func TestNativeHistoryOpensReferenceBadgesAndPreservesTheSelectedCommit(t *testing.T) {
	repo, git := historyRepository(t)
	git("", "commit", "--allow-empty", "-m", "Reference base")
	git("", "commit", "--allow-empty", "-m", "Reference tip")
	head := git("", "rev-parse", "HEAD")
	git("", "remote", "add", "team/shared", "https://example.invalid/gitwave.git")
	git("", "update-ref", "refs/remotes/team/shared/main", head)
	git("", "update-ref", "refs/remotes/team/shared/feature/other", head)
	tag := "release-name-for-reference-badges"
	git("", "tag", tag)

	app := refTestApp(t, repo)
	tip := "label:/^Reference tip,/"
	app.WaitFor(tip+" >> label:Reference "+tag, refTestTimeout)
	app.Find(tip + " >> text:+2")
	app.WaitFor("text:End of history · 2 commits", refTestTimeout)
	app.Press("label:/^Reference base,/")
	app.WaitFor("id:commit-header >> text:Reference base", refTestTimeout)
	app.Press(tip + " >> id:history-refs-more")
	dialog := "id:history-refs-dialog"
	app.WaitFor(dialog+" >> label:Reference main", refTestTimeout)
	app.Find(dialog + " >> label:Reference team/shared/feature/other")
	if app.Exists(dialog+" >> label:Reference team/shared/main") || app.Find(tip).Props.Selected {
		t.Fatal("folded remote ref was shown or opening the refs selected its commit")
	}
	app.Screenshot("history-reference-badges")
	app.RightClick(dialog + " >> label:Reference " + tag)
	app.ChoosePopup("Delete tag")
	app.WaitForGone(dialog, refTestTimeout)
	app.WaitFor("id:ref-dialog", refTestTimeout)
	app.Press("label:Cancel")
	app.WaitForGone("id:ref-dialog", refTestTimeout)
	if got := git("", "tag", "--list", tag); got != tag {
		t.Fatalf("cancel should retain the tag, got %q", got)
	}
	app.WaitFor("id:commit-header >> text:Reference tip", refTestTimeout)
	app.Screenshot("history-reference-row")
}

func TestNativeHistoryOpensCommitAndSwitchesFiles(t *testing.T) {
	repo, runGit := historyRepository(t)
	git := func(args ...string) { runGit("", args...) }
	put := func(name, text string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(repo, name), []byte(text+"\n"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	putImage := func(red uint8) {
		t.Helper()
		file, err := os.Create(filepath.Join(repo, "sample.png"))
		if err != nil {
			t.Fatal(err)
		}
		defer file.Close()
		picture := image.NewRGBA(image.Rect(0, 0, 16, 16))
		picture.SetRGBA(0, 0, color.RGBA{R: red, A: 255})
		if err := png.Encode(file, picture); err != nil {
			t.Fatal(err)
		}
	}
	git("config", "commit.gpgsign", "false")
	put("a.txt", "before")
	put("b.txt", "before")
	putImage(30)
	git("add", ".")
	git("commit", "-m", "Initial version")
	git("switch", "-c", "feature/docs")
	put("README.md", "# Example repository")
	git("add", ".")
	git("commit", "-m", "Add repository documentation")
	git("switch", "main")
	git("merge", "--no-ff", "feature/docs", "-m", "Merge feature/docs")
	put("a.txt", "first file")
	put("b.txt", "second file")
	putImage(90)
	git("add", ".")
	git("commit", "-m", "Change two files")

	onTarget := os.Getenv("NSGO_TEST_TARGET") != ""
	app := nsgotest.Start(t, func(cx *core.Scope) core.Node {
		w := newWorkbench(cx)
		if onTarget {
			w.open(repo)
		}
		return w.view()
	}, nsgotest.Size(1200, 800), nsgotest.Environment(core.Environment{
		OS: core.OSMacOS, Idiom: core.IdiomDesktop, Locale: "en",
	}))
	const timeout = 5 * time.Second
	titlebar := app.Find("id:custom-titlebar")
	if titlebar.Frame.Size.Height != titleBarHeight || titlebar.Props.WindowDrag != core.WindowDragOn {
		t.Fatalf("title bar height or drag region diverged: %+v", titlebar.Frame)
	}
	if !onTarget {
		app.PickDirectories = func(nsgotest.DirectoryPick) []core.Directory {
			return []core.Directory{{Name: "test repo", Path: repo}}
		}
		app.Press("id:workspace-selector")
		app.ChoosePopup("Add local repository")
	}
	tabs := app.WaitFor("id:repository-tabs", timeout)
	if tabs.Frame.Size.Width >= 400 || tabs.Frame.Size.Height < 32 {
		t.Fatalf("repository list should be contained in the sidebar: %+v", tabs.Frame)
	}
	app.WaitFor("label:/Change two files/", timeout)
	app.Press("label:/Change two files/")
	app.WaitFor("text:first file", timeout)
	app.Press("label:b.txt")
	app.WaitFor("text:second file", timeout)
	divider := app.Find("id:resize-history-files").Frame
	if divider.Size.Width != 5 {
		t.Fatalf("History file divider width = %v", divider.Size.Width)
	}
	app.Focus("id:resize-history-files")
	app.Key("right")
	if after := app.Find("id:resize-history-files").Frame; after.Origin.X <= divider.Origin.X {
		t.Fatalf("keyboard resize did not move the divider: %+v → %+v", divider, after)
	}
	app.Key("home")
	if app.Exists("text:first file") {
		t.Fatal("switching files left the previous patch visible")
	}
	app.Press("Switch to split view")
	app.WaitFor("text:second file", timeout)
	app.WaitFor("text:before", timeout)
	app.Screenshot("native-history-split")
	app.Press("label:sample.png")
	app.WaitFor("role:image Old", timeout)
	app.WaitFor("role:image New", timeout)
}

func TestNativeHistoryFolderIndentAndDisclosure(t *testing.T) {
	dir, git := historyRepository(t)
	for _, name := range []string{"README.md", "docs/nested/first.txt", "src/other.txt"} {
		target := filepath.Join(dir, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(target), 0755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(target, []byte(name+"\n"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	git("", "add", ".")
	git("", "commit", "-m", "Nested file tree")
	app := refTestApp(t, dir)
	app.WaitFor("label:/^Nested file tree,/", refTestTimeout)
	app.Press("label:/^Nested file tree,/")
	const leaf = "label:docs/nested/first.txt"
	app.WaitFor(leaf, refTestTimeout)
	root := app.Find("label:docs").Bounds()
	child := app.Find("label:docs/nested").Bounds()
	if child.Origin.X-root.Origin.X != 12 || app.Find(leaf).Bounds().Origin.X-child.Origin.X != 12 {
		t.Fatal("expected 12 points of indentation per directory level")
	}
	if app.Exists("label:src/other.txt") {
		t.Fatal("unselected directory started expanded")
	}
	app.Press("label:Collapse all folders")
	app.WaitForGone(leaf, refTestTimeout)
	app.Press("label:Expand all folders")
	app.WaitFor("label:src/other.txt", refTestTimeout)
	if !app.Find(leaf).Props.Selected {
		t.Fatal("disclosure changed the selected diff")
	}
}
