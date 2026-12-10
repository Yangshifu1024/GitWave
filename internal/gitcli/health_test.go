package gitcli_test

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestCollectHealthTopBlobs(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
	defer cancel()

	if err := os.MkdirAll(filepath.Join(dir, "packed"), 0o755); err != nil {
		t.Fatal(err)
	}
	packed := make([]healthBlob, 12)
	for i := range packed {
		packed[i] = healthBlob{
			path: fmt.Sprintf("packed/b%02d.dat", i),
			size: (i + 1) * 100,
		}
		body := bytes.Repeat([]byte{byte('a' + i)}, packed[i].size)
		if err := os.WriteFile(filepath.Join(dir, packed[i].path), body, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	runRawGit(t, dir, "add", "-A")
	runRawGit(t, dir, "commit", "-m", "packed blobs")
	// Pack the first commit, then add a larger loose blob. verify-pack alone would miss it.
	runRawGit(t, dir, "repack", "-a", "-d")

	loose := healthBlob{path: "loose/biggest.dat", size: 50_000}
	if err := os.MkdirAll(filepath.Join(dir, "loose"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, loose.path), bytes.Repeat([]byte{'Z'}, loose.size), 0o644); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, dir, "add", "-A")
	runRawGit(t, dir, "commit", "-m", "loose blob")

	report, err := client.CollectHealth(ctx, dir, 30)
	if err != nil {
		t.Fatalf("CollectHealth: %v", err)
	}
	if report.PackCount < 1 || report.LooseObjects < 1 {
		t.Fatalf("expected both packed and loose objects, report=%+v", report)
	}
	if len(report.LargeFiles) != 10 {
		t.Fatalf("LargeFiles len=%d, want 10: %+v", len(report.LargeFiles), report.LargeFiles)
	}

	want := make([]healthBlob, 0, 10)
	want = append(want, loose)
	for i := len(packed) - 1; i >= 3; i-- {
		want = append(want, packed[i])
	}
	if len(want) != 10 {
		t.Fatalf("test want list len=%d", len(want))
	}
	seen := map[string]bool{}
	for i, got := range report.LargeFiles {
		if got.Path != want[i].path || got.Size != int64(want[i].size) {
			t.Fatalf("LargeFiles[%d] = %q size %d, want %q size %d", i, got.Path, got.Size, want[i].path, want[i].size)
		}
		if got.OID == "" {
			t.Fatalf("LargeFiles[%d] missing oid", i)
		}
		if seen[got.OID] {
			t.Fatalf("duplicate oid %s", got.OID)
		}
		seen[got.OID] = true
	}
	for _, path := range []string{"packed/b00.dat", "packed/b01.dat", "packed/b02.dat"} {
		for _, got := range report.LargeFiles {
			if got.Path == path {
				t.Fatalf("blob cap included %s", path)
			}
		}
	}
}

func TestCollectHealthNonRepoReturnsError(t *testing.T) {
	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })

	report, err := client.CollectHealth(context.Background(), t.TempDir(), 30)
	if err == nil {
		t.Fatalf("expected error for non-repo, report=%+v", report)
	}
	assertErrCode(t, err, errcodes.GitNotARepo)
	if len(report.LargeFiles) != 0 {
		t.Fatalf("LargeFiles = %+v, want empty with the error", report.LargeFiles)
	}
}

func TestCollectHealthObjectScanFailure(t *testing.T) {
	t.Run("rev-list", func(t *testing.T) {
		runner := newHealthScanRunner(nil)
		runner.fail["rev-list"] = "fatal: rev-list failed\n"
		assertHealthScanFailed(t, runner, errcodes.GitError, "rev-list failed")
	})
	t.Run("cat-file", func(t *testing.T) {
		runner := newHealthScanRunner([]healthObject{{
			oid:  fmt.Sprintf("%040x", 1),
			path: "only.dat",
			kind: "blob",
			size: 10,
		}})
		runner.fail["cat-file"] = "fatal: cat-file failed\n"
		assertHealthScanFailed(t, runner, errcodes.GitError, "cat-file failed")
	})
	t.Run("stderr cap", func(t *testing.T) {
		const keep = "fatal: rev-list failed\n"
		const tail = "END-OF-STDERR-MARKER"
		runner := newHealthScanRunner(nil)
		runner.fail["rev-list"] = keep + strings.Repeat("x", 200*1024) + tail
		client := newHealthClient(t, runner)
		_, err := client.CollectHealth(context.Background(), t.TempDir(), 30)
		if err == nil {
			t.Fatal("expected error")
		}
		msg := err.Error()
		if !strings.Contains(msg, "rev-list failed") {
			t.Fatalf("error dropped the git message: %s", msg[:min(len(msg), 200)])
		}
		if !strings.Contains(msg, "stderr truncated") {
			t.Fatal("error missing truncation marker")
		}
		if strings.Contains(msg, tail) {
			t.Fatal("error retained stderr past the cap")
		}
		if len(msg) > 64*1024+len("unknown error: ") {
			t.Fatalf("error length %d exceeds the stderr cap", len(msg))
		}
	})
	t.Run("missing", func(t *testing.T) {
		runner := newHealthScanRunner([]healthObject{{
			oid:  fmt.Sprintf("%040x", 1),
			path: "keep.dat",
			kind: "blob",
			size: 100,
		}, {
			oid:     fmt.Sprintf("%040x", 2),
			path:    "gone.dat",
			kind:    "blob",
			size:    50,
			missing: true,
		}})
		client := newHealthClient(t, runner)
		for i := 0; i < 100; i++ {
			report, err := client.CollectHealth(context.Background(), t.TempDir(), 30)
			if err == nil || !strings.Contains(err.Error(), "missing") {
				t.Fatalf("iteration %d: err=%v report=%+v", i, err, report)
			}
			if errors.Is(err, io.ErrClosedPipe) || strings.Contains(err.Error(), "closed pipe") {
				t.Fatalf("iteration %d: closed pipe replaced missing object: %v", i, err)
			}
			if len(report.LargeFiles) != 0 {
				t.Fatalf("iteration %d: failed scan published LargeFiles=%+v", i, report.LargeFiles)
			}
		}
	})
	t.Run("cancelled", func(t *testing.T) {
		runner := newHealthScanRunner(nil)
		runner.revListStarted = make(chan struct{})
		client := newHealthClient(t, runner)
		ctx, cancel := context.WithCancel(context.Background())
		defer cancel()
		go func() {
			<-runner.revListStarted
			cancel()
		}()
		report, err := client.CollectHealth(ctx, t.TempDir(), 30)
		if err == nil {
			t.Fatalf("expected cancellation, report=%+v", report)
		}
		assertErrCode(t, err, errcodes.GitSyncCancelled)
		if len(report.LargeFiles) != 0 {
			t.Fatalf("LargeFiles = %+v, want empty with the error", report.LargeFiles)
		}
	})
}

func TestCollectHealthScanTimeoutReportsFiveMinutes(t *testing.T) {
	runner := newHealthScanRunner(nil)
	runner.timeoutCommand = "rev-list"
	client := newHealthClient(t, runner)
	report, err := client.CollectHealth(context.Background(), t.TempDir(), 30)
	assertErrCode(t, err, errcodes.GitSyncTimeout)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || len(appErr.Params) != 1 ||
		appErr.Params[0] != (domain.ErrorParam{Key: "seconds", Value: "300"}) {
		t.Fatalf("timeout parameters = %+v, want seconds=300", appErr)
	}
	if !errors.Is(err, context.DeadlineExceeded) || len(report.LargeFiles) != 0 {
		t.Fatalf("timeout returned report=%+v err=%v", report, err)
	}
}

func TestCollectHealthClosesUnreadCatOutputBeforeCancel(t *testing.T) {
	runner := newHealthScanRunner([]healthObject{{
		oid: strings.Repeat("a", 40), path: "gone.dat", missing: true,
	}})
	runner.extraCatWrite = make(chan error, 1)
	client := newHealthClient(t, runner)
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	report, err := client.CollectHealth(ctx, t.TempDir(), 30)
	if err == nil || !strings.Contains(err.Error(), "missing") || len(report.LargeFiles) != 0 {
		t.Fatalf("expected the missing-object error, got report=%+v err=%v", report, err)
	}
	select {
	case catErr := <-runner.extraCatWrite:
		if !errors.Is(catErr, io.ErrClosedPipe) {
			t.Fatalf("unread cat-file stdout was stopped by %v, want a pipe close before cancellation", catErr)
		}
	default:
		t.Fatal("cat-file did not finish writing unread output")
	}
}

func TestCollectHealthExitCodeWinsOverMissingObject(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("shell git shim")
	}
	const fatalLine = "fatal: GITWAVE_HEALTH_EXIT23"
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, ".git"), 0o755); err != nil {
		t.Fatal(err)
	}
	bin := writeGitShim(t, gitShimScript("", false, true))
	client := newRealGitClient(t, bin)
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	for i := 0; i < 30; i++ {
		report, err := client.CollectHealth(ctx, dir, 30)
		if err == nil || !strings.Contains(err.Error(), fatalLine) {
			t.Fatalf("iteration %d: err=%v report=%+v", i, err, report)
		}
		if len(report.LargeFiles) != 0 {
			t.Fatalf("iteration %d: LargeFiles=%+v", i, report.LargeFiles)
		}
	}
}

func TestCollectHealthStreamsObjectChecks(t *testing.T) {
	objects := []healthObject{{
		oid:  fmt.Sprintf("%040x", 1),
		kind: "commit",
		size: 9_000_000,
	}, {
		oid:  fmt.Sprintf("%040x", 2),
		path: "tree-dir",
		kind: "tree",
		size: 8_000_000,
	}}
	blobs := make([]healthObject, 12)
	for i := range blobs {
		blobs[i] = healthObject{
			oid:  fmt.Sprintf("%040x", i+3),
			path: fmt.Sprintf("blobs/f%02d.dat", i),
			kind: "blob",
			size: int64((i + 1) * 10),
		}
		objects = append(objects, blobs[i])
	}
	runner := newHealthScanRunner(objects)
	runner.firstCatRead = make(chan struct{})
	client := newHealthClient(t, runner)

	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	report, err := client.CollectHealth(ctx, t.TempDir(), 30)
	if err != nil {
		t.Fatalf("CollectHealth: %v", err)
	}
	if len(report.LargeFiles) != 10 {
		t.Fatalf("LargeFiles len=%d, want 10: %+v", len(report.LargeFiles), report.LargeFiles)
	}
	// Largest blob is f11 (size 120); the huge tree and commit must be excluded.
	if report.LargeFiles[0].Path != "blobs/f11.dat" || report.LargeFiles[0].Size != 120 {
		t.Fatalf("largest = %+v", report.LargeFiles[0])
	}
	if report.LargeFiles[9].Path != "blobs/f02.dat" || report.LargeFiles[9].Size != 30 {
		t.Fatalf("smallest kept = %+v", report.LargeFiles[9])
	}
	for _, got := range report.LargeFiles {
		if got.Path == "tree-dir" || got.Path == "" {
			t.Fatalf("non-blob retained: %+v", got)
		}
	}

	runner.mu.Lock()
	defer runner.mu.Unlock()
	if runner.maxNewlines != 1 {
		t.Fatalf("cat-file stdin delivered %d newlines in one read; want one oid at a time", runner.maxNewlines)
	}
	// Commit has no path. Tree + 12 blobs are checked one at a time.
	if runner.catReads != 13 {
		t.Fatalf("cat-file reads = %d, want 13", runner.catReads)
	}
	if runner.timeouts["rev-list"] != 5*time.Minute || runner.timeouts["cat-file"] != 5*time.Minute {
		t.Fatalf("timeouts = %+v, want 5m on rev-list and cat-file", runner.timeouts)
	}
}

type healthBlob struct {
	path string
	size int
}

func assertHealthScanFailed(t *testing.T, runner *healthScanRunner, code, message string) {
	t.Helper()
	client := newHealthClient(t, runner)
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	report, err := client.CollectHealth(ctx, t.TempDir(), 30)
	if err == nil {
		t.Fatalf("expected object-scan error, report=%+v", report)
	}
	assertErrCode(t, err, code)
	if message != "" && !strings.Contains(err.Error(), message) {
		t.Fatalf("error %q does not include %q", err.Error(), message)
	}
	if len(report.LargeFiles) != 0 {
		t.Fatalf("LargeFiles = %+v, want empty with the error", report.LargeFiles)
	}
	if report.LooseObjects != 3 || report.PackCount != 1 || report.RepoSizeBytes != 9*1024 {
		t.Fatalf("count-objects result = loose %d packs %d size %d", report.LooseObjects, report.PackCount, report.RepoSizeBytes)
	}
	runner.mu.Lock()
	defer runner.mu.Unlock()
	if runner.timeouts["rev-list"] != 5*time.Minute || runner.timeouts["cat-file"] != 5*time.Minute {
		t.Fatalf("timeouts = %+v, want 5m on rev-list and cat-file", runner.timeouts)
	}
}

func newHealthClient(t *testing.T, runner oscommands.CmdRunner) *gitcli.GitClient {
	t.Helper()
	client, err := gitcli.NewClient(gitcli.ClientOptions{Runner: runner})
	if err != nil {
		t.Fatalf("NewClient: %v", err)
	}
	t.Cleanup(func() { _ = client.Close() })
	return client
}

type healthObject struct {
	oid     string
	path    string
	kind    string
	size    int64
	missing bool
}

// healthScanRunner scripts count-objects and answers cat-file one oid at a time.
type healthScanRunner struct {
	mu             sync.Mutex
	objects        []healthObject
	byOID          map[string]healthObject
	fail           map[string]string
	timeouts       map[string]time.Duration
	maxNewlines    int
	catReads       int
	revListStarted chan struct{}
	firstCatRead   chan struct{}
	extraCatWrite  chan error
	timeoutCommand string
}

func newHealthScanRunner(objects []healthObject) *healthScanRunner {
	r := &healthScanRunner{
		objects:  objects,
		byOID:    make(map[string]healthObject, len(objects)),
		fail:     map[string]string{},
		timeouts: map[string]time.Duration{},
	}
	for _, obj := range objects {
		r.byOID[obj.oid] = obj
	}
	return r
}

func (r *healthScanRunner) Run(ctx context.Context, spec oscommands.CmdSpec) (oscommands.Result, error) {
	var stdout, stderr bytes.Buffer
	code, err := r.RunStream(ctx, spec, &stdout, &stderr)
	return oscommands.Result{
		Stdout:   stdout.Bytes(),
		Stderr:   stderr.Bytes(),
		ExitCode: code,
	}, err
}

func (r *healthScanRunner) RunStream(ctx context.Context, spec oscommands.CmdSpec, stdout, stderr io.Writer) (int, error) {
	sub := gitArgCommand(spec.Args)
	r.mu.Lock()
	if sub == "rev-list" || sub == "cat-file" {
		r.timeouts[sub] = spec.Timeout
	}
	failMsg := r.fail[sub]
	r.mu.Unlock()
	if ctx != nil && ctx.Err() != nil {
		return -1, ctx.Err()
	}
	if sub == r.timeoutCommand {
		return -1, context.DeadlineExceeded
	}

	switch sub {
	case "count-objects":
		if _, err := io.WriteString(stdout, "count: 3\nsize: 4\nin-pack: 0\npacks: 1\nsize-pack: 5\n"); err != nil {
			return -1, err
		}
		return 0, nil
	case "for-each-ref":
		return 0, nil
	case "rev-list":
		if failMsg != "" {
			if _, err := io.WriteString(stderr, failMsg); err != nil {
				return -1, err
			}
			return 1, nil
		}
		if r.revListStarted != nil {
			close(r.revListStarted)
			<-ctx.Done()
			return -1, ctx.Err()
		}
		return r.writeRevList(ctx, stdout)
	case "cat-file":
		if failMsg != "" {
			if _, err := io.WriteString(stderr, failMsg); err != nil {
				return -1, err
			}
			return 1, nil
		}
		return r.answerCatFile(ctx, spec, stdout)
	default:
		return -1, fmt.Errorf("unexpected git command %s", sub)
	}
}

func (r *healthScanRunner) writeRevList(ctx context.Context, stdout io.Writer) (int, error) {
	for _, obj := range r.objects {
		if ctx != nil && ctx.Err() != nil {
			return -1, ctx.Err()
		}
		line := obj.oid
		if obj.path != "" {
			line += " " + obj.path
		}
		if _, err := io.WriteString(stdout, line+"\n"); err != nil {
			return -1, err
		}
		// The scanner must start checking objects before rev-list finishes,
		// even when the kernel could buffer the entire fixture.
		if obj.path != "" && r.firstCatRead != nil {
			select {
			case <-r.firstCatRead:
			case <-ctx.Done():
				return -1, ctx.Err()
			}
		}
	}
	return 0, nil
}

func (r *healthScanRunner) answerCatFile(ctx context.Context, spec oscommands.CmdSpec, stdout io.Writer) (int, error) {
	if spec.Stdin == nil {
		return -1, errors.New("cat-file stdin is nil")
	}
	buf := make([]byte, 4096)
	var acc []byte
	for {
		if ctx != nil && ctx.Err() != nil {
			return -1, ctx.Err()
		}
		n, err := spec.Stdin.Read(buf)
		if n > 0 {
			r.noteChunk(buf[:n])
			acc = append(acc, buf[:n]...)
			for {
				i := bytes.IndexByte(acc, '\n')
				if i < 0 {
					break
				}
				oid := strings.TrimSpace(string(acc[:i]))
				acc = acc[i+1:]
				obj, ok := r.byOID[oid]
				var werr error
				if ok && obj.missing {
					_, werr = fmt.Fprintf(stdout, "%s missing\n", oid)
				} else if !ok {
					_, werr = fmt.Fprintf(stdout, "%s missing\n", oid)
				} else {
					_, werr = fmt.Fprintf(stdout, "%s %s %d\n", oid, obj.kind, obj.size)
				}
				if werr != nil {
					return -1, werr
				}
				if obj.missing && r.extraCatWrite != nil {
					_, werr = io.WriteString(stdout, "unread output\n")
					if err := ctx.Err(); err != nil {
						werr = err
					}
					r.extraCatWrite <- werr
					return 0, werr
				}
			}
		}
		if err != nil {
			if errors.Is(err, io.EOF) || errors.Is(err, io.ErrClosedPipe) {
				return 0, nil
			}
			return -1, err
		}
	}
}

func (r *healthScanRunner) noteChunk(chunk []byte) {
	n := bytes.Count(chunk, []byte{'\n'})
	r.mu.Lock()
	r.catReads++
	if r.catReads == 1 && r.firstCatRead != nil {
		close(r.firstCatRead)
	}
	if n > r.maxNewlines {
		r.maxNewlines = n
	}
	r.mu.Unlock()
}

func gitArgCommand(args []string) string {
	for i := 0; i < len(args); i++ {
		if args[i] == "-c" {
			i++
			continue
		}
		if strings.HasPrefix(args[i], "-") {
			continue
		}
		return args[i]
	}
	return ""
}

func TestCollectHealthCatFileExitDoesNotStall(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("shell git shim")
	}
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, ".git"), 0o755); err != nil {
		t.Fatal(err)
	}
	var lines bytes.Buffer
	for i := 0; i < 40; i++ {
		fmt.Fprintf(&lines, "%040x path-%02d\n", i+1, i)
	}
	listPath := filepath.Join(dir, "rev-list.txt")
	if err := os.WriteFile(listPath, lines.Bytes(), 0o644); err != nil {
		t.Fatal(err)
	}
	bin := writeGitShim(t, gitShimScript(listPath, false, false))
	client := newRealGitClient(t, bin)

	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	start := time.Now()
	report, err := client.CollectHealth(ctx, dir, 30)
	elapsed := time.Since(start)
	t.Logf("early cat-file exit took %s err=%v", elapsed, err)
	if elapsed >= 2*time.Second {
		t.Fatalf("early cat-file exit took %v, want under 2s (err=%v)", elapsed, err)
	}
	if err == nil {
		t.Fatalf("expected cat-file failure, report=%+v", report)
	}
	if !strings.Contains(err.Error(), "cat-file failed") {
		t.Fatalf("error %q missing git message", err.Error())
	}
}

func TestCollectHealthRevListBackpressure(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("shell git shim")
	}
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, ".git"), 0o755); err != nil {
		t.Fatal(err)
	}
	bin := writeGitShim(t, gitShimScript("", true, false))
	client := newRealGitClient(t, bin)

	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	start := time.Now()
	report, err := client.CollectHealth(ctx, dir, 30)
	elapsed := time.Since(start)
	t.Logf("backpressure test took %s err=%v files=%d", elapsed, err, len(report.LargeFiles))
	if err != nil {
		t.Fatalf("slow cat-file should finish within the scan deadline: %v", err)
	}
	if len(report.LargeFiles) != 2 || report.LargeFiles[0].Path != "two.dat" ||
		report.LargeFiles[0].Size != 2 || report.LargeFiles[1].Path != "one.dat" ||
		report.LargeFiles[1].Size != 1 {
		t.Fatalf("slow scan returned incomplete or misordered files: %+v", report.LargeFiles)
	}
}

func newRealGitClient(t *testing.T, bin string) *gitcli.GitClient {
	t.Helper()
	client, err := gitcli.NewClient(gitcli.ClientOptions{GitBinary: bin})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	return client
}

func writeGitShim(t *testing.T, script string) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "git")
	if err := os.WriteFile(path, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	return path
}

func gitShimScript(listPath string, slowDrain, missingExit bool) string {
	var revList, catFile string
	if missingExit {
		revList = `    (printf '%s\n' 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa gone.dat')
    exit 0
`
		catFile = `    IFS= read -r oid || oid=unknown
    printf 'fatal: GITWAVE_HEALTH_EXIT23\n' >&2
    printf '%s missing\n' "$oid"
    exit 23
`
	} else if slowDrain {
		// Two short writes that fit in any pipe. The subshell flushes the
		// first line before the sleep, so rev-list can exit while cat-file
		// is still holding the consumer on the first oid.
		revList = `    (printf '%s\n' 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa one.dat')
    sleep 1
    (printf '%s\n' 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb two.dat')
    exit 0
`
		catFile = `    IFS= read -r oid || exit 0
    sleep 8
    printf '%s blob 1\n' "$oid"
    IFS= read -r oid || exit 0
    printf '%s blob 2\n' "$oid"
    exit 0
`
	} else {
		revList = fmt.Sprintf("    cat %s\n    exit 0\n", shellQuote(listPath))
		catFile = "    printf 'fatal: cat-file failed\\n' >&2\n    exit 1\n"
	}
	return fmt.Sprintf(`#!/bin/sh
cmd=
skip=0
for arg in "$@"; do
  if [ "$skip" -eq 1 ]; then
    skip=0
    continue
  fi
  case "$arg" in
    -c) skip=1 ;;
    -*) ;;
    *) cmd=$arg; break ;;
  esac
done
case "$cmd" in
  count-objects)
    printf 'count: 1\nsize: 1\npacks: 1\nsize-pack: 1\n'
    exit 0
    ;;
  for-each-ref)
    exit 0
    ;;
  rev-list)
%s    ;;
  cat-file)
%s    ;;
  *)
    printf 'unexpected git command %%s\n' "$cmd" >&2
    exit 1
    ;;
esac
`, revList, catFile)
}

func shellQuote(s string) string {
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}
