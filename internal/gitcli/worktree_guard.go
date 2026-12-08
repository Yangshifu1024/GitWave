package gitcli

import (
	"fmt"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// RejectEscapingSyntax ensures a repository-relative path cannot escape the worktree.
func RejectEscapingSyntax(path string) error {
	if path == "" ||
		strings.ContainsRune(path, '\x00') ||
		strings.HasPrefix(path, "/") ||
		strings.HasPrefix(path, `\`) ||
		filepath.IsAbs(path) {
		return pathEscapesErr(path)
	}

	// Split across both '/' and '\' regardless of host OS.
	for _, seg := range strings.FieldsFunc(path, func(r rune) bool { return r == '/' || r == '\\' }) {
		if seg == ".." {
			return pathEscapesErr(path)
		}
	}

	// Reject Windows drive-relative syntax like "C:evil" or "c:foo".
	if len(path) >= 2 && isASCIIAlpha(path[0]) && path[1] == ':' {
		return pathEscapesErr(path)
	}
	return nil
}

// EnsurePathInWorkdir validates relPath syntax and verifies joined path stays within workdir.
func EnsurePathInWorkdir(workdir, relPath string) error {
	if err := RejectEscapingSyntax(relPath); err != nil {
		return err
	}
	cleanWorkdir := filepath.Clean(workdir)
	joined := filepath.Clean(filepath.Join(cleanWorkdir, filepath.FromSlash(relPath)))
	rel, err := filepath.Rel(cleanWorkdir, joined)
	if err != nil || rel == "." || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) {
		return pathEscapesErr(relPath)
	}
	return nil
}

func isASCIIAlpha(b byte) bool {
	return (b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z')
}

func pathEscapesErr(path string) error {
	return domain.NewProtocolErrorWith(
		errcodes.GitPathEscapesWorktree,
		fmt.Sprintf("path escapes worktree: %s", path),
		domain.ErrorParam{Key: "path", Value: path},
	)
}
