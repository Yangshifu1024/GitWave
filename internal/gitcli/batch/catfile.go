package batch

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"io"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

const defaultIdleTimeout = 60 * time.Second

// BlobHeader holds metadata parsed from `git cat-file --batch` / `--batch-check`.
type BlobHeader struct {
	OID     string
	Type    string
	Size    int64
	Missing bool
}

// ErrObjectTooLarge is returned when an object's byte size exceeds maxBytes.
var ErrObjectTooLarge = errors.New("git object exceeds size limit")

// CatFilePool manages persistent per-repository `git cat-file --batch` and `--batch-check`
// child processes to avoid repeated process-spawn overhead when reading blobs.
type CatFilePool struct {
	env         []string
	gitBinary   string
	idleTimeout time.Duration

	mu     sync.Mutex
	repos  map[string]*repoCatFile
	closed bool

	stopCh chan struct{}
	wg     sync.WaitGroup
}

type repoCatFile struct {
	readers  [2]*catFileProc
	check    *catFileProc
	active   int
	inFlight sync.WaitGroup
	lastUsed time.Time
}

type catFileProc struct {
	mu       sync.Mutex
	repoPath string
	env      []string
	gitBin   string
	slot     chan struct{}
	modeArg  string // "--batch" or "--batch-check"

	cmd    *exec.Cmd
	stdin  io.WriteCloser
	stdout *bufio.Reader
	waitCh chan struct{}
}

// NewCatFilePool creates a persistent cat-file process pool with idle eviction.
func NewCatFilePool(gitBinary string, idleTimeout time.Duration) *CatFilePool {
	if gitBinary == "" {
		gitBinary = "git"
	}
	if idleTimeout <= 0 {
		idleTimeout = defaultIdleTimeout
	}
	p := &CatFilePool{
		gitBinary:   gitBinary,
		env:         oscommands.MergeEnv(execEnv(), "LC_ALL=C", "GIT_TERMINAL_PROMPT=0", "GIT_OPTIONAL_LOCKS=0"),
		idleTimeout: idleTimeout,
		repos:       make(map[string]*repoCatFile),
		stopCh:      make(chan struct{}),
	}
	tick := idleTimeout / 2
	if tick < 100*time.Millisecond {
		tick = 100 * time.Millisecond
	}
	if tick > 15*time.Second {
		tick = 15 * time.Second
	}
	p.wg.Add(1)
	go p.reapLoop(tick)
	return p
}

func (p *CatFilePool) reapLoop(interval time.Duration) {
	defer p.wg.Done()
	ticker := time.NewTicker(interval)
	defer ticker.Stop()
	for {
		select {
		case <-p.stopCh:
			return
		case now := <-ticker.C:
			p.evictIdle(now)
		}
	}
}

func (p *CatFilePool) evictIdle(now time.Time) {
	p.mu.Lock()
	var expired []*repoCatFile
	for key, entry := range p.repos {
		if entry.active == 0 && now.Sub(entry.lastUsed) >= p.idleTimeout {
			delete(p.repos, key)
			expired = append(expired, entry)
		}
	}
	p.mu.Unlock()
	for _, entry := range expired {
		entry.close()
	}
}

func (p *CatFilePool) entryFor(repoPath string) (*repoCatFile, error) {
	key := filepath.Clean(repoPath)
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.closed {
		return nil, errors.New("cat-file pool is closed")
	}
	entry, ok := p.repos[key]
	if !ok {
		entry = &repoCatFile{
			check: &catFileProc{env: p.env, repoPath: key, gitBin: p.gitBinary, modeArg: "--batch-check"},
		}
		for i := range entry.readers {
			entry.readers[i] = &catFileProc{env: p.env, repoPath: key, gitBin: p.gitBinary, modeArg: "--batch", slot: make(chan struct{}, 1)}
		}
		p.repos[key] = entry
	}
	entry.active++
	entry.inFlight.Add(1)
	return entry, nil
}

func (p *CatFilePool) release(entry *repoCatFile) {
	p.mu.Lock()
	entry.active--
	entry.lastUsed = time.Now()
	entry.inFlight.Done()
	p.mu.Unlock()
}

func (entry *repoCatFile) close() {
	entry.inFlight.Wait()
	for _, reader := range entry.readers {
		reader.close()
	}
	entry.check.close()
}

// Check queries object metadata via persistent `git cat-file --batch-check`.
func (p *CatFilePool) Check(ctx context.Context, repoPath, spec string) (BlobHeader, error) {
	if err := validateSpec(spec); err != nil {
		return BlobHeader{}, err
	}
	entry, err := p.entryFor(repoPath)
	if err != nil {
		return BlobHeader{}, err
	}
	defer p.release(entry)
	_, hdr, err := entry.check.query(ctx, spec, false, 0)
	return hdr, err
}

// Read reads an object's bytes via persistent `git cat-file --batch`, respecting maxBytes if > 0.
func (p *CatFilePool) Read(ctx context.Context, repoPath, spec string, maxBytes int64) ([]byte, BlobHeader, error) { //nolint:contextcheck // Preserve the nil-context fallback; supplied contexts govern waiting and reads.
	if err := validateSpec(spec); err != nil {
		return nil, BlobHeader{}, err
	}
	entry, err := p.entryFor(repoPath)
	if err != nil {
		return nil, BlobHeader{}, err
	}
	defer p.release(entry)
	if ctx == nil {
		ctx = context.Background()
	}
	// Prefer the first pipe for sequential reads. A concurrent read independently
	// leases the second pipe, and metadata checks always use a separate process.
	first, second := entry.readers[0], entry.readers[1]
	reader := first
	select {
	case first.slot <- struct{}{}:
	default:
		select {
		case first.slot <- struct{}{}:
		case second.slot <- struct{}{}:
			reader = second
		case <-ctx.Done():
			return nil, BlobHeader{}, ctx.Err()
		}
	}
	defer func() { <-reader.slot }()
	return reader.query(ctx, spec, true, maxBytes)
}

// CloseRepo terminates persistent cat-file processes for repoPath.
func (p *CatFilePool) CloseRepo(repoPath string) {
	key := filepath.Clean(repoPath)
	p.mu.Lock()
	entry, ok := p.repos[key]
	if ok {
		delete(p.repos, key)
	}
	p.mu.Unlock()

	if entry != nil {
		entry.close()
	}
}

// Close shuts down the reaper goroutine and all persistent cat-file processes.
func (p *CatFilePool) Close() error {
	p.mu.Lock()
	if p.closed {
		p.mu.Unlock()
		return nil
	}
	p.closed = true
	entries := make([]*repoCatFile, 0, len(p.repos))
	for k, v := range p.repos {
		entries = append(entries, v)
		delete(p.repos, k)
	}
	p.mu.Unlock()

	close(p.stopCh)
	p.wg.Wait()

	for _, entry := range entries {
		entry.close()
	}
	return nil
}

func validateSpec(spec string) error {
	if spec == "" || strings.ContainsAny(spec, "\r\n\x00") {
		return fmt.Errorf("invalid cat-file object spec")
	}
	return nil
}

func (c *catFileProc) query(ctx context.Context, spec string, readBody bool, maxBytes int64) ([]byte, BlobHeader, error) { //nolint:contextcheck // Preserve the nil-context fallback; supplied contexts govern waiting and reads.
	if ctx == nil {
		ctx = context.Background()
	}
	if err := ctx.Err(); err != nil {
		return nil, BlobHeader{}, err
	}

	c.mu.Lock()
	defer c.mu.Unlock()

	var lastErr error
	for attempt := 0; attempt < 2; attempt++ {
		if err := c.ensureStartedLocked(); err != nil {
			return nil, BlobHeader{}, err
		}

		// Cancel watcher kills the child process if ctx cancels mid-read, unblocking pipes.
		watchExited := make(chan struct{})
		cmdSnapshot := c.cmd
		stop := context.AfterFunc(ctx, func() {
			defer close(watchExited)
			oscommands.KillProcessTree(cmdSnapshot)
		})
		data, hdr, err := c.roundTripLocked(spec, readBody, maxBytes)
		if !stop() {
			<-watchExited
		}

		if ctx.Err() != nil {
			c.stopLocked()
			return nil, BlobHeader{}, ctx.Err()
		}
		if err == nil || errors.Is(err, ErrObjectTooLarge) {
			return data, hdr, err
		}

		lastErr = err
		c.stopLocked()
	}
	return nil, BlobHeader{}, lastErr
}

func (c *catFileProc) roundTripLocked(spec string, readBody bool, maxBytes int64) ([]byte, BlobHeader, error) {
	if _, err := io.WriteString(c.stdin, spec+"\n"); err != nil {
		return nil, BlobHeader{}, err
	}
	line, err := c.stdout.ReadString('\n')
	if err != nil {
		return nil, BlobHeader{}, err
	}
	hdr, err := parseBatchHeader(line)
	if err != nil {
		return nil, BlobHeader{}, err
	}
	if hdr.Missing || !readBody {
		return nil, hdr, nil
	}
	var buf []byte
	tooLarge := maxBytes > 0 && hdr.Size > maxBytes
	if tooLarge {
		if _, err := io.CopyN(io.Discard, c.stdout, hdr.Size); err != nil {
			return nil, BlobHeader{}, err
		}
	} else {
		buf = make([]byte, hdr.Size)
		if _, err := io.ReadFull(c.stdout, buf); err != nil {
			return nil, BlobHeader{}, err
		}
	}
	// Each --batch record is followed by a single '\n' delimiter.
	delim, err := c.stdout.ReadByte()
	if err != nil {
		return nil, BlobHeader{}, err
	}
	if delim != '\n' {
		return nil, BlobHeader{}, fmt.Errorf("unexpected cat-file trailing delimiter %q", delim)
	}
	if tooLarge {
		return nil, hdr, fmt.Errorf("%w: %d > %d", ErrObjectTooLarge, hdr.Size, maxBytes)
	}
	return buf, hdr, nil
}

func parseBatchHeader(line string) (BlobHeader, error) {
	trimmed := strings.TrimRight(line, "\r\n")
	if strings.HasSuffix(trimmed, " missing") {
		return BlobHeader{Missing: true}, nil
	}
	fields := strings.Fields(trimmed)
	if len(fields) != 3 {
		return BlobHeader{}, fmt.Errorf("unexpected cat-file header %q", trimmed)
	}
	size, err := strconv.ParseInt(fields[2], 10, 64)
	if err != nil || size < 0 {
		return BlobHeader{}, fmt.Errorf("invalid cat-file size in %q", trimmed)
	}
	return BlobHeader{
		OID:  fields[0],
		Type: fields[1],
		Size: size,
	}, nil
}

func (c *catFileProc) ensureStartedLocked() error {
	if c.cmd != nil {
		select {
		case <-c.waitCh:
			c.stopLocked()
		default:
			return nil
		}
	}
	cmd := exec.Command(c.gitBin, "-c", "core.quotepath=false", "cat-file", c.modeArg)
	cmd.Dir = c.repoPath
	// Preserve process environment so git finds system/user config when needed.
	cmd.Env = c.env
	oscommands.ConfigureCmd(cmd)

	stdin, err := cmd.StdinPipe()
	if err != nil {
		return err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		_ = stdin.Close()
		return err
	}
	cmd.Stderr = io.Discard

	if err := cmd.Start(); err != nil {
		_ = stdin.Close()
		_ = stdout.Close()
		return err
	}
	waitCh := make(chan struct{})
	go func() {
		_ = cmd.Wait()
		close(waitCh)
	}()

	c.cmd = cmd
	c.stdin = stdin
	c.stdout = bufio.NewReaderSize(stdout, 64*1024)
	c.waitCh = waitCh
	return nil
}

func (c *catFileProc) close() {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.stopLocked()
}

func (c *catFileProc) stopLocked() {
	if c.stdin != nil {
		_ = c.stdin.Close()
		c.stdin = nil
	}
	if c.cmd != nil {
		select {
		case <-c.waitCh:
		case <-time.After(500 * time.Millisecond):
			oscommands.KillProcessTree(c.cmd)
			<-c.waitCh
		}
		c.cmd = nil
	}
	c.stdout = nil
	c.waitCh = nil
}
