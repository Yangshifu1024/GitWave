package oscommands

import (
	"bytes"
	"errors"
	"slices"
	"strings"
	"unicode/utf16"
)

// errEnvNUL is returned when a Windows environment entry contains a NUL byte.
// The whole block fails. A partial block is not returned.
var errEnvNUL = errors.New("exec: environment variable contains NUL")

// windowsPathExt parses PATHEXT. An empty value is the Windows default list.
func windowsPathExt(pathext string) []string {
	if pathext == "" {
		return []string{".com", ".exe", ".bat", ".cmd"}
	}
	var exts []string
	for _, e := range strings.Split(pathext, ";") {
		if e == "" {
			continue
		}
		e = strings.ToLower(e)
		if e[0] != '.' {
			e = "." + e
		}
		exts = append(exts, e)
	}
	return exts
}

// resolveWindowsExe chooses lpApplicationName. Suffix search follows
// lookExtensions and does not stat a FullPath result. joinExeDirAndFName runs
// only after that string is chosen, using fullPath to normalize Dir first.
func resolveWindowsExe(path, dir string, exts []string, fullPath func(string) (string, error), exists func(string) bool) (string, bool) {
	chosen, ok := lookWindowsExtensions(path, dir, exts, exists)
	if !ok {
		return "", false
	}
	if dir == "" {
		return chosen, true
	}
	abs, err := joinWindowsExeDir(dir, chosen, fullPath)
	if err != nil {
		return "", false
	}
	return abs, true
}

// lookWindowsExtensions is the PATHEXT phase. A base name is searched as
// ".\" plus that name. A PATHEXT extension is returned unchanged. Otherwise
// the returned string is the original path plus only the suffix that was
// added, even when the stat used Join(Dir, path).
func lookWindowsExtensions(path, dir string, exts []string, exists func(string) bool) (string, bool) {
	if path == "" {
		return "", false
	}
	if ext := fileExt(path); ext != "" && pathExtContains(ext, exts) {
		return path, true
	}
	search := path
	if isWindowsBaseName(path) {
		search = `.\` + path
	}
	if dir == "" || windowsHasVolume(search) || isRootRelative(search) {
		found, ok := findWindowsExecutable(search, exts, exists)
		if !ok {
			return "", false
		}
		return path + strings.TrimPrefix(found, search), true
	}
	joined := extensionJoin(dir, search)
	found, ok := findWindowsExecutable(joined, exts, exists)
	if !ok {
		return "", false
	}
	return path + strings.TrimPrefix(found, joined), true
}

func findWindowsExecutable(file string, exts []string, exists func(string) bool) (string, bool) {
	if len(exts) == 0 {
		if exists(file) {
			return file, true
		}
		return "", false
	}
	if fileExt(file) != "" && exists(file) {
		return file, true
	}
	for _, ext := range exts {
		if exists(file + ext) {
			return file + ext, true
		}
	}
	return "", false
}

// joinWindowsExeDir is joinExeDirAndFName. fullPath normalizes Dir before the
// drive check and the join. Drive-absolute and UNC names stay unchanged. A
// root-relative name takes the drive of the normalized Dir. A drive-relative
// name is joined only when that Dir is on the same drive.
func joinWindowsExeDir(dir, p string, fullPath func(string) (string, error)) (string, error) {
	if p == "" {
		return "", errors.New("empty executable name")
	}
	if fullPath == nil {
		fullPath = func(s string) (string, error) { return s, nil }
	}
	if len(p) > 2 && isWinSlash(p[0]) && isWinSlash(p[1]) {
		return p, nil
	}
	if len(p) > 1 && p[1] == ':' {
		if len(p) == 2 {
			return "", errors.New("empty executable name")
		}
		if isWinSlash(p[2]) {
			return p, nil
		}
		normalDir, err := normalizedWindowsDir(dir, fullPath)
		if err != nil {
			return "", err
		}
		if len(normalDir) > 0 && windowsDriveEqual(p[0], normalDir[0]) {
			return fullPath(normalDir + `\` + p[2:])
		}
		return fullPath(p)
	}
	normalDir, err := normalizedWindowsDir(dir, fullPath)
	if err != nil {
		return "", err
	}
	if len(p) > 0 && isWinSlash(p[0]) {
		if len(normalDir) < 2 {
			return "", errors.New("directory has no drive")
		}
		return fullPath(normalDir[:2] + p)
	}
	return fullPath(normalDir + `\` + p)
}

func isWinSlash(c byte) bool {
	return c == '\\' || c == '/'
}

func windowsDriveEqual(a, b byte) bool {
	if 'a' <= a && a <= 'z' {
		a -= 'a' - 'A'
	}
	if 'a' <= b && b <= 'z' {
		b -= 'a' - 'A'
	}
	return a == b
}

func pathExtContains(ext string, exts []string) bool {
	for _, e := range exts {
		if strings.EqualFold(ext, e) {
			return true
		}
	}
	return false
}

func isWindowsBaseName(path string) bool {
	return path != "" && !strings.ContainsAny(path, `\/:`)
}

func windowsHasVolume(path string) bool {
	if len(path) >= 2 && path[1] == ':' && isWinLetter(path[0]) {
		return true
	}
	return len(path) > 2 && isWinSlash(path[0]) && isWinSlash(path[1])
}

func isRootRelative(path string) bool {
	return path != "" && isWinSlash(path[0]) && (len(path) <= 1 || !isWinSlash(path[1]))
}

func isWinLetter(c byte) bool {
	return ('a' <= c && c <= 'z') || ('A' <= c && c <= 'Z')
}

// errUNCDir is returned when the normalized working directory is a UNC path.
// Go's normalizeDir rejects that with EINVAL. A UNC executable name is still
// allowed and is handled before the directory is normalized.
var errUNCDir = errors.New("windows directory is a UNC path")

func normalizedWindowsDir(dir string, fullPath func(string) (string, error)) (string, error) {
	ndir, err := fullPath(dir)
	if err != nil {
		return "", err
	}
	if len(ndir) > 2 && isWinSlash(ndir[0]) && isWinSlash(ndir[1]) {
		return "", errUNCDir
	}
	return ndir, nil
}

// extensionJoin builds the path passed to exists during suffix search.
// Production on Windows replaces it with path/filepath.Join so a UNC
// directory stays in the UNC namespace. The hand-rolled joiner remains
// the default for the drive-relative tests.
var extensionJoin = windowsCleanJoin

// windowsCleanJoin matches path/filepath.Join on Windows, including Clean.
// A directory that ends in ':' does not gain a separator: Join(`C:`, `git`)
// is `C:git`, while Join(`C:`, `\git`) is `C:\git`.
func windowsCleanJoin(elem ...string) string {
	return windowsClean(windowsJoin(elem...))
}

func windowsJoin(elem ...string) string {
	var b strings.Builder
	var lastChar byte
	for _, e := range elem {
		switch {
		case b.Len() == 0:
		case isWinSlash(lastChar):
			for len(e) > 0 && isWinSlash(e[0]) {
				e = e[1:]
			}
		case lastChar == ':':
		default:
			b.WriteByte('\\')
			lastChar = '\\'
		}
		if len(e) > 0 {
			b.WriteString(e)
			lastChar = e[len(e)-1]
		}
	}
	return b.String()
}

func windowsVolumeLen(path string) int {
	if len(path) >= 2 && path[1] == ':' {
		return 2
	}
	if len(path) < 2 || !isWinSlash(path[0]) || !isWinSlash(path[1]) {
		return 0
	}
	// \\server\share is the volume. The index of the slash after the share
	// is the length, so the following separator stays in the path body.
	seps := 0
	for i := 2; i < len(path); i++ {
		if isWinSlash(path[i]) {
			seps++
			if seps == 2 {
				return i
			}
		}
	}
	return len(path)
}

func windowsClean(path string) string {
	if path == "" {
		return "."
	}
	volLen := windowsVolumeLen(path)
	vol := path[:volLen]
	rest := strings.ReplaceAll(path[volLen:], "/", `\`)
	if rest == "" {
		if vol == "" {
			return "."
		}
		return vol + "."
	}
	rooted := isWinSlash(rest[0])
	var out []string
	dotdot := 0
	for _, part := range strings.Split(rest, `\`) {
		switch part {
		case "", ".":
			continue
		case "..":
			if len(out) > dotdot {
				out = out[:len(out)-1]
				continue
			}
			if !rooted {
				out = append(out, "..")
				dotdot = len(out)
			}
		default:
			out = append(out, part)
		}
	}
	var b strings.Builder
	b.WriteString(vol)
	if rooted {
		b.WriteByte('\\')
	}
	for i, part := range out {
		if i > 0 {
			b.WriteByte('\\')
		}
		b.WriteString(part)
	}
	if !rooted && len(out) == 0 {
		if vol == "" {
			return "."
		}
		return vol + "."
	}
	return b.String()
}

func fileExt(path string) string {
	i := strings.LastIndex(path, ".")
	if i < 0 {
		return ""
	}
	if strings.LastIndexAny(path, `\/`) > i {
		return ""
	}
	return path[i:]
}

// prepareWindowsEnv deduplicates a non-nil Windows environment and ensures
// SYSTEMROOT is present. A nil environment is not passed here: the caller
// inherits the parent instead. Keys are case-insensitive, the last occurrence
// wins, and stored spelling is unchanged. A NUL byte fails the whole block.
// "=C:" and "=D:" stay distinct because a leading "=" is part of the key.
func prepareWindowsEnv(env []string, systemRoot string) ([]string, error) {
	deduped, err := dedupeWindowsEnv(env)
	if err != nil {
		return nil, err
	}
	return sortWindowsEnv(addWindowsSystemRoot(deduped, systemRoot)), nil
}

// sortWindowsEnv orders a CreateProcess environment block by name. Keys are
// compared with ASCII case-folding on the text before the first "=".
func sortWindowsEnv(env []string) []string {
	if len(env) < 2 {
		return env
	}
	out := slices.Clone(env)
	slices.SortStableFunc(out, func(a, b string) int {
		return bytes.Compare(asciiFoldEnvKey(a), asciiFoldEnvKey(b))
	})
	return out
}

func asciiFoldEnvKey(kv string) []byte {
	eq := strings.IndexByte(kv, '=')
	if eq < 0 {
		return nil
	}
	key := []byte(kv[:eq])
	for i, b := range key {
		if 'a' <= b && b <= 'z' {
			key[i] -= 'a' - 'A'
		}
	}
	return key
}

func dedupeWindowsEnv(env []string) ([]string, error) {
	var nulErr error
	out := make([]string, 0, len(env))
	saw := make(map[string]bool, len(env))
	for n := len(env); n > 0; n-- {
		kv := env[n-1]
		if strings.IndexByte(kv, 0) != -1 {
			nulErr = errEnvNUL
			continue
		}
		i := strings.Index(kv, "=")
		if i == 0 {
			// A key that starts with "=" includes that "=" and the text up to
			// the next "=". "=C:" and "=D:" are different keys.
			i = strings.Index(kv[1:], "=") + 1
		}
		if i < 0 {
			if kv != "" {
				out = append(out, kv)
			}
			continue
		}
		k := strings.ToLower(kv[:i])
		if saw[k] {
			continue
		}
		saw[k] = true
		out = append(out, kv)
	}
	for i := 0; i < len(out)/2; i++ {
		j := len(out) - i - 1
		out[i], out[j] = out[j], out[i]
	}
	return out, nulErr
}

// encodeWindowsEnvBlock matches Go's createEnvBlock. Each entry is encoded
// with utf16.AppendRune, which replaces invalid UTF-8 with U+FFFD, followed
// by one NUL. The block ends with one extra NUL. A NUL byte inside an entry
// fails the whole block.
func encodeWindowsEnvBlock(entries []string) ([]uint16, error) {
	for _, entry := range entries {
		if strings.IndexByte(entry, 0) != -1 {
			return nil, errEnvNUL
		}
	}
	if len(entries) == 0 {
		// An empty block is an empty string followed by the block terminator.
		return []uint16{0, 0}, nil
	}
	var block []uint16
	for _, entry := range entries {
		for _, r := range entry {
			block = utf16.AppendRune(block, r)
		}
		block = utf16.AppendRune(block, 0)
	}
	block = utf16.AppendRune(block, 0)
	return block, nil
}

func addWindowsSystemRoot(env []string, systemRoot string) []string {
	for _, kv := range env {
		k, _, ok := strings.Cut(kv, "=")
		if !ok {
			continue
		}
		if strings.EqualFold(k, "SYSTEMROOT") {
			return env
		}
	}
	return append(env, "SYSTEMROOT="+systemRoot)
}
