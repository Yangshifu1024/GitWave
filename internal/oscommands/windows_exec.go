package oscommands

import (
	"bytes"
	"errors"
	"slices"
	"strings"
)

// errEnvNUL is returned when a Windows environment entry contains a NUL byte.
// The entry is skipped. The rest of the block is still built.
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
// CreateProcess resolves that name against the parent's directory, so a
// relative name is returned already joined with dir: the same path exists
// accepted. UNC and drive-absolute paths are not joined.
//
// When the name has an extension and that exact file exists, it is used.
// Otherwise each PATHEXT entry is tried in order. A non-empty PATHEXT list
// is not preceded by a bare-name probe. An extension outside PATHEXT still
// takes the exact-file check, and the search continues with PATHEXT when
// that file is missing.
func resolveWindowsExe(path, dir string, exts []string, exists func(string) bool) (string, bool) {
	if path == "" {
		return "", false
	}
	lookup := func(candidate string) string {
		if dir != "" && !windowsPathAbs(candidate) {
			return joinWindows(dir, candidate)
		}
		return candidate
	}
	if fileExt(path) != "" {
		exact := lookup(path)
		if exists(exact) {
			return exact, true
		}
	}
	for _, ext := range exts {
		resolved := lookup(path + ext)
		if exists(resolved) {
			return resolved, true
		}
	}
	return "", false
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

func windowsPathAbs(path string) bool {
	if path == "" {
		return false
	}
	if len(path) >= 2 && path[1] == ':' {
		return true
	}
	return path[0] == '\\' || path[0] == '/'
}

func joinWindows(dir, path string) string {
	dir = strings.TrimRight(dir, `\/`)
	return dir + `\` + path
}

// prepareWindowsEnv deduplicates a non-nil Windows environment and ensures
// SYSTEMROOT is present. A nil environment is not passed here: the caller
// inherits the parent instead. Keys are case-insensitive, the last occurrence
// wins, and the original order of the surviving entries is preserved. An entry
// that contains a NUL byte is skipped and reported. "=C:" and "=D:" stay
// distinct because a leading "=" is part of the key.
func prepareWindowsEnv(env []string, systemRoot string) ([]string, error) {
	deduped, err := dedupeWindowsEnv(env)
	return sortWindowsEnv(addWindowsSystemRoot(deduped, systemRoot)), err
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
