package gitcli

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/askpass"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// CloneOptions configures CloneRepoStaged.
type CloneOptions struct {
	Progress ProgressFunc
	AskPass  AskPassHandler
	Timeout  time.Duration
}

// InitRepo initializes a new Git repository at path (`git init <path>`).
func (c *GitClient) InitRepo(ctx context.Context, path string) error {
	clean := filepath.Clean(path)
	if _, err := os.Stat(filepath.Join(clean, ".git")); err == nil {
		return domain.NewProtocolErrorWith(
			errcodes.GitInitExists,
			fmt.Sprintf("this path is already a repository: %s", clean),
			domain.ErrorParam{Key: "path", Value: clean},
		)
	}
	if err := os.MkdirAll(clean, 0o755); err != nil {
		return domain.NewUnknownErrorWith(
			errcodes.GitInitFailed,
			fmt.Sprintf("could not initialize repository: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	spec := c.builder.Build(clean, false, false, "init")
	res, err := c.runner.Run(ctx, spec)
	if err != nil || res.ExitCode != 0 {
		return domain.NewUnknownErrorWith(
			errcodes.GitInitFailed,
			strings.TrimSpace(string(res.Stderr)),
			domain.ErrorParam{Key: "error", Value: strings.TrimSpace(string(res.Stderr))},
		)
	}
	return nil
}

// CloneRepoStaged clones remoteURL into a same-volume staging directory, then atomically renames to destDir.
func (c *GitClient) CloneRepoStaged(ctx context.Context, remoteURL, destDir string, opts CloneOptions) error {
	cleanDest := filepath.Clean(destDir)
	if info, err := os.Lstat(cleanDest); err == nil {
		if !info.IsDir() {
			return domain.NewProtocolError(
				errcodes.UsecaseCloneDestUnavailable,
				"clone destination is not a directory",
			)
		}
		entries, readErr := os.ReadDir(cleanDest)
		if readErr != nil {
			return domain.NewProtocolError(errcodes.UsecaseCloneDestUnavailable, readErr.Error()).WithCause(readErr)
		}
		if len(entries) > 0 {
			return domain.NewProtocolError(
				errcodes.UsecaseCloneDestNotEmpty,
				"clone destination directory is not empty",
			)
		}
	} else if !os.IsNotExist(err) {
		return domain.NewProtocolError(errcodes.UsecaseCloneDestUnavailable, err.Error()).WithCause(err)
	}

	parent := filepath.Dir(cleanDest)
	if err := os.MkdirAll(parent, 0o755); err != nil {
		return domain.NewProtocolError(errcodes.UsecaseCloneDestUnavailable, err.Error()).WithCause(err)
	}

	stagingDir, err := os.MkdirTemp(parent, ".gitwave-clone-*")
	if err != nil {
		return domain.NewProtocolError(errcodes.UsecaseCloneDestUnavailable, err.Error()).WithCause(err)
	}
	// Remove empty temp dir so `git clone` creates it cleanly, or clone directly into it.
	cleanupStaging := true
	defer func() {
		if cleanupStaging {
			_ = os.RemoveAll(stagingDir)
		}
	}()

	timeout := opts.Timeout
	if timeout <= 0 {
		timeout = defaultSyncTimeout
	}

	var extraEnv []string
	allowInteractive := false
	if opts.AskPass != nil {
		if exe, exeErr := os.Executable(); exeErr == nil {
			if b, bErr := askpass.StartBroker(ctx, func(bCtx context.Context, req askpass.Request) (string, error) {
				return opts.AskPass(bCtx, AskPassRequest{
					Prompt:   req.Prompt,
					IsSecret: req.IsSecret,
				})
			}); bErr == nil {
				extraEnv = b.Env(exe)
				allowInteractive = true
				defer func() { _ = b.Close() }() //nolint:contextcheck // Broker shutdown must complete after the caller is canceled.
			}
		}
	}

	spec := c.builder.Build(parent, false, allowInteractive, "clone", "--progress", "--", remoteURL, stagingDir)
	spec.Timeout = timeout
	if len(extraEnv) > 0 {
		spec.Env = oscommands.MergeEnv(spec.Env, extraEnv...)
	}

	var outBuf, errBuf bytes.Buffer
	pw := &progressStderrWriter{
		buf:      &errBuf,
		progress: opts.Progress,
	}
	code, runErr := c.runner.RunStream(ctx, spec, &outBuf, pw)
	pw.Flush()
	res := oscommands.Result{
		Stdout:   outBuf.Bytes(),
		Stderr:   errBuf.Bytes(),
		ExitCode: code,
	}
	if runErr != nil || res.ExitCode != 0 {
		return ClassifyGitError("clone", res, runErr)
	}

	// If an empty destDir already existed, remove it right before atomic rename.
	if info, statErr := os.Lstat(cleanDest); statErr == nil && info.IsDir() {
		if rmErr := os.Remove(cleanDest); rmErr != nil {
			return domain.NewProtocolError(errcodes.UsecaseCloneDestClearFailed, rmErr.Error()).WithCause(rmErr)
		}
	}
	if err := os.Rename(stagingDir, cleanDest); err != nil {
		return domain.NewProtocolError(errcodes.UsecaseCloneDestUnavailable, err.Error()).WithCause(err)
	}
	cleanupStaging = false
	return nil
}
