package watcher

import (
	"os"
	"path"
	"path/filepath"
	"strings"
)

type ignoreRule struct {
	baseDir  string
	negated  bool
	dirOnly  bool
	anchored bool
	segs     []string
}

type ignoreMatcher struct {
	rules []ignoreRule
	dirs  []string
}

// loadIgnoreMatcher loads global excludes, <gitDir>/info/exclude, root .gitignore,
// and nested worktree .gitignore files in increasing precedence order.
func loadIgnoreMatcher(repoPath string) *ignoreMatcher {
	m := &ignoreMatcher{}

	for _, globalPath := range resolveGlobalExcludesPaths() {
		if data, err := os.ReadFile(globalPath); err == nil {
			m.rules = append(m.rules, parseIgnoreLines("", data)...)
		}
	}

	gitDir := resolveGitDir(repoPath)
	if gitDir != "" {
		if data, err := os.ReadFile(filepath.Join(gitDir, "info", "exclude")); err == nil {
			m.rules = append(m.rules, parseIgnoreLines("", data)...)
		}
	}

	if data, err := os.ReadFile(filepath.Join(repoPath, ".gitignore")); err == nil {
		m.rules = append(m.rules, parseIgnoreLines("", data)...)
	}

	// Read child ignore rules before descending, and prune entire ignored subtrees.
	var visit func(string, string)
	visit = func(parent, prefix string) {
		entries, _ := os.ReadDir(parent)
		for _, e := range entries {
			if !e.IsDir() || isNoisyDirName(e.Name()) {
				continue
			}
			rel := path.Join(prefix, e.Name())
			if m.Match(rel, true) {
				continue
			}
			dir := filepath.Join(parent, e.Name())
			m.dirs = append(m.dirs, dir)
			if data, err := os.ReadFile(filepath.Join(dir, ".gitignore")); err == nil {
				m.rules = append(m.rules, parseIgnoreLines(rel, data)...)
			}
			visit(dir, rel)
		}
	}
	visit(repoPath, "")
	return m
}

// Match returns true if relPath (relative to repository root) should be ignored.
func (m *ignoreMatcher) Match(relPath string, isDir bool) bool {
	if m == nil || len(m.rules) == 0 {
		return false
	}

	p := normalizeIgnoreRelPath(relPath)
	if p == "" || p == "." || p == ".git" || strings.HasPrefix(p, ".git/") {
		return false
	}

	// Git ignores everything inside an ignored directory regardless of child negation rules.
	parts := strings.Split(p, "/")
	for i := 0; i < len(parts)-1; i++ {
		prefix := strings.Join(parts[:i+1], "/")
		if m.evalPath(prefix, true) {
			return true
		}
	}

	return m.evalPath(p, isDir)
}

func (m *ignoreMatcher) evalPath(p string, isDir bool) bool {
	ignored := false
	for _, r := range m.rules {
		localRel := p
		if r.baseDir != "" {
			prefix := r.baseDir + "/"
			if !strings.HasPrefix(p, prefix) {
				continue
			}
			localRel = strings.TrimPrefix(p, prefix)
		}
		if r.dirOnly && !isDir {
			continue
		}
		if r.matchLocal(localRel) {
			ignored = !r.negated
		}
	}
	return ignored
}

func (r ignoreRule) matchLocal(localRel string) bool {
	if !r.anchored && len(r.segs) == 1 {
		return matchSingleSegment(r.segs[0], path.Base(localRel))
	}
	pathSegs := strings.Split(localRel, "/")
	return matchSegments(r.segs, pathSegs)
}

func matchSingleSegment(pattern, seg string) bool {
	// Collapse "**" inside a single filename pattern because path.Match uses "*".
	for strings.Contains(pattern, "**") {
		pattern = strings.ReplaceAll(pattern, "**", "*")
	}
	matched, err := path.Match(pattern, seg)
	if err != nil {
		return pattern == seg
	}
	return matched
}

func matchSegments(pSegs, pathSegs []string) bool {
	pn, sn := len(pSegs), len(pathSegs)
	// dp[j] indicates whether pSegs[i:] matches pathSegs[j:].
	next := make([]bool, sn+1)
	next[sn] = true

	for i := pn - 1; i >= 0; i-- {
		cur := make([]bool, sn+1)
		pat := pSegs[i]
		if pat == "**" {
			// Trailing "/**" (with a prefix) requires at least one segment under it.
			if i == pn-1 && pn >= 2 {
				for j := 0; j < sn; j++ {
					cur[j] = true
				}
			} else {
				cur[sn] = next[sn]
				for j := sn - 1; j >= 0; j-- {
					cur[j] = next[j] || cur[j+1]
				}
			}
		} else {
			for j := 0; j < sn; j++ {
				if next[j+1] && matchSingleSegment(pat, pathSegs[j]) {
					cur[j] = true
				}
			}
		}
		next = cur
	}

	return next[0]
}

func parseIgnoreLines(baseDir string, data []byte) []ignoreRule {
	normalizedBase := normalizeIgnoreRelPath(baseDir)
	rawLines := strings.Split(string(data), "\n")
	rules := make([]ignoreRule, 0, len(rawLines))

	for _, raw := range rawLines {
		line := strings.TrimSuffix(raw, "\r")
		line = trimTrailingUnescapedSpaces(line)
		if line == "" {
			continue
		}
		if strings.HasPrefix(line, "#") {
			continue
		}

		negated := false
		if strings.HasPrefix(line, "!") {
			negated = true
			line = line[1:]
		}
		if line == "" {
			continue
		}

		line = unescapeIgnorePattern(line)
		if line == "" {
			continue
		}

		dirOnly := false
		if strings.HasSuffix(line, "/") {
			dirOnly = true
			line = strings.TrimRight(line, "/")
		}
		if line == "" {
			continue
		}

		anchored := strings.Contains(line, "/")
		line = strings.TrimLeft(line, "/")
		if line == "" {
			continue
		}

		rules = append(rules, ignoreRule{
			baseDir:  normalizedBase,
			negated:  negated,
			dirOnly:  dirOnly,
			anchored: anchored,
			segs:     strings.Split(line, "/"),
		})
	}
	return rules
}

func trimTrailingUnescapedSpaces(s string) string {
	end := len(s)
	for end > 0 && s[end-1] == ' ' {
		backslashes := 0
		for k := end - 2; k >= 0 && s[k] == '\\'; k-- {
			backslashes++
		}
		if backslashes%2 == 1 {
			break
		}
		end--
	}
	return s[:end]
}

func unescapeIgnorePattern(s string) string {
	if !strings.ContainsRune(s, '\\') {
		return s
	}
	var b strings.Builder
	b.Grow(len(s))
	for i := 0; i < len(s); i++ {
		if s[i] == '\\' && i+1 < len(s) {
			next := s[i+1]
			if next == '#' || next == '!' || next == ' ' || next == '\\' {
				b.WriteByte(next)
				i++
				continue
			}
		}
		b.WriteByte(s[i])
	}
	return b.String()
}

func normalizeIgnoreRelPath(p string) string {
	slashed := filepath.ToSlash(p)
	slashed = strings.TrimPrefix(slashed, "./")
	slashed = strings.TrimLeft(slashed, "/")
	slashed = strings.TrimRight(slashed, "/")
	return slashed
}

func resolveGitDir(repoPath string) string {
	dotGit := filepath.Join(repoPath, ".git")
	info, err := os.Stat(dotGit)
	if err != nil {
		return ""
	}
	if info.IsDir() {
		return dotGit
	}
	data, err := os.ReadFile(dotGit)
	if err != nil {
		return ""
	}
	firstLine := strings.SplitN(string(data), "\n", 2)[0]
	line := strings.TrimSpace(strings.TrimSuffix(firstLine, "\r"))
	if !strings.HasPrefix(strings.ToLower(line), "gitdir:") {
		return ""
	}
	target := strings.TrimSpace(line[len("gitdir:"):])
	if target == "" {
		return ""
	}
	if !filepath.IsAbs(target) {
		target = filepath.Join(repoPath, target)
	}
	return filepath.Clean(target)
}

func resolveGlobalExcludesPaths() []string {
	home, _ := os.UserHomeDir()
	xdgConfig := strings.TrimSpace(os.Getenv("XDG_CONFIG_HOME"))
	if xdgConfig == "" && home != "" {
		xdgConfig = filepath.Join(home, ".config")
	}

	var configFiles []string
	if envGlobal, ok := os.LookupEnv("GIT_CONFIG_GLOBAL"); ok {
		envGlobal = strings.TrimSpace(envGlobal)
		if envGlobal != "" {
			configFiles = append(configFiles, expandHomePath(envGlobal, home))
		}
	} else {
		if xdgConfig != "" {
			configFiles = append(configFiles, filepath.Join(xdgConfig, "git", "config"))
		}
		if home != "" {
			configFiles = append(configFiles, filepath.Join(home, ".gitconfig"))
		}
	}

	var excludesPath string
	found := false
	for _, cfgPath := range configFiles {
		data, err := os.ReadFile(cfgPath)
		if err != nil {
			continue
		}
		if p, ok := parseGitConfigExcludesFile(data); ok {
			excludesPath = p
			found = true
		}
	}

	if found {
		if excludesPath == "" {
			return nil
		}
		return []string{expandHomePath(excludesPath, home)}
	}

	if xdgConfig != "" {
		return []string{filepath.Join(xdgConfig, "git", "ignore")}
	}
	return nil
}

func parseGitConfigExcludesFile(data []byte) (string, bool) {
	inCore := false
	val := ""
	found := false

	for _, raw := range strings.Split(string(data), "\n") {
		line := stripGitConfigComment(strings.TrimSpace(strings.TrimSuffix(raw, "\r")))
		if line == "" {
			continue
		}
		if strings.HasPrefix(line, "[") {
			if end := strings.IndexByte(line, ']'); end > 0 {
				sec := strings.TrimSpace(line[1:end])
				inCore = strings.EqualFold(sec, "core")
			} else {
				inCore = false
			}
			continue
		}
		if !inCore {
			continue
		}
		eq := strings.IndexByte(line, '=')
		if eq < 0 {
			continue
		}
		key := strings.TrimSpace(line[:eq])
		if !strings.EqualFold(key, "excludesfile") {
			continue
		}
		val = unquoteGitConfigValue(strings.TrimSpace(line[eq+1:]))
		found = true
	}

	if !found {
		return "", false
	}
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		return expandHomePath(val, home), true
	}
	return val, true
}

func stripGitConfigComment(line string) string {
	inQuote := false
	escaped := false
	for i := 0; i < len(line); i++ {
		c := line[i]
		if escaped {
			escaped = false
			continue
		}
		if c == '\\' && inQuote {
			escaped = true
			continue
		}
		if c == '"' {
			inQuote = !inQuote
			continue
		}
		if !inQuote && (c == '#' || c == ';') {
			return strings.TrimSpace(line[:i])
		}
	}
	return line
}

func unquoteGitConfigValue(val string) string {
	if len(val) >= 2 && val[0] == '"' && val[len(val)-1] == '"' {
		inner := val[1 : len(val)-1]
		var b strings.Builder
		b.Grow(len(inner))
		for i := 0; i < len(inner); i++ {
			if inner[i] == '\\' && i+1 < len(inner) {
				b.WriteByte(inner[i+1])
				i++
				continue
			}
			b.WriteByte(inner[i])
		}
		return b.String()
	}
	return val
}

func expandHomePath(p, home string) string {
	if home == "" || p == "" {
		return p
	}
	if p == "~" {
		return home
	}
	if strings.HasPrefix(p, "~/") || strings.HasPrefix(p, `~\`) {
		return filepath.Join(home, p[2:])
	}
	return p
}

func isIgnoreConfigFile(repoPath, absPath string) bool {
	rel, err := filepath.Rel(repoPath, absPath)
	if err != nil {
		return false
	}
	slashed := filepath.ToSlash(rel)
	if slashed == ".gitignore" {
		return true
	}
	parts := strings.Split(slashed, "/")
	if parts[len(parts)-1] != ".gitignore" {
		return false
	}
	for _, name := range parts[:len(parts)-1] {
		if name == ".." || isNoisyDirName(name) {
			return false
		}
	}
	return true
}

func isLocalExcludeFile(gitDir, absPath string) bool {
	if gitDir == "" {
		return false
	}
	return filepath.Clean(absPath) == filepath.Join(gitDir, "info", "exclude")
}
