package gitcli_test

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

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
		assertHealthScanFailed(t, runner, errcodes.GitError)
	})
	t.Run("cat-file", func(t *testing.T) {
		runner := newHealthScanRunner([]healthObject{{
			oid:  fmt.Sprintf("%040x", 1),
			path: "only.dat",
			kind: "blob",
			size: 10,
		}})
		runner.fail["cat-file"] = "fatal: cat-file failed\n"
		assertHealthScanFailed(t, runner, errcodes.GitError)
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

func assertHealthScanFailed(t *testing.T, runner *healthScanRunner, code string) {
	t.Helper()
	client := newHealthClient(t, runner)
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	report, err := client.CollectHealth(ctx, t.TempDir(), 30)
	if err == nil {
		t.Fatalf("expected object-scan error, report=%+v", report)
	}
	assertErrCode(t, err, code)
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
	oid  string
	path string
	kind string
	size int64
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
	if ctx != nil && ctx.Err() != nil {
		return -1, ctx.Err()
	}
	sub := gitArgCommand(spec.Args)
	r.mu.Lock()
	if sub == "rev-list" || sub == "cat-file" {
		r.timeouts[sub] = spec.Timeout
	}
	failMsg := r.fail[sub]
	r.mu.Unlock()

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
			// A real process exit closes stdin. io.Pipe has no buffer, so leave
			// the reader open and the caller's write blocks forever.
			if closer, ok := spec.Stdin.(io.Closer); ok {
				_ = closer.Close()
			}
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
				if !ok {
					_, werr = fmt.Fprintf(stdout, "%s missing\n", oid)
				} else {
					_, werr = fmt.Fprintf(stdout, "%s %s %d\n", oid, obj.kind, obj.size)
				}
				if werr != nil {
					return -1, werr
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
