package gitcli

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// HistoryPageOptions configures one page of commit history.
// Cursor is empty for the first page. Later pages pass the previous page's
// NextCursor unchanged. That cursor anchors the walk on a commit boundary and
// carries the graph lane state. It is not a skip offset.
type HistoryPageOptions struct {
	// Session owns walks that should end when their view or filter closes.
	Session *HistorySession
	// Start restricts traversal to this commit and its ancestors.
	Start  string
	Limit  int
	Cursor string
	Query  string
	Author string
	Path   string
}

// historySHAPattern rejects revision arguments that are not commit ids.
var historySHAPattern = regexp.MustCompile(`^[0-9a-fA-F]{4,64}$`)

// acceptHistorySHA reports whether sha can be passed to git as a commit id.
// The all-zero id is what git prints for an unborn HEAD; it matches the hex
// pattern but is not a revision.
func acceptHistorySHA(sha string) bool {
	if !historySHAPattern.MatchString(sha) {
		return false
	}
	for i := 0; i < len(sha); i++ {
		if sha[i] != '0' {
			return true
		}
	}
	return false
}

type historySnap struct {
	fp       string
	signal   string
	total    uint32
	roots    []string
	detached []string
	refDirs  []string
}

func (s historySnap) clone() historySnap {
	s.roots = append([]string(nil), s.roots...)
	s.detached = append([]string(nil), s.detached...)
	s.refDirs = append([]string(nil), s.refDirs...)
	return s
}

// matchesLiveSignal reports whether the refs this snapshot was allowed to
// read are still the ones on disk. It does not consult a newer cache entry.
func (s historySnap) matchesLiveSignal(repoPath string) (bool, error) {
	if s.signal == "" {
		return false, nil
	}
	live, err := historyChangeSignal(repoPath, s.refDirs)
	if err != nil {
		return false, err
	}
	return live == s.signal, nil
}

type historySnapEntry struct {
	signal  string
	snap    historySnap
	refDirs []string
}

// historySnaps caches the ref fingerprint and total commit count until the
// inexpensive ref signal changes. A cache hit does not walk loose refs and does
// not run show-ref, rev-parse HEAD, or rev-list --count.
//
// historyWalkCap bounds how many of those walks the process keeps. A cursor
// for a walk that was dropped expires instead of skipping rows of another one.
var (
	historySnapMu        sync.Mutex
	historySnaps         = map[string]historySnapEntry{}
	historyOrdMu         historyMapLock
	historyWalkCap       = 8
	historyLogWalkSeq    atomic.Uint64
	historyLogWalkClock  atomic.Uint64
	historyLogWalksByID  = map[string]*historyLogWalk{}
	historyLogWalksByKey = map[historyLogWalkKey]*historyLogWalk{}
	historyStat          = os.Stat
	historyWalk          = filepath.WalkDir
	// historyAfterSnapshotRead runs after show-ref, rev-parse, and rev-list
	// return, so tests can move a ref before the signal is read again.
	historyAfterSnapshotRead func()
	// historyBeforeGitStart runs in the walk goroutine before Git is executed,
	// so a test can move a ref and delay the process.
	historyBeforeGitStart func()
	// historyBeforeWalkCheck runs after a snapshot is chosen and before that
	// snapshot's own signal is validated, so a test can publish a newer one.
	historyBeforeWalkCheck func()
	// historyAroundWalk runs after Git has begun reading the pinned snapshot
	// and before that walk is cached.
	historyAroundWalk func()
	// historyOnReadWait runs when a page is about to block on stdout.
	historyOnReadWait func()
	// historyOnLockWait runs when a page is about to wait for the walk gate.
	historyOnLockWait func()
	// historyOnMapLockWait runs when a cursor lookup is about to wait for the
	// global walk map lock.
	historyOnMapLockWait func()
	// historyConfigureStdout lets a test set a writer gate before Git runs.
	// Production leaves it nil and does not read or reset historyTestGate.
	historyConfigureStdout func(*retainBuf)
	// historyNoteWalkArgs records the git log arguments a test wants to see.
	historyNoteWalkArgs func([]string)
	// historyTestGate is a test fixture. The production walk must not touch it.
	historyTestGate int
	historyCopyMu   sync.Mutex
	historyCopy     historyCopyStats
)

// historyReadAhead is the most unread commit records a live walk retains.
const historyReadAhead = 4

// historyLogWalkKey is the identity of one saved walk. Query, author, and path
// stay separate fields so a newline inside one of them cannot alias another.
type historyLogWalkKey struct {
	session *HistorySession
	start   string
	repo    string
	fp      string
	query   string
	author  string
	path    string
}

type historyCopyStats struct {
	pos      int
	copied   int
	buffered int
	id       string
}

var (
	errWalkStale   = errors.New("history walk signal changed")
	errWalkExpired = errors.New("history walk expired")
)

type historyCursor struct {
	id    string
	pos   int
	lanes []string
}

var historyLogWalkIDPattern = regexp.MustCompile(`^w[0-9]+$`)

const logFormat = "%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%D%x1e"

// CommitLog returns up to max commits across all refs in topological order with graph lanes assigned.
func (c *GitClient) CommitLog(ctx context.Context, repoPath string, max int, filter string) ([]domain.CommitSummary, error) {
	if max <= 0 {
		max = 200
	}
	args := []string{"log", "--topo-order", "--all", "-n", strconv.Itoa(max), "--format=" + logFormat}
	if filter != "" {
		args = append(args, "--grep="+filter, "--regexp-ignore-case")
	}
	res, err := c.RunRead(ctx, repoPath, args...)
	if err != nil {
		return nil, ClassifyGitError("log", res, err)
	}
	if res.ExitCode != 0 {
		lower := strings.ToLower(string(res.Stderr))
		if strings.Contains(lower, "does not have any commits yet") || strings.Contains(lower, "your current branch") {
			return []domain.CommitSummary{}, nil
		}
		return nil, ClassifyGitError("log", res, err)
	}
	commits := parseCommitLogRecords(res.Stdout)
	assignLanes(commits)
	return commits, nil
}

// CommitLogPage returns a cursor-paginated history page bound to the repository's current ref snapshot.
// One topological walk is kept open for the filter. The first page reads only its own rows from
// that walk, and a later page seeks to the position stored in the cursor. It does not start a
// new --topo-order on the remaining roots. Lane state from the cursor is the starting point
// for this page's graph.
func (c *GitClient) CommitLogPage(ctx context.Context, repoPath string, opts HistoryPageOptions) (domain.CommitPage, error) {
	limit := opts.Limit
	if limit <= 0 {
		limit = 200
	}
	if opts.Start != "" && !acceptHistorySHA(opts.Start) {
		return domain.CommitPage{}, domain.NewProtocolError(errcodes.GitInvalidOID, "Invalid history starting commit.")
	}
	if opts.Path != "" {
		if err := RejectEscapingSyntax(opts.Path); err != nil {
			return domain.CommitPage{}, err
		}
	}
	repoKey := historyRepoKey(repoPath)
	if opts.Cursor != "" {
		snap, err := c.historySnapshot(ctx, repoPath)
		if err != nil {
			return domain.CommitPage{}, err
		}
		return c.commitLogContinued(ctx, repoKey, snap, opts, limit)
	}
	var lastStale error
	for attempt := 0; attempt < 3; attempt++ {
		snap, err := c.historySnapshot(ctx, repoPath)
		if err != nil {
			return domain.CommitPage{}, err
		}
		walk, err := c.prepareHistoryWalk(ctx, repoPath, repoKey, snap, opts)
		if errors.Is(err, errWalkStale) {
			lastStale = err
			continue
		}
		if err != nil {
			return domain.CommitPage{}, err
		}
		return commitLogFromWalk(ctx, walk, snap, nil, 0, limit)
	}
	if lastStale != nil {
		return domain.CommitPage{}, historyCursorExpired()
	}
	return domain.CommitPage{}, historyCursorExpired()
}

func (c *GitClient) commitLogContinued(ctx context.Context, repoKey string, snap historySnap, opts HistoryPageOptions, limit int) (domain.CommitPage, error) {
	parsed, ok := parseHistoryCursor(opts.Cursor, snap.fp)
	if !ok {
		return domain.CommitPage{}, historyCursorExpired()
	}
	walk, err := historyLogWalkByID(ctx, parsed.id)
	if err != nil {
		return domain.CommitPage{}, err
	}
	if walk == nil || !walk.same(repoKey, snap.fp, opts) {
		return domain.CommitPage{}, historyCursorExpired()
	}
	walk.touch()
	return commitLogFromWalk(ctx, walk, snap, parsed.lanes, parsed.pos, limit)
}

func commitLogFromWalk(ctx context.Context, walk *historyLogWalk, snap historySnap, lanes []string, pos, limit int) (domain.CommitPage, error) {
	rows, hasMore, err := walk.page(ctx, pos, limit)
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		return domain.CommitPage{}, err
	}
	if errors.Is(err, errWalkExpired) {
		return domain.CommitPage{}, historyCursorExpired()
	}
	if err != nil {
		return domain.CommitPage{}, err
	}
	nextLanes := continueLanes(rows, lanes)
	var nextCursor *string
	nextPos := pos + len(rows)
	if hasMore && nextPos > pos {
		encoded := encodeHistoryCursor(snap.fp, walk.id, nextPos, nextLanes)
		nextCursor = &encoded
	}
	scanned := uint32(nextPos)
	return domain.CommitPage{
		Commits:      rows,
		NextCursor:   nextCursor,
		HasMore:      hasMore,
		Scanned:      scanned,
		SnapshotSize: snap.total,
	}, nil
}

func filterHistorySHAs(revs []string) []string {
	var out []string
	for _, sha := range revs {
		if acceptHistorySHA(sha) {
			out = append(out, sha)
		}
	}
	return out
}

type historyLogWalk struct {
	id          string
	key         historyLogWalkKey
	repo        string
	fp          string
	query       string
	author      string
	path        string
	used        atomic.Uint64
	mu          sync.Mutex
	commits     []domain.CommitSummary
	done        bool
	readErr     error
	stdout      *retainBuf
	exitCh      chan walkExit
	started     chan struct{}
	doneCh      chan struct{}
	cancel      context.CancelFunc
	startOnce   sync.Once
	stopOnce    sync.Once
	gate        walkGate
	stdoutPipe  io.ReadCloser
	stderrPipe  io.ReadCloser
	pipesClosed bool
	bytesRead   atomic.Int64
}

// walkGate is a mutex whose wait observes the caller's context.
type walkGate struct {
	mu   sync.Mutex
	held bool
	q    []chan struct{}
}

func (g *walkGate) lock(ctx context.Context) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	g.mu.Lock()
	if !g.held {
		g.held = true
		g.mu.Unlock()
		return nil
	}
	ch := make(chan struct{})
	g.q = append(g.q, ch)
	g.mu.Unlock()
	if historyOnLockWait != nil {
		historyOnLockWait()
	}
	select {
	case <-ch:
		return nil
	case <-ctx.Done():
		g.mu.Lock()
		defer g.mu.Unlock()
		for i, queued := range g.q {
			if queued == ch {
				g.q = append(g.q[:i], g.q[i+1:]...)
				return ctx.Err()
			}
		}
		// The gate was granted as this caller canceled. Release it.
		g.unlockLocked()
		return ctx.Err()
	}
}

func (g *walkGate) unlock() {
	g.mu.Lock()
	defer g.mu.Unlock()
	g.unlockLocked()
}

func (g *walkGate) unlockLocked() {
	if len(g.q) == 0 {
		g.held = false
		return
	}
	ch := g.q[0]
	g.q = g.q[1:]
	close(ch)
}

// retainBuf keeps every byte Git writes until a page reads it. Writes do not
// block on a pipe, so the runner's drain grace cannot drop the unread tail.
type retainBuf struct {
	mu         sync.Mutex
	data       []byte
	off        int
	records    int
	pending    int
	blockAfter int
	release    chan struct{}
	closed     bool
	wake       chan struct{}
	onFirst    func()
	sawByte    bool
}

type walkExit struct {
	code   int
	err    error
	stderr []byte
}

func (w *historyLogWalk) touch() {
	w.used.Store(historyLogWalkClock.Add(1))
}

func (w *historyLogWalk) same(repo, fp string, opts HistoryPageOptions) bool {
	return w.key.start == opts.Start && w.key.session == opts.Session && w.repo == repo && w.fp == fp && w.query == opts.Query && w.author == opts.Author && w.path == opts.Path
}

func (w *historyLogWalk) markStarted() {
	w.startOnce.Do(func() { close(w.started) })
}

func (w *historyLogWalk) beginStop() {
	w.stopOnce.Do(func() {
		if w.cancel != nil {
			w.cancel()
		}
		w.mu.Lock()
		w.pipesClosed = true
		stdoutPipe := w.stdoutPipe
		stderrPipe := w.stderrPipe
		w.stdoutPipe = nil
		w.stderrPipe = nil
		w.mu.Unlock()
		if stdoutPipe != nil {
			_ = stdoutPipe.Close()
		}
		if stderrPipe != nil {
			_ = stderrPipe.Close()
		}
		if w.stdout != nil {
			w.stdout.Close()
		}
	})
}

func (w *historyLogWalk) join() {
	if w.doneCh != nil {
		<-w.doneCh
	}
}

func (w *historyLogWalk) stop() {
	w.beginStop()
	w.join()
}

func (w *historyLogWalk) setPipes(stdoutPipe, stderrPipe io.ReadCloser) {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.pipesClosed {
		if stdoutPipe != nil {
			_ = stdoutPipe.Close()
		}
		if stderrPipe != nil {
			_ = stderrPipe.Close()
		}
		return
	}
	w.stdoutPipe = stdoutPipe
	w.stderrPipe = stderrPipe
}

func (w *historyLogWalk) usable() bool {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.readErr == nil
}

// page reads only the rows for this position. A position past the commits
// already buffered is expired, so a forged cursor cannot drain the walk.
// Canceling ctx returns without closing the walk.
func (w *historyLogWalk) page(ctx context.Context, pos, limit int) ([]domain.CommitSummary, bool, error) {
	if err := w.gate.lock(ctx); err != nil {
		return nil, false, err
	}
	defer w.gate.unlock()
	w.mu.Lock()
	readErr := w.readErr
	w.mu.Unlock()
	if err := ctx.Err(); err != nil {
		return nil, false, err
	}
	if readErr != nil {
		return nil, false, readErr
	}
	if pos < 0 || pos > len(w.commits) {
		return nil, false, errWalkExpired
	}
	target := pos + limit + 1
	for len(w.commits) < target && !w.done {
		if err := w.readOneLocked(ctx); err != nil {
			return nil, false, err
		}
	}
	if pos > len(w.commits) {
		return nil, false, errWalkExpired
	}
	end := pos + limit
	if end > len(w.commits) {
		end = len(w.commits)
	}
	rows := append([]domain.CommitSummary(nil), w.commits[pos:end]...)
	historyCopyMu.Lock()
	historyCopy = historyCopyStats{pos: pos, copied: len(rows), buffered: len(w.commits), id: w.id}
	historyCopyMu.Unlock()
	return rows, end < len(w.commits), nil
}

func (w *historyLogWalk) readOneLocked(ctx context.Context) error {
	if w.done {
		return w.readErr
	}
	rec, err := w.stdout.readRecord(ctx)
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		return err
	}
	if len(rec) > 0 {
		w.commits = append(w.commits, parseCommitLogRecords(rec)...)
	}
	if err == nil {
		return nil
	}
	w.mu.Lock()
	w.done = true
	if !errors.Is(err, io.EOF) && !errors.Is(err, io.ErrClosedPipe) {
		w.readErr = err
		w.mu.Unlock()
		return err
	}
	w.mu.Unlock()
	ex := <-w.exitCh
	classified := classifyWalkExit(ex)
	w.mu.Lock()
	w.readErr = classified
	w.mu.Unlock()
	return classified
}

func newRetainBuf(onFirst func()) *retainBuf {
	return &retainBuf{
		wake:    make(chan struct{}),
		onFirst: onFirst,
	}
}

func (b *retainBuf) pendingRecords() int {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.pending
}

func (b *retainBuf) shouldWaitLocked() bool {
	if b.closed {
		return false
	}
	if b.blockAfter > 0 && b.records >= b.blockAfter {
		return true
	}
	return b.pending >= historyReadAhead
}

func (b *retainBuf) waitUntilRoom() error {
	b.mu.Lock()
	defer b.mu.Unlock()
	for {
		if b.closed {
			return io.ErrClosedPipe
		}
		if !b.shouldWaitLocked() {
			return nil
		}
		wake := b.wake
		release := b.release
		blockingGate := b.blockAfter > 0 && b.records >= b.blockAfter
		b.mu.Unlock()
		released := false
		if blockingGate && release != nil {
			select {
			case <-wake:
			case <-release:
				released = true
			}
		} else {
			<-wake
		}
		b.mu.Lock()
		if released {
			b.blockAfter = 0
		}
	}
}

func (w *historyLogWalk) pumpStdout(r io.Reader) error {
	scratch := make([]byte, 32)
	var partial []byte
	for {
		for {
			i := bytes.IndexByte(partial, 0x1e)
			if i < 0 {
				break
			}
			if err := w.stdout.waitUntilRoom(); err != nil {
				return err
			}
			if _, err := w.stdout.Write(partial[:i+1]); err != nil {
				return err
			}
			partial = append([]byte(nil), partial[i+1:]...)
		}
		if err := w.stdout.waitUntilRoom(); err != nil {
			return err
		}
		n, err := r.Read(scratch)
		if n > 0 {
			w.bytesRead.Add(int64(n))
			partial = append(partial, scratch[:n]...)
		}
		if errors.Is(err, io.EOF) {
			if len(partial) == 0 {
				return nil
			}
			_, werr := w.stdout.Write(partial)
			if werr != nil && !errors.Is(werr, io.ErrClosedPipe) {
				return werr
			}
			return nil
		}
		if err != nil {
			return err
		}
	}
}

func (b *retainBuf) notifyLocked() {
	close(b.wake)
	b.wake = make(chan struct{})
}

func (b *retainBuf) Write(p []byte) (int, error) {
	total := 0
	for len(p) > 0 {
		b.mu.Lock()
		for b.shouldWaitLocked() {
			wake := b.wake
			release := b.release
			blockingGate := b.blockAfter > 0 && b.records >= b.blockAfter
			b.mu.Unlock()
			released := false
			if blockingGate && release != nil {
				select {
				case <-wake:
				case <-release:
					released = true
				}
			} else {
				<-wake
			}
			b.mu.Lock()
			if released {
				b.blockAfter = 0
			}
		}
		if b.closed {
			b.mu.Unlock()
			if total > 0 {
				return total, nil
			}
			return 0, io.ErrClosedPipe
		}
		n := len(p)
		if i := bytes.IndexByte(p, 0x1e); i >= 0 {
			n = i + 1
		}
		b.data = append(b.data, p[:n]...)
		var fire func()
		if !b.sawByte && n > 0 {
			b.sawByte = true
			fire = b.onFirst
		}
		added := bytes.Count(p[:n], []byte{0x1e})
		b.records += added
		b.pending += added
		b.notifyLocked()
		b.mu.Unlock()
		if fire != nil {
			fire()
		}
		p = p[n:]
		total += n
	}
	return total, nil
}

func (b *retainBuf) Close() {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.closed {
		return
	}
	b.closed = true
	b.notifyLocked()
}

func (b *retainBuf) readRecord(ctx context.Context) ([]byte, error) {
	for {
		b.mu.Lock()
		if i := bytes.IndexByte(b.data[b.off:], 0x1e); i >= 0 {
			end := b.off + i + 1
			rec := append([]byte(nil), b.data[b.off:end]...)
			b.off = end
			if b.pending > 0 {
				b.pending--
			}
			if b.off > 1<<16 {
				b.data = append([]byte(nil), b.data[b.off:]...)
				b.off = 0
			}
			b.notifyLocked()
			b.mu.Unlock()
			return rec, nil
		}
		if b.closed {
			rest := append([]byte(nil), b.data[b.off:]...)
			b.off = len(b.data)
			b.mu.Unlock()
			if len(rest) == 0 {
				return nil, io.EOF
			}
			return rest, io.EOF
		}
		wake := b.wake
		b.mu.Unlock()
		if historyOnReadWait != nil {
			historyOnReadWait()
		}
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-wake:
		}
	}
}

func classifyWalkExit(ex walkExit) error {
	if ex.err == nil && ex.code == 0 {
		return nil
	}
	if historyLogEmpty(ex.stderr) {
		return nil
	}
	if errors.Is(ex.err, context.Canceled) {
		return errWalkExpired
	}
	return ClassifyGitError("log", oscommands.Result{ExitCode: ex.code, Stderr: ex.stderr}, ex.err)
}

func historyLogEmpty(stderr []byte) bool {
	lower := strings.ToLower(string(stderr))
	return strings.Contains(lower, "does not have any commits yet") || strings.Contains(lower, "your current branch")
}

func historyLogWalkByID(ctx context.Context, id string) (*historyLogWalk, error) {
	if err := historyOrdMu.LockContext(ctx); err != nil {
		return nil, err
	}
	defer historyOrdMu.Unlock()
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	return historyLogWalksByID[id], nil
}

// historyMapLock is a mutex whose wait returns when the caller's context is
// canceled, including after the waiter is already queued.
type historyMapLock struct {
	mu    sync.Mutex
	held  bool
	queue []*historyMapWaiter
}

type historyMapWaiter struct {
	ready chan struct{}
}

func (m *historyMapLock) Lock() {
	_ = m.LockContext(context.Background())
}

func (m *historyMapLock) LockContext(ctx context.Context) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	m.mu.Lock()
	if !m.held {
		m.held = true
		m.mu.Unlock()
		return nil
	}
	waiter := &historyMapWaiter{ready: make(chan struct{})}
	m.queue = append(m.queue, waiter)
	m.mu.Unlock()
	if historyOnMapLockWait != nil {
		historyOnMapLockWait()
	}
	select {
	case <-waiter.ready:
		return nil
	case <-ctx.Done():
		m.mu.Lock()
		defer m.mu.Unlock()
		for i, queued := range m.queue {
			if queued == waiter {
				m.queue = append(m.queue[:i], m.queue[i+1:]...)
				return ctx.Err()
			}
		}
		// The lock was granted as this caller canceled. Release it.
		m.unlockLocked()
		return ctx.Err()
	}
}

func (m *historyMapLock) Unlock() {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.unlockLocked()
}

func (m *historyMapLock) unlockLocked() {
	if len(m.queue) == 0 {
		m.held = false
		return
	}
	waiter := m.queue[0]
	m.queue = m.queue[1:]
	close(waiter.ready)
}

func historyLogWalkLimit() int {
	if historyWalkCap < 1 {
		return 1
	}
	return historyWalkCap
}

func evictHistoryWalks(newID string) []*historyLogWalk {
	var stopped []*historyLogWalk
	for len(historyLogWalksByID) > historyLogWalkLimit() {
		var oldest *historyLogWalk
		for _, w := range historyLogWalksByID {
			if w.id == newID {
				continue
			}
			filtered := w.query != "" || w.author != "" || w.path != ""
			oldestFiltered := oldest != nil && (oldest.query != "" || oldest.author != "" || oldest.path != "")
			if oldest == nil || filtered && !oldestFiltered || filtered == oldestFiltered && w.used.Load() < oldest.used.Load() {
				oldest = w
			}
		}
		if oldest == nil {
			break
		}
		delete(historyLogWalksByID, oldest.id)
		delete(historyLogWalksByKey, oldest.key)
		stopped = append(stopped, oldest)
	}
	return stopped
}

func stopWalks(walks []*historyLogWalk) {
	for _, walk := range walks {
		if walk != nil {
			walk.beginStop()
		}
	}
	joinWalks(walks)
}

func joinWalks(walks []*historyLogWalk) {
	for _, walk := range walks {
		if walk != nil {
			walk.join()
		}
	}
}

func (c *GitClient) prepareHistoryWalk(ctx context.Context, repoPath, repoKey string, snap historySnap, opts HistoryPageOptions) (*historyLogWalk, error) {
	if ctx.Err() != nil {
		return nil, ctx.Err()
	}
	key := historyLogWalkKey{start: opts.Start, session: opts.Session, repo: repoKey, fp: snap.fp, query: opts.Query, author: opts.Author, path: opts.Path}
	historyOrdMu.Lock() //nolint:contextcheck // This short registry critical section is paired with cancellation checks around walk startup.
	if opts.Session != nil && opts.Session.closed {
		historyOrdMu.Unlock()
		return nil, context.Canceled
	}
	if existing := historyLogWalksByKey[key]; existing != nil && existing.usable() {
		existing.touch()
		historyOrdMu.Unlock()
		return existing, nil
	}
	historyOrdMu.Unlock()

	if historyBeforeWalkCheck != nil {
		historyBeforeWalkCheck()
	}
	match, err := snap.matchesLiveSignal(repoPath)
	if err != nil {
		return nil, err
	}
	if !match {
		return nil, errWalkStale
	}
	var walk *historyLogWalk
	if opts.Start != "" {
		snap.roots = []string{opts.Start}
	}
	if len(filterHistorySHAs(snap.roots)) == 0 {
		walk = newEmptyHistoryWalk(key)
	} else {
		walk, err = c.startHistoryWalk(repoPath, key, snap, opts) //nolint:contextcheck // A cached walk outlives the request that opens its first page.
		if err != nil {
			return nil, err
		}
		select {
		case <-walk.started:
		case <-ctx.Done():
			walk.stop()
			return nil, ctx.Err()
		}
		if historyAroundWalk != nil {
			historyAroundWalk()
		}
		match, err = snap.matchesLiveSignal(repoPath)
		if err != nil || !match {
			walk.stop()
			if err != nil {
				return nil, err
			}
			return nil, errWalkStale
		}
	}

	historyOrdMu.Lock() //nolint:contextcheck // This short registry critical section is paired with cancellation checks around walk startup.
	if opts.Session != nil && opts.Session.closed {
		historyOrdMu.Unlock()
		walk.stop()
		return nil, context.Canceled
	}
	var stopped []*historyLogWalk
	if existing := historyLogWalksByKey[key]; existing != nil && existing.usable() {
		stopped = append(stopped, walk)
		existing.touch()
		historyOrdMu.Unlock()
		stopWalks(stopped)
		return existing, nil
	}
	if previous := historyLogWalksByKey[key]; previous != nil {
		delete(historyLogWalksByID, previous.id)
		delete(historyLogWalksByKey, previous.key)
		stopped = append(stopped, previous)
	}
	historyLogWalksByKey[key] = walk
	historyLogWalksByID[walk.id] = walk
	stopped = append(stopped, evictHistoryWalks(walk.id)...)
	kept := historyLogWalksByID[walk.id] != nil
	historyOrdMu.Unlock()
	stopWalks(stopped)
	if !kept {
		return nil, errWalkExpired
	}
	return walk, nil
}

func (c *GitClient) startHistoryWalk(repoPath string, key historyLogWalkKey, snap historySnap, opts HistoryPageOptions) (*historyLogWalk, error) {
	// The snapshot's tips are the only revisions this walk may read. A delayed
	// start cannot pick up a tip that appeared after the snapshot.
	revs := filterHistorySHAs(snap.roots)
	if len(revs) == 0 {
		return nil, errWalkStale
	}
	args := []string{"log", "--topo-order"}
	args = append(args, revs...)
	args = append(args, "--format="+logFormat)
	if opts.Query != "" {
		args = append(args, "--grep="+opts.Query, "--regexp-ignore-case")
	}
	if opts.Author != "" {
		args = append(args, "--author="+opts.Author, "--regexp-ignore-case")
	}
	if opts.Path != "" {
		args = append(args, "--", literalPathspec(opts.Path))
	}
	if historyNoteWalkArgs != nil {
		historyNoteWalkArgs(args)
	}
	spec := c.builder.Build(repoPath, true, false, args...)
	// A negative timeout keeps the open walk alive across pages. The default
	// command timeout stays unchanged and is not applied here.
	spec.Timeout = -1
	spec.WaitForOutput = true
	walkCtx, cancel := context.WithCancel(context.Background())
	walk := &historyLogWalk{
		id:      "w" + strconv.FormatUint(historyLogWalkSeq.Add(1), 10),
		key:     key,
		repo:    key.repo,
		fp:      key.fp,
		query:   key.query,
		author:  key.author,
		path:    key.path,
		exitCh:  make(chan walkExit, 1),
		started: make(chan struct{}),
		doneCh:  make(chan struct{}),
		cancel:  cancel,
	}
	walk.stdout = newRetainBuf(walk.markStarted)
	if historyConfigureStdout != nil {
		historyConfigureStdout(walk.stdout)
	}
	walk.touch()
	go func() {
		defer close(walk.doneCh)
		if historyBeforeGitStart != nil {
			historyBeforeGitStart()
		}
		stdout, outWriter := io.Pipe()
		stderr, errWriter := io.Pipe()
		walk.setPipes(stdout, stderr)
		result := make(chan walkExit, 1)
		go func() {
			code, err := c.runner.RunStream(walkCtx, spec, outWriter, errWriter)
			_ = outWriter.Close()
			_ = errWriter.Close()
			result <- walkExit{code: code, err: err}
		}()
		var errBuf bytes.Buffer
		errDone := make(chan struct{})
		go func() {
			_, _ = io.Copy(&errBuf, stderr)
			_ = stderr.Close()
			close(errDone)
		}()
		copyErr := walk.pumpStdout(stdout)
		_ = stdout.Close()
		<-errDone
		exit := <-result
		if exit.err == nil && copyErr != nil && !errors.Is(copyErr, io.ErrClosedPipe) {
			exit.err = copyErr
		}
		exit.stderr = errBuf.Bytes()
		walk.markStarted()
		walk.stdout.Close()
		walk.exitCh <- exit
	}()
	return walk, nil
}

func newEmptyHistoryWalk(key historyLogWalkKey) *historyLogWalk {
	walk := &historyLogWalk{
		id:      "w" + strconv.FormatUint(historyLogWalkSeq.Add(1), 10),
		key:     key,
		repo:    key.repo,
		fp:      key.fp,
		query:   key.query,
		author:  key.author,
		path:    key.path,
		exitCh:  make(chan walkExit, 1),
		started: make(chan struct{}),
		doneCh:  make(chan struct{}),
		cancel:  func() {},
		done:    true,
		stdout:  newRetainBuf(nil),
	}
	close(walk.started)
	close(walk.doneCh)
	walk.stdout.Close()
	walk.exitCh <- walkExit{}
	walk.touch()
	return walk
}

func historyRepoKey(repoPath string) string {
	key := filepath.Clean(repoPath)
	if eval, err := filepath.EvalSymlinks(key); err == nil {
		key = eval
	}
	return key
}

func (c *GitClient) worktreeHEADCommits(ctx context.Context, repoPath string) ([]string, error) {
	res, err := c.RunRead(ctx, repoPath, "worktree", "list", "--porcelain")
	if err != nil || res.ExitCode != 0 {
		return nil, err
	}
	var heads []string
	for _, line := range strings.Split(string(res.Stdout), "\n") {
		line = strings.TrimSpace(line)
		sha, ok := strings.CutPrefix(line, "HEAD ")
		if !ok || !acceptHistorySHA(sha) {
			continue
		}
		heads = appendUniqueSHA(heads, sha)
	}
	return heads, nil
}

func historyCursorExpired() error {
	return domain.NewProtocolError(
		errcodes.GitHistoryCursorExpired,
		"History changed or its cached page expired. Reload history to continue.",
	)
}

func (c *GitClient) historySnapshot(ctx context.Context, repoPath string) (historySnap, error) {
	key := historyRepoKey(repoPath)
	historySnapMu.Lock()
	ent, cached := historySnaps[key]
	historySnapMu.Unlock()

	signal, signalErr := historyChangeSignal(repoPath, ent.refDirs)
	if cached && signalErr == nil && signal == ent.signal {
		return ent.snap.clone(), nil
	}

	var snap historySnap
	for attempt := 0; attempt < 3; attempt++ {
		refDirs, err := snapshotRefDirs(repoPath)
		if err != nil {
			return historySnap{}, err
		}
		before, err := historyChangeSignal(repoPath, refDirs)
		if err != nil {
			return historySnap{}, err
		}
		snap, err = c.computeHistorySnapshot(ctx, repoPath)
		if err != nil {
			return historySnap{}, err
		}
		// A nested ref directory created during the git reads is not in refDirs.
		// Rebuild the signal from the namespace that exists now, and publish
		// only when that namespace is the one the signal describes.
		refDirsAfter, err := snapshotRefDirs(repoPath)
		if err != nil {
			return historySnap{}, err
		}
		after, err := historyChangeSignal(repoPath, refDirsAfter)
		if err != nil {
			return historySnap{}, err
		}
		if sameStrings(refDirs, refDirsAfter) && before == after {
			snap.signal = after
			snap.refDirs = append([]string(nil), refDirsAfter...)
			historySnapMu.Lock()
			historySnaps[key] = historySnapEntry{
				signal:  after,
				snap:    snap.clone(),
				refDirs: append([]string(nil), refDirsAfter...),
			}
			historySnapMu.Unlock()
			return snap, nil
		}
	}
	return snap, nil
}

func snapshotRefDirs(repoPath string) ([]string, error) {
	_, commonDir, err := locateHistoryGitDirs(repoPath)
	if err != nil {
		return nil, err
	}
	if usesReftable(commonDir) {
		return nil, nil
	}
	return discoverRefDirs(repoPath)
}

func sameStrings(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func (c *GitClient) computeHistorySnapshot(ctx context.Context, repoPath string) (historySnap, error) {
	refsRes, err := c.RunRead(ctx, repoPath, "show-ref", "--dereference")
	if err != nil {
		return historySnap{}, ClassifyGitError("show-ref", refsRes, err)
	}
	headRes, _ := c.RunRead(ctx, repoPath, "rev-parse", "--verify", "HEAD")

	roots := parseRefTips(refsRes.Stdout)
	if headRes.ExitCode == 0 {
		if headSHA := strings.TrimSpace(string(headRes.Stdout)); acceptHistorySHA(headSHA) {
			roots = appendUniqueSHA(roots, headSHA)
		}
	}
	worktreeHeads, _ := c.worktreeHEADCommits(ctx, repoPath)
	var detached []string
	rootSet := map[string]struct{}{}
	for _, sha := range roots {
		rootSet[sha] = struct{}{}
	}
	for _, sha := range worktreeHeads {
		if _, ok := rootSet[sha]; ok {
			continue
		}
		roots = appendUniqueSHA(roots, sha)
		detached = appendUniqueSHA(detached, sha)
		rootSet[sha] = struct{}{}
	}

	sum := sha256.New()
	_, _ = sum.Write(headRes.Stdout)
	_, _ = sum.Write([]byte{0})
	_, _ = sum.Write(refsRes.Stdout)
	_, _ = sum.Write([]byte{0})
	sortedHeads := append([]string(nil), worktreeHeads...)
	sort.Strings(sortedHeads)
	for _, sha := range sortedHeads {
		_, _ = sum.Write([]byte(sha))
		_, _ = sum.Write([]byte{'\n'})
	}
	fp := hex.EncodeToString(sum.Sum(nil))[:16]

	var total uint32
	if headRes.ExitCode == 0 || len(roots) > 0 {
		countArgs := []string{"rev-list", "--count", "--all"}
		countArgs = append(countArgs, detached...)
		cntRes, cntErr := c.RunRead(ctx, repoPath, countArgs...)
		if cntErr == nil && cntRes.ExitCode == 0 {
			if n, pErr := strconv.ParseUint(strings.TrimSpace(string(cntRes.Stdout)), 10, 32); pErr == nil {
				total = uint32(n)
			}
		}
	}
	snap := historySnap{fp: fp, total: total, roots: roots, detached: detached}
	if historyAfterSnapshotRead != nil {
		historyAfterSnapshotRead()
	}
	return snap, nil
}

func parseRefTips(out []byte) []string {
	type refLine struct {
		sha  string
		name string
	}
	var lines []refLine
	peeled := make(map[string]string)
	for _, line := range bytes.Split(out, []byte{'\n'}) {
		line = bytes.TrimSpace(line)
		if len(line) == 0 {
			continue
		}
		sha, name, ok := bytes.Cut(line, []byte{' '})
		if !ok || !acceptHistorySHA(string(sha)) {
			continue
		}
		refName := string(name)
		if strings.HasSuffix(refName, "^{}") {
			peeled[strings.TrimSuffix(refName, "^{}")] = string(sha)
			continue
		}
		lines = append(lines, refLine{sha: string(sha), name: refName})
	}
	var tips []string
	for _, line := range lines {
		sha := line.sha
		if commit, ok := peeled[line.name]; ok {
			sha = commit
		}
		tips = appendUniqueSHA(tips, sha)
	}
	return tips
}

func appendUniqueSHA(tips []string, sha string) []string {
	for _, existing := range tips {
		if existing == sha {
			return tips
		}
	}
	return append(tips, sha)
}

// historyChangeSignal is the inexpensive invalidation input. It stats ref
// directories, the reftable stack, and worktree HEAD files. It does not walk,
// stat, or hash every loose ref.
func historyChangeSignal(repoPath string, refDirs []string) (string, error) {
	gitDir, commonDir, err := locateHistoryGitDirs(repoPath)
	if err != nil {
		return "", err
	}
	h := sha256.New()
	// Each worktree has its own backend stack. A linked reftable worktree
	// advances worktrees/<id>/reftable/tables.list while the common list and
	// the HEAD file stay unchanged.
	for _, dir := range worktreeGitDirs(gitDir, commonDir) {
		if err := hashGitDirBackend(h, dir, dir == commonDir, refDirs); err != nil {
			return "", err
		}
	}
	if err := hashStat(h, filepath.Join(commonDir, "worktrees")); err != nil {
		return "", err
	}
	for _, head := range worktreeHEADFiles(gitDir, commonDir) {
		if err := hashSmallFile(h, head); err != nil {
			return "", err
		}
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

func worktreeGitDirs(gitDir, commonDir string) []string {
	seen := map[string]struct{}{}
	var dirs []string
	add := func(path string) {
		path = filepath.Clean(path)
		if path == "" || path == "." {
			return
		}
		if _, ok := seen[path]; ok {
			return
		}
		seen[path] = struct{}{}
		dirs = append(dirs, path)
	}
	add(gitDir)
	add(commonDir)
	entries, err := os.ReadDir(filepath.Join(commonDir, "worktrees"))
	if err != nil {
		sort.Strings(dirs)
		return dirs
	}
	for _, entry := range entries {
		if entry.IsDir() {
			add(filepath.Join(commonDir, "worktrees", entry.Name()))
		}
	}
	sort.Strings(dirs)
	return dirs
}

func hashGitDirBackend(h ioHash, dir string, common bool, refDirs []string) error {
	tables := filepath.Join(dir, "reftable", "tables.list")
	if _, err := historyStat(tables); err == nil {
		if err := hashSmallFile(h, tables); err != nil {
			return err
		}
		return hashStat(h, filepath.Join(dir, "reftable"))
	}
	paths := []string{
		filepath.Join(dir, "packed-refs"),
		filepath.Join(dir, "refs"),
		filepath.Join(dir, "refs", "heads"),
		filepath.Join(dir, "refs", "tags"),
		filepath.Join(dir, "refs", "remotes"),
	}
	if common {
		paths = append(paths, refDirs...)
	}
	for _, path := range paths {
		if err := hashStat(h, path); err != nil {
			return err
		}
	}
	return nil
}

func usesReftable(commonDir string) bool {
	_, err := historyStat(filepath.Join(commonDir, "reftable", "tables.list"))
	return err == nil
}

func hashStat(h ioHash, path string) error {
	info, err := historyStat(path)
	if err != nil {
		if os.IsNotExist(err) {
			_, _ = fmt.Fprintf(h, "%s missing\n", path)
			return nil
		}
		return err
	}
	_, _ = fmt.Fprintf(h, "%s %d %d %t\n", path, info.ModTime().UnixNano(), info.Size(), info.IsDir())
	return nil
}

type ioHash interface {
	Write([]byte) (int, error)
}

func hashSmallFile(h ioHash, path string) error {
	info, err := historyStat(path)
	if err != nil {
		if os.IsNotExist(err) {
			_, _ = fmt.Fprintf(h, "%s missing\n", path)
			return nil
		}
		return err
	}
	data, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	_, _ = fmt.Fprintf(h, "%s %d %d\n", path, info.ModTime().UnixNano(), info.Size())
	_, _ = h.Write(data)
	_, _ = h.Write([]byte{'\n'})
	return nil
}

func worktreeHEADFiles(gitDir, commonDir string) []string {
	var heads []string
	add := func(path string) {
		for _, existing := range heads {
			if existing == path {
				return
			}
		}
		heads = append(heads, path)
	}
	add(filepath.Join(gitDir, "HEAD"))
	add(filepath.Join(commonDir, "HEAD"))
	entries, err := os.ReadDir(filepath.Join(commonDir, "worktrees"))
	if err != nil {
		sort.Strings(heads)
		return heads
	}
	for _, entry := range entries {
		if !entry.IsDir() {
			continue
		}
		add(filepath.Join(commonDir, "worktrees", entry.Name(), "HEAD"))
	}
	sort.Strings(heads)
	return heads
}

func discoverRefDirs(repoPath string) ([]string, error) {
	_, commonDir, err := locateHistoryGitDirs(repoPath)
	if err != nil {
		return nil, err
	}
	root := filepath.Join(commonDir, "refs")
	var dirs []string
	walkErr := historyWalk(root, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			dirs = append(dirs, path)
		}
		return nil
	})
	if walkErr != nil && !os.IsNotExist(walkErr) {
		return nil, walkErr
	}
	sort.Strings(dirs)
	return dirs, nil
}

func locateHistoryGitDirs(repoPath string) (gitDir, commonDir string, err error) {
	dot := filepath.Join(repoPath, ".git")
	fi, statErr := os.Lstat(dot)
	switch {
	case statErr != nil:
		if _, headErr := os.Stat(filepath.Join(repoPath, "HEAD")); headErr != nil {
			return "", "", statErr
		}
		gitDir = repoPath
	case fi.IsDir():
		gitDir = dot
	case fi.Mode()&os.ModeSymlink != 0:
		if resolved, err := os.Stat(dot); err == nil && resolved.IsDir() {
			gitDir = dot
			break
		}
		fallthrough
	default:
		data, readErr := os.ReadFile(dot)
		if readErr != nil {
			return "", "", readErr
		}
		line := strings.TrimSpace(string(data))
		const prefix = "gitdir:"
		if !strings.HasPrefix(line, prefix) {
			return "", "", fmt.Errorf("unrecognized gitdir pointer")
		}
		gitDir = strings.TrimSpace(strings.TrimPrefix(line, prefix))
		if !filepath.IsAbs(gitDir) {
			gitDir = filepath.Join(repoPath, gitDir)
		}
	}

	commonDir = gitDir
	if data, readErr := os.ReadFile(filepath.Join(gitDir, "commondir")); readErr == nil {
		rel := strings.TrimSpace(string(data))
		if rel != "" {
			if filepath.IsAbs(rel) {
				commonDir = rel
			} else {
				commonDir = filepath.Join(gitDir, rel)
			}
		}
	}
	return filepath.Clean(gitDir), filepath.Clean(commonDir), nil
}

func encodeHistoryCursor(fp, walkID string, pos int, lanes []string) string {
	var b strings.Builder
	b.WriteString("v3|")
	b.WriteString(fp)
	b.WriteByte('|')
	b.WriteString(walkID)
	b.WriteByte('|')
	b.WriteString(strconv.Itoa(pos))
	b.WriteByte('|')
	b.WriteString(strconv.Itoa(len(lanes)))
	for _, lane := range lanes {
		b.WriteByte('|')
		if lane == "" {
			b.WriteByte('.')
		} else {
			b.WriteString(lane)
		}
	}
	return b.String()
}

func parseHistoryCursor(cursor, fp string) (historyCursor, bool) {
	parts := strings.Split(cursor, "|")
	if len(parts) < 5 || parts[0] != "v3" || parts[1] != fp {
		return historyCursor{}, false
	}
	id := parts[2]
	if !historyLogWalkIDPattern.MatchString(id) {
		return historyCursor{}, false
	}
	pos, err := strconv.Atoi(parts[3])
	if err != nil || pos < 0 {
		return historyCursor{}, false
	}
	laneAt := 4
	laneCount, err := strconv.Atoi(parts[laneAt])
	if err != nil || laneCount < 0 {
		return historyCursor{}, false
	}
	laneAt++
	if laneAt > len(parts) || laneCount != len(parts)-laneAt {
		return historyCursor{}, false
	}
	lanes := make([]string, laneCount)
	for i, lane := range parts[laneAt:] {
		if lane == "." {
			continue
		}
		if !acceptHistorySHA(lane) {
			return historyCursor{}, false
		}
		lanes[i] = lane
	}
	return historyCursor{id: id, pos: pos, lanes: lanes}, true
}

func parseCommitLogRecords(raw []byte) []domain.CommitSummary {
	commits := []domain.CommitSummary{}
	records := bytes.Split(raw, []byte{0x1e})
	for _, rec := range records {
		rec = bytes.TrimLeft(rec, "\r\n")
		if len(rec) == 0 {
			continue
		}
		fields := strings.Split(string(rec), "\x1f")
		if len(fields) < 7 {
			continue
		}
		sha := strings.TrimSpace(fields[0])
		if sha == "" {
			continue
		}
		var parents []string
		if pStr := strings.TrimSpace(fields[1]); pStr != "" {
			parents = strings.Fields(pStr)
		} else {
			parents = []string{}
		}
		ts, _ := strconv.ParseInt(strings.TrimSpace(fields[4]), 10, 64)
		refs := parseDecorations(strings.TrimSpace(fields[6]))

		commits = append(commits, domain.CommitSummary{
			SHA:            sha,
			Author:         fields[2],
			AuthorEmail:    fields[3],
			Time:           ts,
			MessageSummary: fields[5],
			Parents:        parents,
			Refs:           refs,
		})
	}
	return commits
}

func parseDecorations(dec string) []domain.CommitRef {
	if dec == "" {
		return []domain.CommitRef{}
	}
	refs := []domain.CommitRef{}
	for _, part := range strings.Split(dec, ", ") {
		part = strings.TrimSpace(part)
		if part == "" || part == "HEAD" || strings.HasSuffix(part, "/HEAD") {
			continue
		}
		if strings.HasPrefix(part, "HEAD -> ") {
			name := strings.TrimPrefix(part, "HEAD -> ")
			refs = append(refs, domain.CommitRef{Name: name, Kind: domain.CommitRefLocalBranch})
			continue
		}
		if strings.HasPrefix(part, "tag: ") {
			name := strings.TrimPrefix(part, "tag: ")
			refs = append(refs, domain.CommitRef{Name: name, Kind: domain.CommitRefTag})
			continue
		}
		if strings.ContainsRune(part, '/') {
			refs = append(refs, domain.CommitRef{Name: part, Kind: domain.CommitRefRemoteBranch})
		} else {
			refs = append(refs, domain.CommitRef{Name: part, Kind: domain.CommitRefLocalBranch})
		}
	}
	return refs
}

func assignLanes(commits []domain.CommitSummary) {
	continueLanes(commits, nil)
}

// continueLanes assigns graph lanes, starting from the previous page's active lanes.
// The returned slice is the lane state the next page must resume from.
func continueLanes(commits []domain.CommitSummary, previous []string) []string {
	active := make([]string, len(previous))
	copy(active, previous)
	findOrAlloc := func(sha string, preferred int) int {
		for idx, expected := range active {
			if expected == sha {
				return idx
			}
		}
		if preferred >= 0 && preferred < len(active) && active[preferred] == "" {
			active[preferred] = sha
			return preferred
		}
		for idx, expected := range active {
			if expected == "" {
				active[idx] = sha
				return idx
			}
		}
		active = append(active, sha)
		return len(active) - 1
	}

	for i := range commits {
		sha := commits[i].SHA
		lane := -1
		for idx, expected := range active {
			if expected == sha {
				if lane < 0 {
					lane = idx
				} else {
					active[idx] = ""
				}
			}
		}
		if lane < 0 {
			lane = findOrAlloc(sha, -1)
		}
		commits[i].Lane = uint32(lane)

		if len(commits[i].Parents) == 0 {
			active[lane] = ""
			continue
		}
		// Primary parent inherits current lane unless another lane already tracks it?
		// Keep primary parent in current lane for straight-line main history.
		active[lane] = commits[i].Parents[0]
		for _, pSHA := range commits[i].Parents[1:] {
			findOrAlloc(pSHA, -1)
		}
	}
	return active
}

// CommitDetails returns full commit metadata and changed files for sha.
func (c *GitClient) CommitDetails(ctx context.Context, repoPath, sha string) (domain.CommitDetails, error) {
	metaRes, err := c.RunRead(
		ctx, repoPath,
		"show", "--no-patch", "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%B%x1e", sha,
	)
	if err != nil || metaRes.ExitCode != 0 {
		return domain.CommitDetails{}, ClassifyGitError("show", metaRes, err)
	}
	rec := strings.TrimSuffix(string(metaRes.Stdout), "\x1e\n")
	rec = strings.TrimSuffix(rec, "\x1e")
	fields := strings.Split(rec, "\x1f")
	if len(fields) < 6 {
		return domain.CommitDetails{}, domain.NewProtocolErrorWith(
			errcodes.GitCommitNotFound,
			fmt.Sprintf("commit not found: %s", sha),
			domain.ErrorParam{Key: "oid", Value: sha},
		)
	}
	var parents []string
	if p := strings.TrimSpace(fields[1]); p != "" {
		parents = strings.Fields(p)
	} else {
		parents = []string{}
	}
	ts, _ := strconv.ParseInt(strings.TrimSpace(fields[4]), 10, 64)
	msgFull := strings.TrimRight(fields[5], "\r\n")

	nsRes, err := c.RunRead(ctx, repoPath, "diff-tree", "-m", "--first-parent", "--no-commit-id", "--name-status", "-r", "-M", "--root", "-z", sha)
	if err != nil || nsRes.ExitCode != 0 {
		return domain.CommitDetails{}, ClassifyGitError("diff-tree", nsRes, err)
	}
	numRes, err := c.RunRead(ctx, repoPath, "diff-tree", "-m", "--first-parent", "--no-commit-id", "--numstat", "-r", "-M", "--root", "-z", sha)
	if err != nil || numRes.ExitCode != 0 {
		return domain.CommitDetails{}, ClassifyGitError("diff-tree", numRes, err)
	}

	files := mergeCommitFileSummaries(nsRes.Stdout, numRes.Stdout)

	return domain.CommitDetails{
		SHA:         strings.TrimSpace(fields[0]),
		Author:      fields[2],
		AuthorEmail: fields[3],
		Time:        ts,
		MessageFull: msgFull,
		Parents:     parents,
		Files:       files,
	}, nil
}

func mergeCommitFileSummaries(nameStatusZ, numstatZ []byte) []domain.FileSummary {
	type statPair struct {
		add   uint32
		del   uint32
		known bool
	}
	stats := make(map[string]statPair)
	numToks := bytes.Split(numstatZ, []byte{0})
	for i := 0; i < len(numToks); i++ {
		tok := string(numToks[i])
		if tok == "" {
			continue
		}
		parts := strings.SplitN(tok, "\t", 3)
		if len(parts) != 3 {
			continue
		}
		path := parts[2]
		// In `numstat -z`, renames have empty path after second tab followed by old\0new\0.
		if path == "" && i+2 < len(numToks) {
			i += 2
			path = string(numToks[i])
		}
		if parts[0] == "-" || parts[1] == "-" {
			stats[path] = statPair{known: false}
			continue
		}
		add, err1 := strconv.ParseUint(parts[0], 10, 32)
		del, err2 := strconv.ParseUint(parts[1], 10, 32)
		if err1 == nil && err2 == nil {
			stats[path] = statPair{add: uint32(add), del: uint32(del), known: true}
		}
	}

	files := []domain.FileSummary{}
	toks := bytes.Split(nameStatusZ, []byte{0})
	for i := 0; i < len(toks); i++ {
		statusTok := string(toks[i])
		if statusTok == "" {
			continue
		}
		var kind domain.FileStatus
		var oldPath *string
		var path string

		switch statusTok[0] {
		case 'A':
			kind = domain.FileStatusAdded
		case 'D':
			kind = domain.FileStatusDeleted
		case 'M', 'T':
			kind = domain.FileStatusModified
		case 'R', 'C':
			if statusTok[0] == 'R' {
				kind = domain.FileStatusRenamed
			} else {
				kind = domain.FileStatusCopied
			}
			if i+2 >= len(toks) {
				continue
			}
			op := string(toks[i+1])
			oldPath = &op
			path = string(toks[i+2])
			i += 2
		default:
			kind = domain.FileStatusModified
		}

		if path == "" {
			if i+1 >= len(toks) {
				continue
			}
			i++
			path = string(toks[i])
		}

		st := stats[path]
		files = append(files, domain.FileSummary{
			Path:            path,
			OldPath:         oldPath,
			Kind:            kind,
			Additions:       st.add,
			Deletions:       st.del,
			LineCountsKnown: st.known,
		})
	}
	return files
}

// CommitRecentMessages returns the last n commit messages (for commit style hints / history).
func (c *GitClient) CommitRecentMessages(ctx context.Context, repoPath string, n int) ([]string, error) {
	if n <= 0 {
		return []string{}, nil
	}
	res, err := c.RunRead(ctx, repoPath, "log", "-n", strconv.Itoa(n), "--format=%B%x1e")
	if err != nil {
		return nil, ClassifyGitError("log", res, err)
	}
	if res.ExitCode != 0 {
		return []string{}, nil
	}
	var msgs []string
	for _, rec := range bytes.Split(res.Stdout, []byte{0x1e}) {
		msg := strings.TrimSpace(string(rec))
		if msg != "" {
			msgs = append(msgs, msg)
		}
	}
	if msgs == nil {
		return []string{}, nil
	}
	return msgs, nil
}

// CommitsAheadOf returns commits in `base..head` for PR description generation.
func (c *GitClient) CommitsAheadOf(ctx context.Context, repoPath, base, head string) ([]domain.PrCommit, error) {
	res, err := c.RunRead(ctx, repoPath, "rev-list", "--format=%H%x1f%s%x1f%B%x1e", base+".."+head)
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("rev-list", res, err)
	}
	var out []domain.PrCommit
	for _, rec := range bytes.Split(res.Stdout, []byte{0x1e}) {
		s := strings.TrimSpace(string(rec))
		if s == "" {
			continue
		}
		// rev-list --format prepends "commit <sha>\n" before the format body.
		if idx := strings.IndexByte(s, '\n'); idx >= 0 && strings.HasPrefix(s, "commit ") {
			s = s[idx+1:]
		}
		fields := strings.Split(s, "\x1f")
		if len(fields) < 3 {
			continue
		}
		out = append(out, domain.PrCommit{
			SHA:         strings.TrimSpace(fields[0]),
			Subject:     strings.TrimSpace(fields[1]),
			MessageFull: strings.TrimSpace(fields[2]),
		})
	}
	if out == nil {
		return []domain.PrCommit{}, nil
	}
	return out, nil
}

// ResolveRefOID resolves a branch, tag, or rev expression to a commit SHA.
func (c *GitClient) ResolveRefOID(ctx context.Context, repoPath, ref string) (string, error) {
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "--verify", "--end-of-options", ref+"^{commit}")
	if err != nil || res.ExitCode != 0 {
		return "", domain.NewProtocolErrorWith(
			errcodes.GitCannotResolveRef,
			fmt.Sprintf("cannot resolve %q", ref),
			domain.ErrorParam{Key: "ref", Value: ref},
			domain.ErrorParam{Key: "error", Value: strings.TrimSpace(string(res.Stderr))},
		)
	}
	return strings.TrimSpace(string(res.Stdout)), nil
}

// AheadBehind computes how many commits branch is ahead/behind its configured upstream.
func (c *GitClient) AheadBehind(ctx context.Context, repoPath, branch string) (ahead, behind uint32, err error) {
	res, runErr := c.RunRead(ctx, repoPath, "rev-list", "--left-right", "--count", branch+"..."+branch+"@{upstream}")
	if runErr != nil || res.ExitCode != 0 {
		return 0, 0, ClassifyGitError("rev-list", res, runErr)
	}
	fields := strings.Fields(strings.TrimSpace(string(res.Stdout)))
	if len(fields) >= 2 {
		if a, e1 := strconv.ParseUint(fields[0], 10, 32); e1 == nil {
			ahead = uint32(a)
		}
		if b, e2 := strconv.ParseUint(fields[1], 10, 32); e2 == nil {
			behind = uint32(b)
		}
	}
	return ahead, behind, nil
}
