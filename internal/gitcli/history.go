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

type historySnap struct {
	fp    string
	total uint32
	tips  []string
}

func (s historySnap) clone() historySnap {
	s.tips = append([]string(nil), s.tips...)
	return s
}

type historySnapEntry struct {
	stamp string
	snap  historySnap
}

// historySnaps caches the ref fingerprint and total commit count until refs change.
// Pages of an unchanged repository reuse the entry instead of running show-ref,
// rev-parse HEAD, and rev-list --count again.
var (
	historySnapMu sync.Mutex
	historySnaps  = map[string]historySnapEntry{}
)

type historyCursor struct {
	starts  []string
	lanes   []string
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
	var scanned uint32
	if opts.Cursor != "" {
		parsed, ok := parseHistoryCursor(opts.Cursor, snap.fp)
		if !ok {
			return domain.CommitPage{}, historyCursorExpired()
		}
		starts = parsed.starts
		lanes = parsed.lanes
		scanned = parsed.scanned
	}

	args := []string{"log", "--topo-order"}
	if len(starts) == 0 {
		args = append(args, "--all")
	} else {
		args = append(args, starts...)
	}
	args = append(args, "-n", strconv.Itoa(limit+1), "--format="+logFormat)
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
		return domain.CommitPage{}, ClassifyGitError("log", res, err)
	}
	if res.ExitCode != 0 {
		lower := strings.ToLower(string(res.Stderr))
		if strings.Contains(lower, "does not have any commits yet") || strings.Contains(lower, "your current branch") {
			return domain.CommitPage{Commits: []domain.CommitSummary{}}, nil
		}
		return domain.CommitPage{}, ClassifyGitError("log", res, err)
	}

	records := parseCommitLogRecords(res.Stdout)
	hasMore := len(records) > limit
	displayed := records
	var lookahead string
	if hasMore {
		lookahead = records[limit].SHA
		displayed = records[:limit]
	}
	nextLanes := continueLanes(displayed, lanes)

	boundary := snap.tips
	if opts.Cursor != "" {
		boundary = starts
	}
	nextStarts := nextHistoryStarts(displayed, boundary, lookahead)
	if len(nextStarts) == 0 {
		hasMore = false
	}

	var nextCursor *string
	scannedNow := scanned + uint32(len(displayed))
	if hasMore {
		encoded := encodeHistoryCursor(snap.fp, scannedNow, nextStarts, nextLanes)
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
	stamp, stampErr := historyRefStamp(repoPath)
	if stampErr == nil {
		historySnapMu.Lock()
		ent, ok := historySnaps[key]
		historySnapMu.Unlock()
		if ok && ent.stamp == stamp {
			return ent.snap.clone(), nil
		}
	}

	snap, err := c.computeHistorySnapshot(ctx, repoPath)
	if err != nil {
		return historySnap{}, err
	}
	if stampErr == nil {
		if stamp2, err2 := historyRefStamp(repoPath); err2 == nil && stamp2 == stamp {
			historySnapMu.Lock()
			historySnaps[key] = historySnapEntry{stamp: stamp, snap: snap.clone()}
			historySnapMu.Unlock()
		}
	}
	return snap, nil
}

func (c *GitClient) computeHistorySnapshot(ctx context.Context, repoPath string) (historySnap, error) {
	refsRes, err := c.RunRead(ctx, repoPath, "show-ref", "--dereference")
	if err != nil {
		return historySnap{}, ClassifyGitError("show-ref", refsRes, err)
	}
	headRes, _ := c.RunRead(ctx, repoPath, "rev-parse", "--verify", "HEAD")

	h := sha256.New()
	_, _ = h.Write(headRes.Stdout)
	_, _ = h.Write([]byte{0})
	_, _ = h.Write(refsRes.Stdout)
	fp := hex.EncodeToString(h.Sum(nil))[:16]

	var total uint32
	if headRes.ExitCode == 0 {
		cntRes, cntErr := c.RunRead(ctx, repoPath, "rev-list", "--count", "--all")
		if cntErr == nil && cntRes.ExitCode == 0 {
			if n, pErr := strconv.ParseUint(strings.TrimSpace(string(cntRes.Stdout)), 10, 32); pErr == nil {
				total = uint32(n)
			}
		}
	}

	tips := parseRefTips(refsRes.Stdout)
	if headRes.ExitCode == 0 {
		if headSHA := strings.TrimSpace(string(headRes.Stdout)); historySHAPattern.MatchString(headSHA) {
			tips = appendUniqueSHA(tips, headSHA)
		}
	}
	return historySnap{fp: fp, total: total, tips: tips}, nil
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
		if !ok || !historySHAPattern.Match(sha) {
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

// historyRefStamp fingerprints ref metadata. A matching stamp means the cached
// commit count and ref fingerprint are still valid, so the page does not rescan.
func historyRefStamp(repoPath string) (string, error) {
	gitDir, commonDir, err := locateHistoryGitDirs(repoPath)
	if err != nil {
		return "", err
	}
	files := []string{
		filepath.Join(gitDir, "HEAD"),
		filepath.Join(commonDir, "packed-refs"),
	}
	if commonDir != gitDir {
		files = append(files, filepath.Join(commonDir, "HEAD"))
	}
	refsDir := filepath.Join(commonDir, "refs")
	walkErr := filepath.WalkDir(refsDir, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.Type().IsRegular() {
			files = append(files, path)
		}
		return nil
	})
	if walkErr != nil && !os.IsNotExist(walkErr) {
		return "", walkErr
	}

	sort.Strings(files)
	h := sha256.New()
	for _, path := range files {
		info, statErr := os.Stat(path)
		if statErr != nil {
			if os.IsNotExist(statErr) {
				continue
			}
			return "", statErr
		}
		_, _ = fmt.Fprintf(h, "%s\x00%d\x00%d\n", path, info.ModTime().UnixNano(), info.Size())
	}
	return hex.EncodeToString(h.Sum(nil)), nil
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

func encodeHistoryCursor(fp string, scanned uint32, starts, lanes []string) string {
	var b strings.Builder
	b.WriteString("v1|")
	b.WriteString(fp)
	b.WriteByte('|')
	b.WriteString(strconv.FormatUint(uint64(scanned), 10))
	b.WriteByte('|')
	b.WriteString(strconv.Itoa(len(starts)))
	for _, sha := range starts {
		b.WriteByte('|')
		b.WriteString(sha)
	}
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
	if len(parts) < 5 || parts[0] != "v1" || parts[1] != fp {
		return historyCursor{}, false
	}
	scanned, err := strconv.ParseUint(parts[2], 10, 32)
	if err != nil {
		return historyCursor{}, false
	}
	startCount, err := strconv.Atoi(parts[3])
	if err != nil || startCount < 1 {
		return historyCursor{}, false
	}
	pos := 4
	if pos+startCount >= len(parts) {
		return historyCursor{}, false
	}
	starts := append([]string(nil), parts[pos:pos+startCount]...)
	for _, sha := range starts {
		if !historySHAPattern.MatchString(sha) {
			return historyCursor{}, false
		}
	}
	pos += startCount
	laneCount, err := strconv.Atoi(parts[pos])
	if err != nil || laneCount < 0 {
		return historyCursor{}, false
	}
	pos++
	if pos+laneCount != len(parts) {
		return historyCursor{}, false
	}
	lanes := make([]string, laneCount)
	for i, lane := range parts[pos:] {
		if lane == "." {
			continue
		}
		if !historySHAPattern.MatchString(lane) {
			return historyCursor{}, false
		}
		lanes[i] = lane
	}
	return historyCursor{starts: starts, lanes: lanes, scanned: uint32(scanned)}, true
}

// nextHistoryStarts is the commit boundary for the following page: parents of the
// commits just shown, plus any ref tips not shown yet, plus the lookahead commit.
func nextHistoryStarts(displayed []domain.CommitSummary, previous []string, lookahead string) []string {
	shown := make(map[string]struct{}, len(displayed))
	for _, commit := range displayed {
		shown[commit.SHA] = struct{}{}
	}
	seen := make(map[string]struct{})
	var starts []string
	add := func(sha string) {
		if !historySHAPattern.MatchString(sha) {
			return
		}
		if _, ok := shown[sha]; ok {
			return
		}
		if _, ok := seen[sha]; ok {
			return
		}
		seen[sha] = struct{}{}
		starts = append(starts, sha)
	}
	for i := len(displayed) - 1; i >= 0; i-- {
		parents := displayed[i].Parents
		for j := len(parents) - 1; j >= 0; j-- {
			add(parents[j])
		}
	}
	for _, sha := range previous {
		add(sha)
	}
	add(lookahead)
	return starts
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
