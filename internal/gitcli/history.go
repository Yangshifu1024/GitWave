package gitcli

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"sync"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// HistoryPageOptions configures one page of commit history.
// Cursor is empty for the first page. Later pages pass the previous page's
// NextCursor unchanged. That cursor anchors the walk on a commit boundary and
// carries the graph lane state. It is not a skip offset.
type HistoryPageOptions struct {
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
	total    uint32
	roots    []string
	detached []string
}

func (s historySnap) clone() historySnap {
	s.roots = append([]string(nil), s.roots...)
	s.detached = append([]string(nil), s.detached...)
	return s
}

type historySnapEntry struct {
	signal  string
	snap    historySnap
	refDirs []string
}

// historySnaps caches the ref fingerprint and total commit count until the
// inexpensive ref signal changes. A cache hit does not walk loose refs and does
// not run show-ref, rev-parse HEAD, or rev-list --count.
var (
	historySnapMu sync.Mutex
	historySnaps  = map[string]historySnapEntry{}
	historyStat   = os.Stat
	historyWalk   = filepath.WalkDir
	// historyAfterSnapshotRead runs after show-ref, rev-parse, and rev-list
	// return, so tests can move a ref before the signal is read again.
	historyAfterSnapshotRead func()
)

type historyCursor struct {
	starts  []string
	lanes   []string
	emitted []string
	scanned uint32
}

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
// The first page walks --all. Later pages start at the commit boundary stored in opts.Cursor,
// so git does not replay earlier commits with --skip. Lane state from that cursor is the
// starting point for this page's graph.
func (c *GitClient) CommitLogPage(ctx context.Context, repoPath string, opts HistoryPageOptions) (domain.CommitPage, error) {
	limit := opts.Limit
	if limit <= 0 {
		limit = 200
	}
	if opts.Path != "" {
		if err := RejectEscapingSyntax(opts.Path); err != nil {
			return domain.CommitPage{}, err
		}
	}

	snap, err := c.historySnapshot(ctx, repoPath)
	if err != nil {
		return domain.CommitPage{}, err
	}

	var starts []string
	var lanes []string
	var emitted []string
	var scanned uint32
	if opts.Cursor != "" {
		parsed, ok := parseHistoryCursor(opts.Cursor, snap.fp)
		if !ok {
			return domain.CommitPage{}, historyCursorExpired()
		}
		starts = parsed.starts
		lanes = parsed.lanes
		emitted = parsed.emitted
		scanned = parsed.scanned
	}

	revs := starts
	if len(starts) == 0 {
		revs = append([]string{"--all"}, filterHistorySHAs(snap.detached)...)
	}
	records, err := c.readHistoryRecords(ctx, repoPath, revs, limit+1, opts)
	if err != nil {
		return domain.CommitPage{}, err
	}
	records = dropEmitted(records, emitted)
	hasMore := len(records) > limit
	displayed := records
	var lookahead string
	if hasMore {
		lookahead = records[limit].SHA
		displayed = records[:limit]
	}
	nextLanes := continueLanes(displayed, lanes)

	pending := snap.roots
	if opts.Cursor != "" {
		// The cursor already holds the walk that page one started. Adding the
		// original roots again would reseed a commit this walk has consumed.
		pending = starts
	}
	already := append(append([]string{}, emitted...), commitSHAs(displayed)...)
	nextStarts := nextHistoryQueue(displayed, lookahead, pending, already, opts.Path == "")
	if historyFiltered(opts) && len(nextStarts) > 0 {
		// Hidden frontier commits are resolved in one batch. The emitted set
		// is the whole walk, not only this page, so a long hidden chain cannot
		// make an earlier match show up again.
		nextStarts, err = c.expandHiddenFrontier(ctx, repoPath, nextStarts, already, records, opts)
		if err != nil {
			return domain.CommitPage{}, err
		}
	}
	nextStarts = deferBlockedAncestors(nextStarts, parentIndex(records))
	if len(nextStarts) == 0 {
		hasMore = false
	}

	var nextCursor *string
	scannedNow := scanned + uint32(len(displayed))
	if hasMore {
		encoded := encodeHistoryCursor(snap.fp, scannedNow, already, nextStarts, nextLanes)
		nextCursor = &encoded
	}

	return domain.CommitPage{
		Commits:      displayed,
		NextCursor:   nextCursor,
		HasMore:      hasMore,
		Scanned:      scannedNow,
		SnapshotSize: snap.total,
	}, nil
}

func historyCursorExpired() error {
	return domain.NewProtocolError(
		errcodes.GitHistoryCursorExpired,
		"History changed or its cached page expired. Reload history to continue.",
	)
}

func (c *GitClient) historySnapshot(ctx context.Context, repoPath string) (historySnap, error) {
	key := filepath.Clean(repoPath)
	if eval, evalErr := filepath.EvalSymlinks(key); evalErr == nil {
		key = eval
	}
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

func encodeHistoryCursor(fp string, scanned uint32, emitted, starts, lanes []string) string {
	var b strings.Builder
	b.WriteString("v2|")
	b.WriteString(fp)
	b.WriteByte('|')
	b.WriteString(strconv.FormatUint(uint64(scanned), 10))
	writeCursorSHAs(&b, emitted)
	writeCursorSHAs(&b, starts)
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

func writeCursorSHAs(b *strings.Builder, shas []string) {
	b.WriteByte('|')
	b.WriteString(strconv.Itoa(len(shas)))
	for _, sha := range shas {
		b.WriteByte('|')
		b.WriteString(sha)
	}
}

func parseHistoryCursor(cursor, fp string) (historyCursor, bool) {
	parts := strings.Split(cursor, "|")
	if len(parts) < 6 || parts[0] != "v2" || parts[1] != fp {
		return historyCursor{}, false
	}
	scanned, err := strconv.ParseUint(parts[2], 10, 32)
	if err != nil {
		return historyCursor{}, false
	}
	pos := 3
	emitted, pos, ok := takeCursorSHAs(parts, pos, true)
	if !ok {
		return historyCursor{}, false
	}
	starts, pos, ok := takeCursorSHAs(parts, pos, false)
	if !ok || len(starts) < 1 {
		return historyCursor{}, false
	}
	if pos >= len(parts) {
		return historyCursor{}, false
	}
	laneCount, err := strconv.Atoi(parts[pos])
	if err != nil || laneCount < 0 {
		return historyCursor{}, false
	}
	pos++
	if pos > len(parts) || laneCount != len(parts)-pos {
		return historyCursor{}, false
	}
	lanes := make([]string, laneCount)
	for i, lane := range parts[pos:] {
		if lane == "." {
			continue
		}
		if !acceptHistorySHA(lane) {
			return historyCursor{}, false
		}
		lanes[i] = lane
	}
	return historyCursor{starts: starts, lanes: lanes, emitted: emitted, scanned: uint32(scanned)}, true
}

// takeCursorSHAs reads a count and that many SHAs. The count is compared with
// the fields still available before it is added to the index, so a huge count
// cannot overflow and panic.
func takeCursorSHAs(parts []string, pos int, allowEmpty bool) ([]string, int, bool) {
	if pos >= len(parts) {
		return nil, 0, false
	}
	count, err := strconv.Atoi(parts[pos])
	if err != nil || count < 0 {
		return nil, 0, false
	}
	pos++
	if pos > len(parts) || count > len(parts)-pos {
		return nil, 0, false
	}
	// A following section still needs its own count field, except when this
	// slice is allowed to consume the rest. Callers that need a later count
	// pass a count that must leave at least one field.
	if !allowEmpty && count < 1 {
		return nil, 0, false
	}
	if count == len(parts)-pos {
		return nil, 0, false
	}
	shas := append([]string(nil), parts[pos:pos+count]...)
	for _, sha := range shas {
		if !acceptHistorySHA(sha) {
			return nil, 0, false
		}
	}
	return shas, pos + count, true
}

// nextHistoryQueue is the walk state for the following page. The lookahead is
// first. already is every commit this walk has emitted, so a later page does
// not rebuild the frontier from only the current page. A path-limited walk
// does not follow raw parents: git log -- path already names the next row,
// and treesame parents are not part of that traversal.
func nextHistoryQueue(displayed []domain.CommitSummary, lookahead string, roots []string, already []string, followRawParents bool) []string {
	shown := make(map[string]struct{}, len(already)+len(displayed))
	for _, sha := range already {
		shown[sha] = struct{}{}
	}
	for _, commit := range displayed {
		shown[commit.SHA] = struct{}{}
	}
	seen := make(map[string]struct{})
	var queue []string
	add := func(sha string) {
		if !acceptHistorySHA(sha) {
			return
		}
		if _, ok := shown[sha]; ok {
			return
		}
		if _, ok := seen[sha]; ok {
			return
		}
		seen[sha] = struct{}{}
		queue = append(queue, sha)
	}
	add(lookahead)
	if followRawParents {
		for i := len(displayed) - 1; i >= 0; i-- {
			parents := displayed[i].Parents
			for j := len(parents) - 1; j >= 0; j-- {
				add(parents[j])
			}
		}
	}
	for _, root := range roots {
		add(root)
	}
	return queue
}

func historyFiltered(opts HistoryPageOptions) bool {
	return opts.Query != "" || opts.Author != "" || opts.Path != ""
}

func (c *GitClient) readHistoryRecords(ctx context.Context, repoPath string, revs []string, n int, opts HistoryPageOptions) ([]domain.CommitSummary, error) {
	if len(revs) == 0 || revs[0] == "--all" {
		return c.execHistoryLog(ctx, repoPath, revs, n, opts)
	}
	revs = filterHistorySHAs(revs)
	if len(revs) == 0 {
		return []domain.CommitSummary{}, nil
	}
	// One saved commit can walk its own ancestry. Several saved commits are
	// already ordered; git log --topo-order would sort those tips again.
	// Filtered and path-limited pages are one git log. Walking each hidden
	// parent would start a process per commit and would follow parents that
	// git log -- path prunes.
	if len(revs) == 1 || historyFiltered(opts) {
		return c.execHistoryLog(ctx, repoPath, revs, n, opts)
	}
	return c.readInSavedOrder(ctx, repoPath, revs, n, opts)
}

func (c *GitClient) readInSavedOrder(ctx context.Context, repoPath string, queue []string, n int, opts HistoryPageOptions) ([]domain.CommitSummary, error) {
	var out []domain.CommitSummary
	seen := make(map[string]struct{})
	inQueue := make(map[string]struct{}, len(queue))
	for _, sha := range queue {
		inQueue[sha] = struct{}{}
	}
	for len(out) < n && len(queue) > 0 {
		take := len(queue)
		if !historyFiltered(opts) && take > n-len(out) {
			take = n - len(out)
		}
		batch := queue[:take]
		queue = queue[take:]
		for _, sha := range batch {
			delete(inQueue, sha)
		}
		metas, err := c.logNoWalk(ctx, repoPath, batch, HistoryPageOptions{})
		if err != nil {
			return nil, err
		}
		matched := map[string]struct{}{}
		if historyFiltered(opts) {
			visible, err := c.logNoWalk(ctx, repoPath, batch, opts)
			if err != nil {
				return nil, err
			}
			for _, commit := range visible {
				matched[commit.SHA] = struct{}{}
			}
		}
		var discovered []string
		for _, commit := range metas {
			if _, dup := seen[commit.SHA]; dup {
				continue
			}
			seen[commit.SHA] = struct{}{}
			_, show := matched[commit.SHA]
			if !historyFiltered(opts) || show {
				if len(out) < n {
					out = append(out, commit)
				}
			}
			for _, parent := range commit.Parents {
				if !acceptHistorySHA(parent) {
					continue
				}
				if _, ok := seen[parent]; ok {
					continue
				}
				if _, ok := inQueue[parent]; ok {
					continue
				}
				discovered = appendUniqueSHA(discovered, parent)
				inQueue[parent] = struct{}{}
			}
		}
		// A shared ancestor stays behind every child still in the saved queue.
		// Putting it in front emits it before that child and lets the next
		// page show it again.
		queue = append(queue, discovered...)
		queue = deferBlockedAncestors(queue, parentIndex(metas))
	}
	return out, nil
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

func (c *GitClient) execHistoryLog(ctx context.Context, repoPath string, revs []string, n int, opts HistoryPageOptions) ([]domain.CommitSummary, error) {
	args := []string{"log", "--topo-order"}
	if len(revs) == 0 {
		args = append(args, "--all")
	} else {
		args = append(args, revs...)
	}
	args = append(args, "-n", strconv.Itoa(n), "--format="+logFormat)
	if opts.Query != "" {
		args = append(args, "--grep="+opts.Query, "--regexp-ignore-case")
	}
	if opts.Author != "" {
		args = append(args, "--author="+opts.Author, "--regexp-ignore-case")
	}
	if opts.Path != "" {
		args = append(args, "--", literalPathspec(opts.Path))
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
	return parseCommitLogRecords(res.Stdout), nil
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

// expandHiddenFrontier keeps commits the filter has not emitted and replaces
// a hidden root with the later matches reachable from it. One git log covers
// the whole hidden chain. Path limits use that same path-limited log, so a
// treesame parent is not added back.
func (c *GitClient) expandHiddenFrontier(ctx context.Context, repoPath string, queue, emitted []string, known []domain.CommitSummary, opts HistoryPageOptions) ([]string, error) {
	shown := make(map[string]struct{}, len(emitted))
	for _, sha := range emitted {
		shown[sha] = struct{}{}
	}
	knownSHA := make(map[string]struct{}, len(known))
	for _, commit := range known {
		knownSHA[commit.SHA] = struct{}{}
	}
	var keep, hidden []string
	seen := make(map[string]struct{})
	addKeep := func(sha string) {
		if !acceptHistorySHA(sha) {
			return
		}
		if _, ok := shown[sha]; ok {
			return
		}
		if _, ok := seen[sha]; ok {
			return
		}
		seen[sha] = struct{}{}
		keep = append(keep, sha)
	}
	for _, sha := range queue {
		if _, ok := shown[sha]; ok {
			continue
		}
		if _, ok := knownSHA[sha]; ok {
			addKeep(sha)
			continue
		}
		if acceptHistorySHA(sha) {
			hidden = appendUniqueSHA(hidden, sha)
		}
	}
	if len(hidden) == 0 {
		return keep, nil
	}
	// One log from every hidden root. Git skips the hidden chain internally
	// and, with -- path, omits commits that simplification would prune.
	found, err := c.execHistoryLog(ctx, repoPath, hidden, 64, opts)
	if err != nil {
		return nil, err
	}
	for _, commit := range found {
		addKeep(commit.SHA)
	}
	return keep, nil
}

func parentIndex(commits []domain.CommitSummary) map[string][]string {
	out := make(map[string][]string, len(commits))
	for _, commit := range commits {
		out[commit.SHA] = commit.Parents
	}
	return out
}

// deferBlockedAncestors moves a commit behind any still-queued child. A shared
// ancestor stays pending until every child that precedes it has been emitted.
func deferBlockedAncestors(queue []string, parents map[string][]string) []string {
	if len(queue) < 2 || len(parents) == 0 {
		return queue
	}
	inQueue := make(map[string]struct{}, len(queue))
	for _, sha := range queue {
		inQueue[sha] = struct{}{}
	}
	blocked := make(map[string]struct{})
	for _, sha := range queue {
		for _, parent := range parents[sha] {
			if _, ok := inQueue[parent]; ok {
				blocked[parent] = struct{}{}
			}
		}
	}
	if len(blocked) == 0 {
		return queue
	}
	ready := make([]string, 0, len(queue))
	later := make([]string, 0, len(blocked))
	for _, sha := range queue {
		if _, ok := blocked[sha]; ok {
			later = append(later, sha)
		} else {
			ready = append(ready, sha)
		}
	}
	return append(ready, later...)
}

func dropEmitted(records []domain.CommitSummary, emitted []string) []domain.CommitSummary {
	if len(emitted) == 0 || len(records) == 0 {
		return records
	}
	shown := make(map[string]struct{}, len(emitted))
	for _, sha := range emitted {
		shown[sha] = struct{}{}
	}
	out := make([]domain.CommitSummary, 0, len(records))
	for _, commit := range records {
		if _, ok := shown[commit.SHA]; ok {
			continue
		}
		out = append(out, commit)
	}
	return out
}

func commitSHAs(commits []domain.CommitSummary) []string {
	out := make([]string, len(commits))
	for i, commit := range commits {
		out[i] = commit.SHA
	}
	return out
}

func (c *GitClient) logNoWalk(ctx context.Context, repoPath string, revs []string, opts HistoryPageOptions) ([]domain.CommitSummary, error) {
	revs = filterHistorySHAs(revs)
	if len(revs) == 0 {
		return []domain.CommitSummary{}, nil
	}
	args := []string{"log", "--no-walk", "--format=" + logFormat}
	args = append(args, revs...)
	if opts.Query != "" {
		args = append(args, "--grep="+opts.Query, "--regexp-ignore-case")
	}
	if opts.Author != "" {
		args = append(args, "--author="+opts.Author, "--regexp-ignore-case")
	}
	if opts.Path != "" {
		args = append(args, "--", literalPathspec(opts.Path))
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
	parsed := parseCommitLogRecords(res.Stdout)
	bySHA := make(map[string]domain.CommitSummary, len(parsed))
	for _, commit := range parsed {
		bySHA[commit.SHA] = commit
	}
	ordered := make([]domain.CommitSummary, 0, len(parsed))
	for _, sha := range revs {
		if commit, ok := bySHA[sha]; ok {
			ordered = append(ordered, commit)
		}
	}
	return ordered, nil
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
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "--verify", ref+"^{commit}")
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
