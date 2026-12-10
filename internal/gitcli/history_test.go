package gitcli_test

import (
	"context"
	"io"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

type recordingRunner struct {
	inner oscommands.CmdRunner
	mu    sync.Mutex
	calls [][]string
}

func (r *recordingRunner) Run(ctx context.Context, spec oscommands.CmdSpec) (oscommands.Result, error) {
	r.mu.Lock()
	r.calls = append(r.calls, append([]string(nil), spec.Args...))
	r.mu.Unlock()
	return r.inner.Run(ctx, spec)
}

func (r *recordingRunner) RunStream(ctx context.Context, spec oscommands.CmdSpec, stdout, stderr io.Writer) (int, error) {
	r.mu.Lock()
	r.calls = append(r.calls, append([]string(nil), spec.Args...))
	r.mu.Unlock()
	return r.inner.RunStream(ctx, spec, stdout, stderr)
}

func (r *recordingRunner) Start(ctx context.Context, spec oscommands.CmdSpec) (*oscommands.StartedCmd, error) {
	r.mu.Lock()
	r.calls = append(r.calls, append([]string(nil), spec.Args...))
	r.mu.Unlock()
	return r.inner.Start(ctx, spec)
}

func (r *recordingRunner) snapshot() [][]string {
	r.mu.Lock()
	defer r.mu.Unlock()
	out := make([][]string, len(r.calls))
	for i, args := range r.calls {
		out[i] = append([]string(nil), args...)
	}
	return out
}

func hasArg(args []string, want string) bool {
	for _, arg := range args {
		if arg == want {
			return true
		}
	}
	return false
}

func countCalls(calls [][]string, pred func([]string) bool) int {
	n := 0
	for _, args := range calls {
		if pred(args) {
			n++
		}
	}
	return n
}

func isShowRef(args []string) bool {
	return hasArg(args, "show-ref")
}

func isHeadRevParse(args []string) bool {
	return hasArg(args, "rev-parse") && hasArg(args, "--verify") && hasArg(args, "HEAD")
}

func isRevListCount(args []string) bool {
	return hasArg(args, "rev-list") && hasArg(args, "--count")
}

func isHistoryLog(args []string) bool {
	return hasArg(args, "log") && hasArg(args, "--topo-order")
}

func hasSkip(args []string) bool {
	for _, arg := range args {
		if arg == "--skip" || strings.HasPrefix(arg, "--skip=") {
			return true
		}
	}
	return false
}

func newRecordingClient(t *testing.T) (*gitcli.GitClient, *recordingRunner) {
	t.Helper()
	rec := &recordingRunner{inner: oscommands.NewExecRunner()}
	client, err := gitcli.NewClient(gitcli.ClientOptions{Runner: rec})
	if err != nil {
		t.Fatalf("NewClient: %v", err)
	}
	t.Cleanup(func() { _ = client.Close() })
	return client, rec
}

func gitEnv(date string) []string {
	env := make([]string, 0, len(os.Environ())+2)
	for _, entry := range os.Environ() {
		if strings.HasPrefix(entry, "GIT_AUTHOR_DATE=") || strings.HasPrefix(entry, "GIT_COMMITTER_DATE=") {
			continue
		}
		env = append(env, entry)
	}
	if date != "" {
		env = append(env, "GIT_AUTHOR_DATE="+date, "GIT_COMMITTER_DATE="+date)
	}
	return env
}

func gitAt(t *testing.T, dir, date string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = gitEnv(date)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v failed in %s: %v\n%s", args, dir, err, out)
	}
}

func initDatedRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	gitAt(t, dir, "", "init", "-b", "main")
	gitAt(t, dir, "", "config", "user.name", "Test User")
	gitAt(t, dir, "", "config", "user.email", "test@example.com")
	gitAt(t, dir, "", "config", "core.autocrlf", "false")
	return dir
}

func writeCommitAt(t *testing.T, dir, file, contents, msg, date string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(dir, file), []byte(contents), 0o644); err != nil {
		t.Fatal(err)
	}
	gitAt(t, dir, "", "add", file)
	gitAt(t, dir, date, "commit", "-m", msg)
}

func TestCommitLogPageSecondPageDoesNotReplay(t *testing.T) {
	dir := initDatedRepo(t)
	for i, msg := range []string{"one", "two", "three", "four"} {
		writeCommitAt(t, dir, "f.txt", msg+"\n", msg, "")
		if i == 3 {
			gitAt(t, dir, "", "tag", "-a", "v1", "-m", "newest", "HEAD")
		}
	}

	client, rec := newRecordingClient(t)
	ctx := context.Background()
	page1, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 2})
	if err != nil {
		t.Fatalf("page1: %v", err)
	}
	if len(page1.Commits) != 2 || !page1.HasMore || page1.NextCursor == nil {
		t.Fatalf("page1: %+v", page1)
	}
	afterFirst := rec.snapshot()
	showRef := countCalls(afterFirst, isShowRef)
	headParse := countCalls(afterFirst, isHeadRevParse)
	revCount := countCalls(afterFirst, isRevListCount)
	if showRef != 1 || headParse != 1 || revCount != 1 {
		t.Fatalf("first page rebuilt snapshot show-ref=%d rev-parse=%d rev-list=%d", showRef, headParse, revCount)
	}

	page2, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 2, Cursor: *page1.NextCursor})
	if err != nil {
		t.Fatalf("page2: %v", err)
	}
	if len(page2.Commits) != 2 || page2.HasMore || page2.NextCursor != nil {
		t.Fatalf("page2: %+v", page2)
	}
	if page2.SnapshotSize != page1.SnapshotSize || page2.SnapshotSize != 4 {
		t.Fatalf("snapshot size page1=%d page2=%d, want 4", page1.SnapshotSize, page2.SnapshotSize)
	}
	seen := map[string]bool{}
	for _, commit := range page1.Commits {
		seen[commit.SHA] = true
	}
	for _, commit := range page2.Commits {
		if seen[commit.SHA] {
			t.Fatalf("page2 replayed %s %q", commit.SHA, commit.MessageSummary)
		}
		seen[commit.SHA] = true
	}

	afterSecond := rec.snapshot()
	if countCalls(afterSecond, isShowRef) != 1 || countCalls(afterSecond, isHeadRevParse) != 1 || countCalls(afterSecond, isRevListCount) != 1 {
		t.Fatalf("fingerprint was rebuilt for an unchanged repository: show-ref=%d rev-parse=%d rev-list=%d",
			countCalls(afterSecond, isShowRef), countCalls(afterSecond, isHeadRevParse), countCalls(afterSecond, isRevListCount))
	}
	logs := 0
	for _, args := range afterSecond {
		if !isHistoryLog(args) {
			continue
		}
		logs++
		if hasSkip(args) {
			t.Fatalf("history log uses --skip: %q", args)
		}
	}
	for _, args := range afterSecond[len(afterFirst):] {
		if hasArg(args, "--all") || hasArg(args, "--topo-order") || hasSkip(args) {
			t.Fatalf("later page restarted topology: %q", args)
		}
	}
	if logs != 1 {
		t.Fatalf("history log calls = %d, want 1 saved walk", logs)
	}

	all, err := client.CommitLog(ctx, dir, 10, "")
	if err != nil {
		t.Fatalf("CommitLog: %v", err)
	}
	if len(all) != 4 {
		t.Fatalf("CommitLog len = %d", len(all))
	}
	got := append(commitSubjects(page1.Commits), commitSubjects(page2.Commits)...)
	want := commitSubjects(all)
	if strings.Join(got, ",") != strings.Join(want, ",") {
		t.Fatalf("paged subjects = %v, full log = %v", got, want)
	}

	gitAt(t, dir, "", "branch", "other")
	_, err = client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 2, Cursor: *page1.NextCursor})
	assertErrCode(t, err, errcodes.GitHistoryCursorExpired)
	if countCalls(rec.snapshot(), isShowRef) != 2 {
		t.Fatalf("ref change did not refresh the fingerprint, show-ref calls=%d", countCalls(rec.snapshot(), isShowRef))
	}
}

func TestCommitLogPageLanesContinueFromParents(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "base", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "side")
	writeCommitAt(t, dir, "s.txt", "side\n", "side", "2020-01-03T00:00:00")
	gitAt(t, dir, "", "checkout", "main")
	writeCommitAt(t, dir, "m.txt", "main\n", "mainline", "2020-01-02T00:00:00")
	gitAt(t, dir, "2020-01-04T00:00:00", "merge", "--no-ff", "side", "-m", "merge")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatalf("NewClient: %v", err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()

	all, err := client.CommitLog(ctx, dir, 10, "")
	if err != nil {
		t.Fatalf("CommitLog: %v", err)
	}
	if len(all) != 4 {
		t.Fatalf("CommitLog = %v", commitSubjects(all))
	}

	var paged []string
	var lanes []uint32
	var pages [][]string
	cursor := ""
	for pageN := 0; pageN < 6; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		if len(page.Commits) != 1 {
			t.Fatalf("page %d commits = %d", pageN, len(page.Commits))
		}
		commit := page.Commits[0]
		for _, prev := range pages {
			for _, sha := range prev {
				if sha == commit.SHA {
					t.Fatalf("page %d replayed %s", pageN, commit.MessageSummary)
				}
			}
		}
		pages = append(pages, []string{commit.SHA})
		paged = append(paged, commit.MessageSummary)
		lanes = append(lanes, commit.Lane)
		if !page.HasMore {
			break
		}
		if page.NextCursor == nil {
			t.Fatal("has more without a cursor")
		}
		cursor = *page.NextCursor
	}

	if strings.Join(paged, ",") != "merge,side,mainline,base" {
		t.Fatalf("paged order = %v", paged)
	}
	if lanes[0] != 0 || lanes[1] != 1 || lanes[2] != 0 || lanes[3] != 0 {
		t.Fatalf("lanes = %v, want 0,1,0,0", lanes)
	}
	for i, commit := range all {
		if commit.MessageSummary != paged[i] || commit.Lane != lanes[i] {
			t.Fatalf("full log[%d] = %s lane %d, paged = %s lane %d", i, commit.MessageSummary, commit.Lane, paged[i], lanes[i])
		}
	}
	// side is the second parent reserved on lane 1 by the merge. A page that
	// starts lane assignment over would put that first row on lane 0.
	if paged[1] != "side" || lanes[1] != 1 {
		t.Fatalf("side did not continue on lane 1: %v lanes %v", paged, lanes)
	}
}

func TestCommitLogPageFilteredSecondPageDoesNotReplay(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "old.txt", "old\n", "visible-old", "2020-01-01T00:00:00")
	writeCommitAt(t, dir, "mid.txt", "mid\n", "visible", "2020-01-02T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "hidden")
	writeCommitAt(t, dir, "hid.txt", "hid\n", "hidden", "2020-01-03T00:00:00")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()

	seen := map[string]struct{}{}
	cursor := ""
	var subjects []string
	for pageN := 0; pageN < 4; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor, Query: "visible"})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		if len(page.Commits) == 0 {
			t.Fatalf("page %d was empty", pageN)
		}
		for _, commit := range page.Commits {
			if _, ok := seen[commit.SHA]; ok {
				t.Fatalf("page %d replayed %q", pageN, commit.MessageSummary)
			}
			seen[commit.SHA] = struct{}{}
			subjects = append(subjects, commit.MessageSummary)
			if commit.MessageSummary == "hidden" {
				t.Fatalf("filter returned hidden commit on page %d", pageN)
			}
		}
		if !page.HasMore {
			break
		}
		if page.NextCursor == nil || *page.NextCursor == cursor {
			t.Fatal("filtered page stayed HasMore by reseeding the same cursor")
		}
		cursor = *page.NextCursor
		if pageN == 3 {
			t.Fatal("filtered history did not finish")
		}
	}
	if strings.Join(subjects, ",") != "visible,visible-old" {
		t.Fatalf("filtered pages = %v", subjects)
	}
}

func TestCommitLogPageFilteredContinuationDoesNotRewalkAll(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "old.txt", "old\n", "visible-old", "2020-01-01T00:00:00")
	writeCommitAt(t, dir, "mid.txt", "mid\n", "visible", "2020-01-02T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "hidden")
	writeCommitAt(t, dir, "hid.txt", "hid\n", "hidden", "2020-01-03T00:00:00")

	client, rec := newRecordingClient(t)
	ctx := context.Background()
	page1, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Query: "visible"})
	if err != nil || page1.NextCursor == nil || len(page1.Commits) != 1 {
		t.Fatalf("page1: %+v err=%v", page1, err)
	}
	before := len(rec.snapshot())
	page2, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *page1.NextCursor, Query: "visible"})
	if err != nil {
		t.Fatalf("page2: %v", err)
	}
	if len(page2.Commits) != 1 || page2.Commits[0].SHA == page1.Commits[0].SHA {
		t.Fatalf("page2 replayed or was empty: %+v", page2.Commits)
	}
	if page2.HasMore {
		t.Fatal("filtered continuation stayed HasMore")
	}
	for _, args := range rec.snapshot()[before:] {
		if hasArg(args, "--all") || hasArg(args, "--ancestry-path") {
			t.Fatalf("filtered continuation rewalked from the tips: %q", args)
		}
	}
}

func TestCommitLogPagePreservesOrderAfterLookahead(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "base", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "side")
	writeCommitAt(t, dir, "s.txt", "side\n", "side", "2020-01-02T00:00:00")
	gitAt(t, dir, "", "checkout", "main")
	writeCommitAt(t, dir, "m.txt", "main\n", "mainline", "2020-01-04T00:00:00")
	gitAt(t, dir, "2020-01-05T00:00:00", "merge", "--no-ff", "side", "-m", "merge")
	// Newer independent tip. The merge walk still emits the older side before mainline.
	gitAt(t, dir, "", "checkout", "-b", "newer", "side")
	writeCommitAt(t, dir, "n.txt", "new\n", "newer-branch", "2020-01-06T00:00:00")
	gitAt(t, dir, "", "checkout", "main")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	all, err := client.CommitLog(ctx, dir, 20, "")
	if err != nil {
		t.Fatal(err)
	}
	var got []string
	cursor := ""
	for pageN := 0; pageN < 8; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		if len(page.Commits) != 1 {
			t.Fatalf("page %d = %d", pageN, len(page.Commits))
		}
		got = append(got, page.Commits[0].MessageSummary)
		if !page.HasMore {
			break
		}
		cursor = *page.NextCursor
	}
	want := commitSubjects(all)
	if strings.Join(got, ",") != strings.Join(want, ",") {
		t.Fatalf("paged %v, walk %v", got, want)
	}
}

func TestCommitLogPageHiddenMergeKeepsSide(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "keep-base", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "side")
	writeCommitAt(t, dir, "s.txt", "side\n", "keep-side", "2020-01-02T00:00:00")
	gitAt(t, dir, "", "checkout", "main")
	writeCommitAt(t, dir, "m.txt", "main\n", "keep-main", "2020-01-03T00:00:00")
	gitAt(t, dir, "2020-01-04T00:00:00", "merge", "--no-ff", "side", "-m", "hide-merge")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	seen := map[string]struct{}{}
	var subjects []string
	cursor := ""
	for pageN := 0; pageN < 6; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor, Query: "keep"})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		for _, commit := range page.Commits {
			if _, ok := seen[commit.SHA]; ok {
				t.Fatalf("replayed %s", commit.MessageSummary)
			}
			seen[commit.SHA] = struct{}{}
			subjects = append(subjects, commit.MessageSummary)
			if strings.Contains(commit.MessageSummary, "hide") {
				t.Fatalf("filter showed %s", commit.MessageSummary)
			}
		}
		if !page.HasMore {
			break
		}
		if page.NextCursor == nil {
			t.Fatal("has more without cursor")
		}
		cursor = *page.NextCursor
	}
	joined := strings.Join(subjects, ",")
	if !strings.Contains(joined, "keep-side") || !strings.Contains(joined, "keep-main") {
		t.Fatalf("hidden merge dropped a side: %v", subjects)
	}
}

func TestHistoryReftableWorktreeInvalidates(t *testing.T) {
	dir := t.TempDir()
	cmd := exec.Command("git", "init", "-b", "main", "--ref-format=reftable", dir)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Skipf("git init --ref-format=reftable: %v\n%s", err, out)
	}
	gitAt(t, dir, "", "config", "user.name", "Test User")
	gitAt(t, dir, "", "config", "user.email", "test@example.com")
	writeCommitAt(t, dir, "a.txt", "a\n", "one", "2020-01-01T00:00:00")
	writeCommitAt(t, dir, "b.txt", "b\n", "two", "2020-01-02T00:00:00")
	wt := filepath.Join(t.TempDir(), "wt")
	gitAt(t, dir, "", "worktree", "add", "--detach", wt, "HEAD~1")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil {
		t.Fatalf("page: %+v err=%v", page, err)
	}
	count := page.SnapshotSize
	gitAt(t, wt, "", "commit", "--allow-empty", "-m", "move-detached")
	_, err = client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	assertErrCode(t, err, errcodes.GitHistoryCursorExpired)
	again, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if again.SnapshotSize != count+1 {
		t.Fatalf("count after detached reftable update = %d, want %d", again.SnapshotSize, count+1)
	}
}

func TestCommitLogPageSharedAncestorStaysBehindChildren(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "base", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "branch", "right")
	gitAt(t, dir, "", "checkout", "-b", "left")
	writeCommitAt(t, dir, "l.txt", "left\n", "left", "2020-01-04T00:00:00")
	gitAt(t, dir, "", "checkout", "right")
	writeCommitAt(t, dir, "r.txt", "right\n", "right", "2020-01-02T00:00:00")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	all, err := client.CommitLog(ctx, dir, 10, "")
	if err != nil {
		t.Fatal(err)
	}
	seen := map[string]int{}
	var got []string
	cursor := ""
	for pageN := 0; pageN < 6; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		if len(page.Commits) != 1 {
			t.Fatalf("page %d = %d commits", pageN, len(page.Commits))
		}
		sha := page.Commits[0].SHA
		seen[sha]++
		if seen[sha] > 1 {
			t.Fatalf("replayed %s", page.Commits[0].MessageSummary)
		}
		got = append(got, page.Commits[0].MessageSummary)
		if !page.HasMore {
			break
		}
		cursor = *page.NextCursor
	}
	want := commitSubjects(all)
	if strings.Join(got, ",") != strings.Join(want, ",") {
		t.Fatalf("paged %v, walk %v", got, want)
	}
	baseAt := -1
	children := 0
	for i, subject := range got {
		if subject == "base" {
			baseAt = i
			continue
		}
		if baseAt >= 0 {
			t.Fatalf("shared ancestor before %s: %v", subject, got)
		}
		children++
	}
	if children < 2 || baseAt < 0 {
		t.Fatalf("missing child or ancestor: %v", got)
	}
}

func TestCommitLogPageHiddenChainDoesNotReplayMatches(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "k.txt", "old\n", "keep-old", "2020-01-01T00:00:00")
	writeCommitAt(t, dir, "k.txt", "new\n", "keep-new", "2020-01-02T00:00:00")
	for i := 0; i < 10; i++ {
		writeCommitAt(t, dir, "h.txt", strconv.Itoa(i)+"\n", "hidden-"+strconv.Itoa(i), "")
	}
	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	seen := map[string]int{}
	cursor := ""
	for pageN := 0; pageN < 6; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor, Query: "keep"})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		for _, commit := range page.Commits {
			if strings.HasPrefix(commit.MessageSummary, "hidden") {
				t.Fatalf("showed hidden commit %s", commit.MessageSummary)
			}
			seen[commit.MessageSummary]++
			if seen[commit.MessageSummary] > 1 {
				t.Fatalf("page %d repeated %s", pageN, commit.MessageSummary)
			}
		}
		if !page.HasMore {
			break
		}
		cursor = *page.NextCursor
	}
	if seen["keep-old"] != 1 || seen["keep-new"] != 1 {
		t.Fatalf("matches = %#v", seen)
	}
}

func TestCommitLogPagePathSkipsTreesame(t *testing.T) {
	dir := initDatedRepo(t)
	if err := os.WriteFile(filepath.Join(dir, "keep.txt"), []byte("base\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "other.txt"), []byte("noise\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	gitAt(t, dir, "", "add", "keep.txt", "other.txt")
	gitAt(t, dir, "2020-01-01T00:00:00", "commit", "-m", "base")
	if err := os.WriteFile(filepath.Join(dir, "other.txt"), []byte("noise2\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	gitAt(t, dir, "", "add", "other.txt")
	gitAt(t, dir, "2020-01-02T00:00:00", "commit", "-m", "treesame")
	if err := os.WriteFile(filepath.Join(dir, "keep.txt"), []byte("keep2\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	gitAt(t, dir, "", "add", "keep.txt")
	gitAt(t, dir, "2020-01-03T00:00:00", "commit", "-m", "touches")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	var got []string
	cursor := ""
	for pageN := 0; pageN < 5; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor, Path: "keep.txt"})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		for _, commit := range page.Commits {
			if commit.MessageSummary == "treesame" {
				t.Fatalf("path page showed pruned commit")
			}
			got = append(got, commit.MessageSummary)
		}
		if !page.HasMore {
			break
		}
		cursor = *page.NextCursor
	}
	if strings.Join(got, ",") != "touches,base" {
		t.Fatalf("path pages = %v", got)
	}
}

func TestCommitLogPageFilteredPageIsBatched(t *testing.T) {
	dir := initDatedRepo(t)
	for i, msg := range []string{"keep-a", "keep-b", "keep-c"} {
		writeCommitAt(t, dir, "f.txt", msg+"\n", msg, "2020-01-0"+strconv.Itoa(i+1)+"T00:00:00")
	}
	client, rec := newRecordingClient(t)
	page, err := client.CommitLogPage(context.Background(), dir, gitcli.HistoryPageOptions{Limit: 3, Query: "keep"})
	if err != nil {
		t.Fatal(err)
	}
	if len(page.Commits) != 3 {
		t.Fatalf("page = %v", commitSubjects(page.Commits))
	}
	logs := 0
	for _, args := range rec.snapshot() {
		if hasArg(args, "log") {
			logs++
		}
	}
	if logs >= len(page.Commits) {
		t.Fatalf("filtered page started %d git log processes for %d commits", logs, len(page.Commits))
	}
}

func TestCommitLogPageSharedRootStaysBehindOtherBranch(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "root", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "branch", "right")
	gitAt(t, dir, "", "checkout", "-b", "left")
	writeCommitAt(t, dir, "l1.txt", "l1\n", "left1", "2020-01-02T00:00:00")
	writeCommitAt(t, dir, "l2.txt", "l2\n", "left2", "2020-01-03T00:00:00")
	writeCommitAt(t, dir, "l3.txt", "l3\n", "left3", "2020-01-06T00:00:00")
	gitAt(t, dir, "", "checkout", "right")
	writeCommitAt(t, dir, "r1.txt", "r1\n", "right1", "2020-01-04T00:00:00")
	writeCommitAt(t, dir, "r2.txt", "r2\n", "right2", "2020-01-05T00:00:00")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	all, err := client.CommitLog(ctx, dir, 20, "")
	if err != nil {
		t.Fatal(err)
	}
	got := pageSubjects(t, client, dir, 1, "")
	want := commitSubjects(all)
	if strings.Join(got, ",") != strings.Join(want, ",") {
		t.Fatalf("paged %v, walk %v", got, want)
	}
	rootAt := indexOf(got, "root")
	for _, subject := range []string{"left1", "left2", "left3", "right1", "right2"} {
		if indexOf(got, subject) < 0 || indexOf(got, subject) > rootAt {
			t.Fatalf("shared root emitted before %s: %v", subject, got)
		}
	}
}

func TestCommitLogPageSavedLookaheadBeforeMain2(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "keep-base", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "side")
	writeCommitAt(t, dir, "s1.txt", "s1\n", "keep-side1", "2020-01-02T00:00:00")
	writeCommitAt(t, dir, "s2.txt", "s2\n", "keep-side2", "2020-01-03T00:00:00")
	gitAt(t, dir, "", "checkout", "main")
	writeCommitAt(t, dir, "m1.txt", "m1\n", "keep-main1", "2020-01-04T00:00:00")
	writeCommitAt(t, dir, "m2.txt", "m2\n", "keep-main2", "2020-01-05T00:00:00")
	gitAt(t, dir, "2020-01-06T00:00:00", "merge", "--no-ff", "side", "-m", "keep-merge")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	for _, query := range []string{"", "keep"} {
		got := pageSubjects(t, client, dir, 1, query)
		if indexOf(got, "keep-side2") < 0 || indexOf(got, "keep-main2") < 0 || indexOf(got, "keep-side2") > indexOf(got, "keep-main2") {
			t.Fatalf("query %q emitted main2 before side2: %v", query, got)
		}
	}
}

func TestCommitLogPageHiddenMergePastScan(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "keep-base", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "side")
	writeCommitAt(t, dir, "s.txt", "side\n", "keep-side", "2020-01-02T00:00:00")
	gitAt(t, dir, "", "checkout", "main")
	for i := 0; i < 65; i++ {
		writeCommitAt(t, dir, "m.txt", strconv.Itoa(i)+"\n", "keep-main", "")
	}
	gitAt(t, dir, "", "merge", "--no-ff", "side", "-m", "hide-merge")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	got := pageSubjects(t, client, dir, 30, "keep")
	if indexOf(got, "keep-side") < 0 {
		t.Fatalf("hidden merge dropped the sibling branch: %v", got)
	}
	if indexOf(got, "hide-merge") >= 0 {
		t.Fatal("filter showed the hidden merge")
	}
}

func TestCommitLogPagePathKeepsSelectedSideAfterRefDelete(t *testing.T) {
	dir := initDatedRepo(t)
	if err := os.WriteFile(filepath.Join(dir, "keep.txt"), []byte("base\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "other.txt"), []byte("noise\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	gitAt(t, dir, "", "add", "keep.txt", "other.txt")
	gitAt(t, dir, "2020-01-01T00:00:00", "commit", "-m", "base")
	gitAt(t, dir, "", "checkout", "-b", "side")
	if err := os.WriteFile(filepath.Join(dir, "keep.txt"), []byte("side\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	gitAt(t, dir, "", "add", "keep.txt")
	gitAt(t, dir, "2020-01-02T00:00:00", "commit", "-m", "side-keep")
	gitAt(t, dir, "", "checkout", "main")
	if err := os.WriteFile(filepath.Join(dir, "other.txt"), []byte("noise2\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	gitAt(t, dir, "", "add", "other.txt")
	gitAt(t, dir, "2020-01-03T00:00:00", "commit", "-m", "treesame")
	gitAt(t, dir, "2020-01-04T00:00:00", "merge", "--no-ff", "side", "-m", "merge-keep")
	gitAt(t, dir, "", "branch", "-D", "side")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	var subjects []string
	cursor := ""
	for pageN := 0; pageN < 8; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor, Path: "keep.txt"})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		for _, commit := range page.Commits {
			if commit.MessageSummary == "treesame" {
				t.Fatal("path page showed a treesame parent")
			}
			subjects = append(subjects, commit.MessageSummary)
		}
		if !page.HasMore {
			break
		}
		cursor = *page.NextCursor
	}
	if indexOf(subjects, "side-keep") < 0 {
		t.Fatalf("path walk dropped the selected side after its ref was deleted: %v", subjects)
	}
}

func pageSubjects(t *testing.T, client *gitcli.GitClient, dir string, limit int, query string) []string {
	t.Helper()
	var got []string
	seen := map[string]struct{}{}
	cursor := ""
	ctx := context.Background()
	for pageN := 0; pageN < 12; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: limit, Cursor: cursor, Query: query})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		for _, commit := range page.Commits {
			if _, ok := seen[commit.SHA]; ok {
				t.Fatalf("replayed %s", commit.MessageSummary)
			}
			seen[commit.SHA] = struct{}{}
			got = append(got, commit.MessageSummary)
		}
		if !page.HasMore {
			break
		}
		if page.NextCursor == nil {
			t.Fatal("has more without cursor")
		}
		cursor = *page.NextCursor
	}
	return got
}

func indexOf(items []string, want string) int {
	for i, item := range items {
		if item == want {
			return i
		}
	}
	return -1
}

func TestHistoryUnbornHEADDoesNotBreakOtherBranch(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "a.txt", "a\n", "real", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "checkout", "--orphan", "unborn")
	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	page, err := client.CommitLogPage(context.Background(), dir, gitcli.HistoryPageOptions{Limit: 10})
	if err != nil {
		t.Fatalf("unborn HEAD broke history: %v", err)
	}
	if len(page.Commits) != 1 || page.Commits[0].MessageSummary != "real" {
		t.Fatalf("page = %+v", page.Commits)
	}
}

func TestCommitLogPageLookaheadBeforeNewerBranch(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "f.txt", "base\n", "base", "2020-01-01T00:00:00")
	gitAt(t, dir, "", "checkout", "-b", "side")
	writeCommitAt(t, dir, "s.txt", "side\n", "side", "2020-01-02T00:00:00")
	gitAt(t, dir, "", "checkout", "main")
	writeCommitAt(t, dir, "m.txt", "main\n", "mainline", "2020-01-04T00:00:00")
	gitAt(t, dir, "2020-01-05T00:00:00", "merge", "--no-ff", "side", "-m", "merge")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()

	page1, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if len(page1.Commits) != 1 || page1.Commits[0].MessageSummary != "merge" || page1.NextCursor == nil {
		t.Fatalf("page1 = %+v", page1.Commits)
	}
	page2, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *page1.NextCursor})
	if err != nil {
		t.Fatal(err)
	}
	if len(page2.Commits) != 1 || page2.Commits[0].MessageSummary != "side" {
		t.Fatalf("lookahead = %s, want side ahead of newer mainline", commitSubjects(page2.Commits))
	}
	if page2.NextCursor == nil {
		t.Fatal("missing cursor after lookahead")
	}
	page3, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *page2.NextCursor})
	if err != nil {
		t.Fatal(err)
	}
	if len(page3.Commits) != 1 || page3.Commits[0].MessageSummary != "mainline" {
		t.Fatalf("branch after lookahead = %s, want mainline", commitSubjects(page3.Commits))
	}
}

func TestHistoryReftableBranchAdvanceInvalidates(t *testing.T) {
	dir := t.TempDir()
	cmd := exec.Command("git", "init", "-b", "main", "--ref-format=reftable", dir)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Skipf("git init --ref-format=reftable: %v\n%s", err, out)
	}
	gitAt(t, dir, "", "config", "user.name", "Test User")
	gitAt(t, dir, "", "config", "user.email", "test@example.com")
	writeCommitAt(t, dir, "a.txt", "a\n", "one", "2020-01-01T00:00:00")
	writeCommitAt(t, dir, "b.txt", "b\n", "two", "2020-01-02T00:00:00")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil || page.SnapshotSize != 2 {
		t.Fatalf("page = %+v err=%v", page, err)
	}
	writeCommitAt(t, dir, "c.txt", "c\n", "three", "2020-01-03T00:00:00")
	_, err = client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *page.NextCursor})
	assertErrCode(t, err, errcodes.GitHistoryCursorExpired)
	again, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil {
		t.Fatal(err)
	}
	if again.SnapshotSize != 3 {
		t.Fatalf("count after reftable update = %d, want 3", again.SnapshotSize)
	}
}

func TestHistoryDetachedWorktreeRemainsAndInvalidates(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "a.txt", "a\n", "root", "2020-01-01T00:00:00")
	writeCommitAt(t, dir, "b.txt", "b\n", "middle", "2020-01-02T00:00:00")
	writeCommitAt(t, dir, "c.txt", "c\n", "tip", "2020-01-03T00:00:00")
	root := strings.TrimSpace(gitOutput(t, dir, "rev-parse", "HEAD~2"))
	middle := strings.TrimSpace(gitOutput(t, dir, "rev-parse", "HEAD~1"))
	gitAt(t, dir, "", "checkout", "--detach", middle)
	wt := filepath.Join(t.TempDir(), "wt")
	gitAt(t, dir, "", "worktree", "add", "--detach", wt, root)

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	saw := map[string]bool{}
	cursor := ""
	var saved string
	for pageN := 0; pageN < 5; pageN++ {
		page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: cursor})
		if err != nil {
			t.Fatalf("page %d: %v", pageN, err)
		}
		if len(page.Commits) != 1 {
			t.Fatalf("page %d = %d commits", pageN, len(page.Commits))
		}
		saw[page.Commits[0].SHA] = true
		if page.NextCursor != nil {
			if saved == "" {
				saved = *page.NextCursor
			}
			cursor = *page.NextCursor
		}
		if !page.HasMore {
			break
		}
	}
	if !saw[root] || !saw[middle] {
		t.Fatalf("detached tips missing: root=%v middle=%v", saw[root], saw[middle])
	}
	if saved == "" {
		t.Fatal("expected a cursor")
	}
	gitAt(t, wt, "", "commit", "--allow-empty", "-m", "move-other")
	_, err = client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: saved})
	assertErrCode(t, err, errcodes.GitHistoryCursorExpired)

	fresh, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil || fresh.NextCursor == nil {
		t.Fatalf("fresh page: %+v err=%v", fresh, err)
	}
	gitAt(t, dir, "", "commit", "--allow-empty", "-m", "move-this")
	_, err = client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *fresh.NextCursor})
	assertErrCode(t, err, errcodes.GitHistoryCursorExpired)
}

func TestHistoryCursorHugeStartCountDoesNotPanic(t *testing.T) {
	dir := initDatedRepo(t)
	writeCommitAt(t, dir, "a.txt", "a\n", "one", "")
	writeCommitAt(t, dir, "b.txt", "b\n", "two", "")
	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()
	page, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil || page.NextCursor == nil {
		t.Fatalf("page: %+v err=%v", page, err)
	}
	parts := strings.Split(*page.NextCursor, "|")
	if len(parts) < 4 {
		t.Fatalf("cursor %q", *page.NextCursor)
	}
	parts[3] = strconv.FormatInt(int64(math.MaxInt), 10)
	defer func() {
		if recovered := recover(); recovered != nil {
			t.Fatalf("cursor parse panicked: %v", recovered)
		}
	}()
	_, err = client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: strings.Join(parts, "|")})
	assertErrCode(t, err, errcodes.GitHistoryCursorExpired)
}

func gitOutput(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = gitEnv("")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
	return string(out)
}

func commitSubjects(commits []domain.CommitSummary) []string {
	out := make([]string, len(commits))
	for i, commit := range commits {
		out[i] = commit.MessageSummary
	}
	return out
}
