package gitcli

import (
	"bufio"
	"bytes"
	"container/heap"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

const (
	// healthScanTimeout bounds rev-list and cat-file while collecting large blobs.
	// CmdSpec.Timeout must be positive: a zero value makes ExecRunner apply
	// DefaultTimeout (30s), which is too short for a full object scan.
	healthScanTimeout = 5 * time.Minute

	// healthCmdExitWait is how long a parser error waits for git to exit on
	// its own before the scan context is cancelled.
	healthCmdExitWait = 2 * time.Second

	// healthTopBlobCount is the most large blobs CollectHealth retains.
	healthTopBlobCount = 10

	// healthScanMaxLine bounds one rev-list or cat-file line so a missing
	// newline cannot grow without limit.
	healthScanMaxLine = 1024 * 1024

	// healthStderrCap is the retained stderr from the object scan.
	healthStderrCap = 64 << 10
)

// LargeFile describes a large blob discovered in repository history.
type LargeFile struct {
	Path string `json:"path"`
	OID  string `json:"oid"`
	Size int64  `json:"size"`
}

// HealthReport summarizes repository storage health, stale branches, and top large blobs.
type HealthReport struct {
	LooseObjects  int64       `json:"loose_objects"`
	PackCount     int64       `json:"pack_count"`
	RepoSizeBytes int64       `json:"repo_size_bytes"`
	StaleBranches []string    `json:"stale_branches"`
	LargeFiles    []LargeFile `json:"large_files"`
}

// CollectHealth inspects object counts, stale local branches (older than staleDays), and largest blobs.
func (c *GitClient) CollectHealth(ctx context.Context, repoPath string, staleDays int) (HealthReport, error) {
	if staleDays <= 0 {
		staleDays = 90
	}
	report := HealthReport{
		StaleBranches: []string{},
		LargeFiles:    []LargeFile{},
	}

	// 1. Object storage metrics via `git count-objects -v`
	coRes, err := c.RunRead(ctx, repoPath, "count-objects", "-v")
	if err != nil || coRes.ExitCode != 0 {
		return report, ClassifyGitError("count-objects", coRes, err)
	}
	var sizeKiB, sizePackKiB int64
	for _, line := range strings.Split(strings.ReplaceAll(string(coRes.Stdout), "\r\n", "\n"), "\n") {
		k, v, ok := strings.Cut(line, ":")
		if !ok {
			continue
		}
		val, pErr := strconv.ParseInt(strings.TrimSpace(v), 10, 64)
		if pErr != nil {
			continue
		}
		switch strings.TrimSpace(k) {
		case "count":
			report.LooseObjects = val
		case "packs":
			report.PackCount = val
		case "size":
			sizeKiB = val
		case "size-pack":
			sizePackKiB = val
		}
	}
	report.RepoSizeBytes = (sizeKiB + sizePackKiB) * 1024

	// 2. Stale local branches. Failures stay best-effort; the object scan below does not.
	cutoff := time.Now().Add(-time.Duration(staleDays) * 24 * time.Hour).Unix()
	branches, bErr := c.ListBranches(ctx, repoPath)
	if bErr == nil {
		for _, b := range branches {
			if b.Kind == "local" && !b.IsCurrent && b.LastCommitTime > 0 && b.LastCommitTime < cutoff {
				report.StaleBranches = append(report.StaleBranches, b.Name)
			}
		}
	}

	// 3. Top large blobs. Stream rev-list into cat-file and keep a bounded heap.
	files, scanErr := c.collectTopBlobs(ctx, repoPath)
	if scanErr != nil {
		return report, scanErr
	}
	report.LargeFiles = files
	return report, nil
}

// collectTopBlobs streams reachable objects and returns the largest blobs.
// rev-list and cat-file run under one read lock. Only one request is in flight,
// and the heap never holds more than healthTopBlobCount entries, so paths and
// command output are not retained for the whole repository.
func (c *GitClient) collectTopBlobs(ctx context.Context, repoPath string) ([]LargeFile, error) {
	key := c.lockKey(ctx, repoPath)
	var files []LargeFile
	err := c.locker.WithReadLock(ctx, key, func() error {
		var scanErr error
		files, scanErr = c.streamTopBlobs(ctx, repoPath)
		return scanErr
	})
	if err != nil {
		// WithReadLock returns a raw context error if the wait is cancelled.
		// Scan failures are already classified AppErrors.
		var appErr *domain.AppError
		if errors.As(err, &appErr) {
			return nil, err
		}
		if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
			return nil, ClassifyContextError(err)
		}
		return nil, err
	}
	if files == nil {
		files = []LargeFile{}
	}
	return files, nil
}

type gitCmdResult struct {
	code   int
	err    error
	stderr []byte
}

func (c *GitClient) streamTopBlobs(ctx context.Context, repoPath string) ([]LargeFile, error) {
	scanCtx, cancel := context.WithTimeout(ctx, healthScanTimeout)
	defer cancel()

	// cat-file stdin is an *os.File so Cmd.Wait does not copy it. A pipe reader
	// would keep Wait blocked after cat-file exits until that reader is closed.
	stdinR, stdinW, pipeErr := os.Pipe()
	if pipeErr != nil {
		return nil, ClassifyGitError("cat-file", oscommands.Result{}, pipeErr)
	}
	defer func() {
		_ = stdinR.Close()
		_ = stdinW.Close()
	}()

	// Keep rev-list's buffered output in the OS pipe after it exits. A
	// runner-managed copy could detach while cat-file is still processing
	// the previous object and leave a successful scan with truncated output.
	revR, revW, pipeErr := os.Pipe()
	if pipeErr != nil {
		return nil, ClassifyGitError("rev-list", oscommands.Result{}, pipeErr)
	}
	oidR, oidW := io.Pipe()
	catOutR, catOutW := io.Pipe()
	defer func() {
		_ = revR.Close()
		_ = revW.Close()
		_ = oidR.Close()
		_ = oidW.Close()
		_ = catOutR.Close()
		_ = catOutW.Close()
	}()

	// Close the consumer's read end and both ends of the io.Pipes to unblock
	// the scan. The rev-list goroutine owns revW until RunStream returns:
	// closing it here could race with Cmd.Start inheriting its descriptor.
	go func() {
		<-scanCtx.Done()
		err := scanCtx.Err()
		_ = oidR.CloseWithError(err)
		_ = oidW.CloseWithError(err)
		_ = catOutR.CloseWithError(err)
		_ = catOutW.CloseWithError(err)
		_ = revR.Close()
	}()

	var closeStdin sync.Once
	closeCatStdin := func() {
		closeStdin.Do(func() { _ = stdinW.Close() })
	}
	copyDone := make(chan error, 1)
	go func() {
		_, copyErr := io.Copy(stdinW, oidR)
		closeCatStdin()
		copyDone <- copyErr
	}()

	revDone := make(chan gitCmdResult, 1)
	go func() {
		res := c.runHealthCmd(scanCtx, repoPath, revW, nil, "rev-list", "--objects", "--all")
		_ = revW.Close()
		if res.err != nil || res.code != 0 {
			cancel()
		}
		revDone <- res
	}()

	catDone := make(chan gitCmdResult, 1)
	go func() {
		res := c.runHealthCmd(scanCtx, repoPath, catOutW, stdinR, "cat-file", "--batch-check=%(objectname) %(objecttype) %(objectsize)")
		_ = catOutW.Close()
		// Drop the read end so a copy blocked on the write end gets EPIPE,
		// and fail the oid pipe so correlate's Write unblocks.
		_ = stdinR.Close()
		_ = oidR.CloseWithError(healthUnblockError(res))
		res = res.withCopyErr(<-copyDone)
		if res.err != nil || res.code != 0 {
			cancel()
		}
		catDone <- res
	}()

	files, scanErr := correlateTopBlobs(scanCtx, revR, oidW, catOutR)
	if ctx.Err() != nil {
		// Caller cancellation beats the git exit and the parser error.
		cancel()
		_ = oidW.Close()
		revRes := <-revDone
		catRes := <-catDone
		return finishHealthScan(ctx, scanCtx, files, scanErr, revRes, catRes)
	}
	if scanErr != nil {
		// Let cat-file and rev-list exit on their own. Cancelling here would
		// kill cat-file before Wait records a non-zero status. EPIPE from
		// closing stdin is teardown, not a substantive failure.
		_ = oidW.Close()
		closeCatStdin()
		_ = catOutR.Close()
		// Discard remaining rev-list output while waiting for the real exit.
		// Closing its direct pipe now could give Git a broken pipe and hide
		// the parser error or cat-file diagnostic that started teardown.
		discarded := make(chan struct{})
		go func() {
			defer close(discarded)
			_, _ = io.Copy(io.Discard, revR)
		}()
		revRes, catRes := waitHealthCmds(healthCmdExitWait, revDone, catDone, cancel)
		_ = revR.Close()
		<-discarded
		return finishHealthScan(ctx, scanCtx, files, scanErr, revRes, catRes)
	}
	_ = oidW.Close()

	revRes := <-revDone
	catRes := <-catDone
	return finishHealthScan(ctx, scanCtx, files, scanErr, revRes, catRes)
}

// waitHealthCmds waits for both git commands. On timeout it cancels the scan
// and collects the killed results.
func waitHealthCmds(timeout time.Duration, revDone, catDone <-chan gitCmdResult, cancel context.CancelFunc) (gitCmdResult, gitCmdResult) {
	var revRes, catRes gitCmdResult
	revC, catC := revDone, catDone
	timer := time.NewTimer(timeout)
	defer timer.Stop()
	for revC != nil || catC != nil {
		select {
		case res := <-revC:
			revRes = res
			revC = nil
		case res := <-catC:
			catRes = res
			catC = nil
		case <-timer.C:
			cancel()
			if revC != nil {
				revRes = <-revDone
			}
			if catC != nil {
				catRes = <-catDone
			}
			return revRes, catRes
		}
	}
	return revRes, catRes
}

func healthUnblockError(res gitCmdResult) error {
	if res.err != nil {
		return res.err
	}
	if res.code != 0 {
		msg := strings.TrimSpace(string(res.stderr))
		if msg == "" {
			return fmt.Errorf("cat-file exited %d", res.code)
		}
		return fmt.Errorf("cat-file exited %d: %s", res.code, msg)
	}
	return nil
}

func (res gitCmdResult) withCopyErr(copyErr error) gitCmdResult {
	if copyErr == nil || errors.Is(copyErr, io.EOF) {
		return res
	}
	// A close or copy failure must not hide a git exit or a context error.
	if res.err != nil || res.code != 0 {
		return res
	}
	res.err = copyErr
	return res
}

func (c *GitClient) runHealthCmd(ctx context.Context, repoPath string, stdout io.Writer, stdin io.Reader, args ...string) gitCmdResult {
	spec := c.builder.Build(repoPath, true, false, args...)
	spec.Stdin = stdin
	spec.Timeout = healthScanTimeout
	spec.StdoutFile, _ = stdout.(*os.File)
	stderr := &cappedBuffer{max: healthStderrCap}
	code, err := c.runner.RunStream(ctx, spec, stdout, stderr)
	return gitCmdResult{code: code, err: err, stderr: stderr.bytes()}
}

const healthStderrTruncated = "\n...[stderr truncated]"

// cappedBuffer keeps the head of a stream and discards the rest so the
// producer can finish. The truncation marker is included in the cap.
// Write and bytes share a mutex: RunStream can return while the stderr
// copy is still inside Write.
type cappedBuffer struct {
	mu        sync.Mutex
	buf       bytes.Buffer
	max       int
	truncated bool
}

func (b *cappedBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.truncated {
		return len(p), nil
	}
	room := b.max - len(healthStderrTruncated) - b.buf.Len()
	if room < 0 {
		room = 0
	}
	if len(p) <= room {
		_, _ = b.buf.Write(p)
		return len(p), nil
	}
	if room > 0 {
		_, _ = b.buf.Write(p[:room])
	}
	_, _ = b.buf.WriteString(healthStderrTruncated)
	b.truncated = true
	return len(p), nil
}

func (b *cappedBuffer) bytes() []byte {
	b.mu.Lock()
	defer b.mu.Unlock()
	return append([]byte(nil), b.buf.Bytes()...)
}

// correlateTopBlobs reads rev-list one line at a time and asks cat-file for that
// object before reading the next line. The in-flight set is a single path.
func correlateTopBlobs(ctx context.Context, revOut io.Reader, catIn io.Writer, catOut io.Reader) ([]LargeFile, error) {
	revScan := bufio.NewScanner(revOut)
	catScan := bufio.NewScanner(catOut)
	revScan.Buffer(make([]byte, 0, 4096), healthScanMaxLine)
	catScan.Buffer(make([]byte, 0, 4096), healthScanMaxLine)

	top := &largeFileHeap{}
	for revScan.Scan() {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		oid, path, ok := splitRevListObject(revScan.Text())
		if !ok {
			continue
		}
		if _, err := io.WriteString(catIn, oid+"\n"); err != nil {
			return nil, err
		}
		if !catScan.Scan() {
			if err := catScan.Err(); err != nil {
				return nil, err
			}
			if err := ctx.Err(); err != nil {
				return nil, err
			}
			return nil, fmt.Errorf("cat-file closed before answering %s", oid)
		}
		size, isBlob, err := parseBlobCheck(catScan.Text(), oid)
		if err != nil {
			return nil, err
		}
		if isBlob {
			considerLargeFile(top, LargeFile{OID: oid, Path: path, Size: size})
		}
	}
	if err := revScan.Err(); err != nil {
		return nil, err
	}
	return drainLargeFiles(top), nil
}

func splitRevListObject(line string) (oid, path string, ok bool) {
	line = strings.TrimRight(line, "\r")
	oid, path, found := strings.Cut(line, " ")
	if !found {
		return "", "", false
	}
	oid = strings.TrimSpace(oid)
	path = strings.TrimSpace(path)
	if oid == "" || path == "" {
		return "", "", false
	}
	return oid, path, true
}

func parseBlobCheck(line, wantOID string) (size int64, isBlob bool, err error) {
	line = strings.TrimRight(line, "\r")
	fields := strings.Fields(line)
	if len(fields) == 0 {
		return 0, false, fmt.Errorf("empty cat-file response for %s", wantOID)
	}
	if fields[0] != wantOID {
		return 0, false, fmt.Errorf("cat-file response %q does not match requested %s", line, wantOID)
	}
	if len(fields) != 3 {
		return 0, false, fmt.Errorf("cat-file response %q for %s", line, wantOID)
	}
	switch fields[1] {
	case "commit", "tree", "tag":
		if _, perr := strconv.ParseInt(fields[2], 10, 64); perr != nil {
			return 0, false, fmt.Errorf("cat-file size %q for %s", fields[2], wantOID)
		}
		return 0, false, nil
	case "blob":
		size, err = strconv.ParseInt(fields[2], 10, 64)
		if err != nil {
			return 0, false, fmt.Errorf("cat-file blob size %q for %s", fields[2], wantOID)
		}
		return size, true, nil
	default:
		return 0, false, fmt.Errorf("cat-file type %q for %s", fields[1], wantOID)
	}
}

func finishHealthScan(ctx, scanCtx context.Context, files []LargeFile, scanErr error, revRes, catRes gitCmdResult) ([]LargeFile, error) {
	if err := ctx.Err(); err != nil {
		return nil, ClassifyContextError(err)
	}
	if err := scanCtx.Err(); errors.Is(err, context.DeadlineExceeded) {
		return nil, classifyContextError(err, healthScanTimeout)
	}
	if err := substantiveHealthCmdError("rev-list", revRes); err != nil {
		return nil, err
	}
	if err := substantiveHealthCmdError("cat-file", catRes); err != nil {
		return nil, err
	}
	if scanErr != nil && !healthTeardownErr(scanErr) {
		return nil, healthCmdError("cat-file", gitCmdResult{err: scanErr})
	}
	if err := scanCtx.Err(); err != nil {
		return nil, ClassifyContextError(err)
	}
	if err := teardownHealthCmdError("rev-list", revRes); err != nil {
		return nil, err
	}
	if err := teardownHealthCmdError("cat-file", catRes); err != nil {
		return nil, err
	}
	if files == nil {
		files = []LargeFile{}
	}
	return files, nil
}

// healthTeardownErr is a closed pipe or this scan's own cancel. A deadline is
// not teardown: that is the health scan timeout and must still be returned.
func healthTeardownErr(err error) bool {
	return err != nil && (errors.Is(err, io.EOF) ||
		errors.Is(err, io.ErrClosedPipe) || errors.Is(err, os.ErrClosed) ||
		errors.Is(err, syscall.EPIPE) ||
		errors.Is(err, context.Canceled))
}

// substantiveHealthCmdError reports a git failure that is not pipe teardown.
// A non-zero exit wins even when shutdown also closed a pipe.
func substantiveHealthCmdError(op string, res gitCmdResult) error {
	if res.err != nil && !healthTeardownErr(res.err) {
		return healthCmdError(op, res)
	}
	if res.code != 0 && !errors.Is(res.err, context.Canceled) {
		cleaned := res
		if healthTeardownErr(res.err) {
			cleaned.err = nil
		}
		return healthCmdError(op, cleaned)
	}
	return nil
}

func teardownHealthCmdError(op string, res gitCmdResult) error {
	if res.err == nil || !healthTeardownErr(res.err) {
		return nil
	}
	if errors.Is(res.err, context.Canceled) || errors.Is(res.err, context.DeadlineExceeded) {
		return nil
	}
	return healthCmdError(op, res)
}

// healthCmdError classifies a git command failure using the scan's timeout.
func healthCmdError(op string, res gitCmdResult) error {
	if res.err == nil && res.code == 0 {
		return nil
	}
	if errors.Is(res.err, context.DeadlineExceeded) {
		return classifyContextError(res.err, healthScanTimeout)
	}
	return ClassifyGitError(op, oscommands.Result{Stderr: res.stderr, ExitCode: res.code}, res.err)
}

// largeFileHeap is a min-heap of blob sizes used to retain the largest N blobs.
type largeFileHeap []LargeFile

func (h largeFileHeap) Len() int           { return len(h) }
func (h largeFileHeap) Less(i, j int) bool { return h[i].Size < h[j].Size }
func (h largeFileHeap) Swap(i, j int)      { h[i], h[j] = h[j], h[i] }

func (h *largeFileHeap) Push(x any) { *h = append(*h, x.(LargeFile)) }

func (h *largeFileHeap) Pop() any {
	old := *h
	n := len(old)
	item := old[n-1]
	*h = old[:n-1]
	return item
}

func considerLargeFile(h *largeFileHeap, file LargeFile) {
	if h.Len() < healthTopBlobCount {
		heap.Push(h, file)
		return
	}
	if file.Size <= (*h)[0].Size {
		return
	}
	heap.Pop(h)
	heap.Push(h, file)
}

func drainLargeFiles(h *largeFileHeap) []LargeFile {
	if h == nil || h.Len() == 0 {
		return []LargeFile{}
	}
	out := make([]LargeFile, h.Len())
	for i := len(out) - 1; i >= 0; i-- {
		out[i] = heap.Pop(h).(LargeFile)
	}
	return out
}
