package oscommands

import (
	"bytes"
	"errors"
	"slices"
	"strings"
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

// resolveWindowsExe chooses the lpApplicationName passed to CreateProcess.
// CreateProcess resolves that name against the parent's directory, so the
// result is the absolute path produced by the same join rules as
// joinExeDirAndFName. UNC and drive-absolute paths stay unchanged.
//
// An extension that is already in PATHEXT is not searched further, even when
// the file is missing: git.exe does not become git.exe.com. Any other
// extension takes an exact-file check and then each PATHEXT entry in order.
// A non-empty PATHEXT list is not preceded by a bare-name probe.
func resolveWindowsExe(path, dir string, exts []string, exists func(string) bool) (string, bool) {
	if path == "" {
		return "", false
	}
	if ext := fileExt(path); ext != "" {
		for _, e := range exts {
			if strings.EqualFold(ext, e) {
				return normalizeWindowsExe(dir, path), true
			}
		}
		exact := normalizeWindowsExe(dir, path)
		if exists(exact) {
			return exact, true
		}
	}
	for _, ext := range exts {
		resolved := normalizeWindowsExe(dir, path+ext)
		if exists(resolved) {
			return resolved, true
		}
	}
	return "", false
}

// normalizeWindowsExe applies joinExeDirAndFName without calling Win32
// FullPath. Drive-absolute and UNC names stay put. A root-relative name takes
// the drive of dir. A drive-relative name is joined only when dir is on the
// same drive.
func normalizeWindowsExe(dir, p string) string {
	if p == "" {
		return p
	}
	if len(p) > 2 && isWinSlash(p[0]) && isWinSlash(p[1]) {
		return p
	}
	if len(p) > 1 && p[1] == ':' {
		if len(p) == 2 || isWinSlash(p[2]) {
			return p
		}
		if len(dir) > 0 && windowsDriveEqual(p[0], dir[0]) {
			return joinWindows(dir, p[2:])
		}
		return p
	}
	if dir == "" {
		return p
	}
	if isWinSlash(p[0]) {
		if len(dir) >= 2 && dir[1] == ':' {
			return dir[:2] + p
		}
		return joinWindows(dir, strings.TrimLeft(p, `\/`))
	}
	return joinWindows(dir, p)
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

func joinWindows(dir, path string) string {
	dir = strings.TrimRight(dir, `\/`)
	return dir + `\` + path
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
