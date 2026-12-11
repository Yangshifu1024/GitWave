package gitcli

import (
	"context"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/batch"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// ProgressFunc reports streaming progress updates during long-running operations.
type ProgressFunc func(phase string, percent int, raw string)

// AskPassRequest describes an interactive credential or passphrase prompt from git/ssh.
type AskPassRequest struct {
	Prompt     string
	IsSecret   bool
	RemoteName string
}

// AskPassHandler resolves interactive credential prompts via UI callbacks.
type AskPassHandler func(ctx context.Context, req AskPassRequest) (string, error)

// ClientOptions configures a GitClient instance.
type ClientOptions struct {
	GitBinary          string
	Runner             oscommands.CmdRunner
	ProxyFunc          func() oscommands.ProxyConfig
	CatFileIdleTimeout time.Duration
}

// GitClient is the unified facade for executing Git CLI commands safely across repositories.
type GitClient struct {
	gitBinary    string
	runner       oscommands.CmdRunner
	customRunner bool
	builder      oscommands.GitCmdBuilder
	locker       *RepoLocker
	catFile      *batch.CatFilePool

	dirCacheMu sync.RWMutex
	commonDirs map[string]string
}

// NewClient constructs a GitClient. Call VerifyGitVersion on startup to enforce git >= 2.32.0.
func NewClient(opts ClientOptions) (*GitClient, error) {
	gitBin := opts.GitBinary
	if gitBin == "" && opts.Runner == nil {
		if resolved, err := ResolveGitBinary(""); err == nil {
			gitBin = resolved
		} else {
			gitBin = "git"
		}
	} else if gitBin == "" {
		gitBin = "git"
	}

	runner := opts.Runner
	customRunner := opts.Runner != nil
	if runner == nil {
		runner = oscommands.NewExecRunner()
	}

	builder := oscommands.GitCmdBuilder{
		GitBinary: gitBin,
		ProxyFunc: opts.ProxyFunc,
	}

	return &GitClient{
		gitBinary:    gitBin,
		runner:       runner,
		customRunner: customRunner,
		builder:      builder,
		locker:       NewRepoLocker(),
		catFile:      batch.NewCatFilePool(gitBin, opts.CatFileIdleTimeout),
		commonDirs:   make(map[string]string),
	}, nil
}

// Close releases persistent background pools held by GitClient.
func (c *GitClient) Close() error {
	if c.catFile != nil {
		return c.catFile.Close()
	}
	return nil
}

// Runner returns the underlying command runner.
func (c *GitClient) Runner() oscommands.CmdRunner { return c.runner }

// Builder returns the GitCmdBuilder used by this client.
func (c *GitClient) Builder() oscommands.GitCmdBuilder { return c.builder }

// Locker returns the repository-scoped read/write locker.
func (c *GitClient) Locker() *RepoLocker { return c.locker }

// CatFile returns the persistent cat-file batch pool.
func (c *GitClient) CatFile() *batch.CatFilePool { return c.catFile }

// VerifyGitVersion validates that git is present and >= 2.32.0.
func (c *GitClient) VerifyGitVersion(ctx context.Context) (GitVersion, error) {
	if c.customRunner {
		return CheckGitVersion(ctx, c.runner, c.gitBinary)
	}
	return CheckGitVersion(ctx, c.runner, "")
}

// CommonGitDir resolves the canonical common .git directory path for lock keying and worktree grouping.
func (c *GitClient) CommonGitDir(ctx context.Context, repoPath string) (string, error) {
	clean := filepath.Clean(repoPath)
	c.dirCacheMu.RLock()
	cached, ok := c.commonDirs[clean]
	c.dirCacheMu.RUnlock()
	if ok {
		return cached, nil
	}

	spec := c.builder.Build(clean, true, false, "rev-parse", "--path-format=absolute", "--git-common-dir")
	res, err := c.runner.Run(ctx, spec)
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("rev-parse", res, err)
	}
	dir := strings.TrimSpace(string(res.Stdout))
	if dir == "" {
		return "", domain.NewProtocolErrorWith(errcodes.GitNotARepo, "not a git repository", domain.ErrorParam{Key: "path", Value: repoPath})
	}
	if !filepath.IsAbs(dir) {
		dir = filepath.Join(clean, dir)
	}
	dir = filepath.Clean(dir)
	if eval, evalErr := filepath.EvalSymlinks(dir); evalErr == nil {
		dir = eval
	}

	c.dirCacheMu.Lock()
	c.commonDirs[clean] = dir
	c.dirCacheMu.Unlock()
	return dir, nil
}

// GitDir resolves the repository's `.git` directory (per-worktree for linked worktrees).
func (c *GitClient) GitDir(ctx context.Context, repoPath string) (string, error) {
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "--path-format=absolute", "--git-dir")
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("rev-parse", res, err)
	}
	dir := strings.TrimSpace(string(res.Stdout))
	if !filepath.IsAbs(dir) {
		dir = filepath.Join(repoPath, dir)
	}
	return filepath.Clean(dir), nil
}

// Workdir resolves the repository working tree root, returning GitBareRepo for bare repositories.
func (c *GitClient) Workdir(ctx context.Context, repoPath string) (string, error) {
	bare, err := c.IsBare(ctx, repoPath)
	if err != nil {
		return "", err
	}
	if bare {
		return "", domain.NewProtocolError(errcodes.GitBareRepo, "bare repository has no worktree")
	}
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "--show-toplevel")
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("rev-parse", res, err)
	}
	dir := strings.TrimSpace(string(res.Stdout))
	if dir == "" {
		return "", domain.NewProtocolError(errcodes.GitBareRepo, "bare repository has no worktree")
	}
	return filepath.Clean(dir), nil
}

// IsBare reports whether repoPath is a bare Git repository.
func (c *GitClient) IsBare(ctx context.Context, repoPath string) (bool, error) {
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "--is-bare-repository")
	if err != nil || res.ExitCode != 0 {
		return false, ClassifyGitError("rev-parse", res, err)
	}
	return strings.TrimSpace(string(res.Stdout)) == "true", nil
}

func (c *GitClient) lockKey(ctx context.Context, repoPath string) string {
	clean := filepath.Clean(repoPath)
	c.dirCacheMu.RLock()
	cached, ok := c.commonDirs[clean]
	c.dirCacheMu.RUnlock()
	if ok {
		return cached
	}

	if !c.customRunner {
		// Fast-path standard repos without spawning a process.
		dotGit := filepath.Join(clean, ".git")
		if info, err := os.Stat(dotGit); err == nil && info.IsDir() {
			if eval, err := filepath.EvalSymlinks(dotGit); err == nil {
				dotGit = eval
			}
			c.dirCacheMu.Lock()
			c.commonDirs[clean] = dotGit
			c.dirCacheMu.Unlock()
			return dotGit
		}
		if dir, err := c.CommonGitDir(ctx, clean); err == nil {
			return dir
		}
	}
	return clean
}

// RunRead executes a read-only Git command under RepoLocker's read lock and concurrency semaphore.
func (c *GitClient) RunRead(ctx context.Context, repoPath string, args ...string) (oscommands.Result, error) {
	key := c.lockKey(ctx, repoPath)
	var res oscommands.Result
	err := c.locker.WithReadLock(ctx, key, func() error {
		spec := c.builder.Build(repoPath, true, false, args...)
		var runErr error
		res, runErr = c.runner.Run(ctx, spec)
		return runErr
	})
	return res, err
}

// RunWrite executes a mutating Git command under RepoLocker's exclusive write lock with index.lock retries.
func (c *GitClient) RunWrite(ctx context.Context, repoPath string, args ...string) (oscommands.Result, error) {
	return c.RunWriteWithStdin(ctx, repoPath, nil, args...)
}

// RunWriteWithStdin executes a mutating Git command with stdin under write lock and index.lock retries.
func (c *GitClient) RunWriteWithStdin(ctx context.Context, repoPath string, stdin io.Reader, args ...string) (oscommands.Result, error) {
	return c.runCheckedWrite(ctx, repoPath, stdin, nil, args...)
}

// runCheckedWrite validates a reviewed target after acquiring the repository lock,
// including on each index-lock retry. check must use the runner directly.
func (c *GitClient) runCheckedWrite(ctx context.Context, repoPath string, stdin io.Reader, check func() error, args ...string) (oscommands.Result, error) {
	key := c.lockKey(ctx, repoPath)
	var res oscommands.Result
	err := c.locker.WithWriteLock(ctx, key, func() error {
		// Only buffer/retry stdin automatically if stdin is nil or seekable, or on first try.
		return RetryIndexLock(ctx, func() error {
			if check != nil {
				if err := check(); err != nil {
					return err
				}
			}
			if seeker, ok := stdin.(io.Seeker); ok {
				_, _ = seeker.Seek(0, io.SeekStart)
			}
			spec := c.builder.Build(repoPath, false, false, args...)
			spec.Stdin = stdin
			var runErr error
			res, runErr = c.runner.Run(ctx, spec)
			if runErr == nil && res.ExitCode != 0 && IsIndexLockError(string(res.Stderr)) {
				return domain.NewProtocolError(errcodes.GitIndexLocked, strings.TrimSpace(string(res.Stderr)))
			}
			return runErr
		})
	})
	return res, err
}
