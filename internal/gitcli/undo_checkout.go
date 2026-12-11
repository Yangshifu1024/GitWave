package gitcli

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"path/filepath"

	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// restoreInterruptedCheckout repairs the files already written by a failed
// read-tree. It uses an isolated index for comparisons, leaving the user's
// index untouched. A path is eligible only while it still matches the
// attempted checkout, so unrelated and newly edited files survive recovery.
func (c *GitClient) restoreInterruptedCheckout(ctx context.Context, path, original, attempted string) error {
	dir, err := os.MkdirTemp("", "gitwave-undo-index-")
	if err != nil {
		return err
	}
	defer func() { _ = os.RemoveAll(dir) }()
	index := "GIT_INDEX_FILE=" + filepath.Join(dir, "index")
	run := func(input *bytes.Reader, args ...string) (oscommands.Result, error) {
		spec := c.builder.Build(path, false, false, args...)
		spec.Env = oscommands.MergeEnv(spec.Env, index)
		if input != nil {
			spec.Stdin = input
		}
		return c.runner.Run(ctx, spec)
	}
	res, err := run(nil, "read-tree", attempted)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("read-tree", res, err)
	}
	res, err = run(nil, "diff-tree", "--no-commit-id", "--name-status", "--no-renames", "-r", "-z", original, attempted)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("diff-tree", res, err)
	}
	fields := bytes.Split(res.Stdout, []byte{0})
	var restore bytes.Buffer
	for i := 0; i+1 < len(fields); i += 2 {
		name := string(fields[i+1])
		if name == "" {
			return fmt.Errorf("empty path in undo recovery")
		}
		if string(fields[i]) == "D" {
			// An existing path could be newly created local data.
			if _, err := os.Lstat(filepath.Join(path, filepath.FromSlash(name))); !os.IsNotExist(err) {
				continue
			}
		} else {
			match, err := run(nil, "diff", "--quiet", "--no-ext-diff", attempted, "--", literalPathspec(name))
			if err != nil || match.ExitCode > 1 {
				return ClassifyGitError("diff", match, err)
			}
			if match.ExitCode != 0 {
				continue
			}
		}
		restore.WriteString(literalPathspec(name))
		restore.WriteByte(0)
	}
	if restore.Len() == 0 {
		return nil
	}
	res, err = run(bytes.NewReader(restore.Bytes()), "restore", "--worktree", "--source="+original, "--pathspec-from-file=-", "--pathspec-file-nul")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("restore", res, err)
	}
	return nil
}
