package app

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"sync"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
	"github.com/Yangshifu1024/GitWave/internal/infra/exttools"
	"github.com/Yangshifu1024/GitWave/internal/infra/keychain"
	"github.com/Yangshifu1024/GitWave/internal/infra/proxy"
	"github.com/Yangshifu1024/GitWave/internal/infra/ssh"
	"github.com/Yangshifu1024/GitWave/internal/infra/sysmon"
	"github.com/Yangshifu1024/GitWave/internal/infra/watcher"
	"github.com/Yangshifu1024/GitWave/internal/storage"
)

// AppContext is the dependency container wiring persistence, Git CLI, and infrastructure services.
type AppContext struct {
	Workspaces storage.WorkspaceRepository
	Settings   storage.AppSettingsRepository
	Git        *gitcli.GitClient
	AI         *ai.Client
	Secrets    keychain.Store
	Proxy      *proxy.Manager
	SSH        *ssh.Manager
	ExtTools   *exttools.Registry
	Watcher    *watcher.RepoWatcher
	Sysmon     *sysmon.Sampler
	Logger     *slog.Logger

	logCloser   io.Closer
	stateDir    string
	aiPreviews  *PreviewStore
	syncCancels *SyncCancelRegistry
	closeOnce   sync.Once
}

// Options configures AppContext construction.
type Options struct {
	Workspaces storage.WorkspaceRepository
	Settings   storage.AppSettingsRepository
	Git        *gitcli.GitClient
	AI         *ai.Client
	Secrets    keychain.Store
	Proxy      *proxy.Manager
	SSH        *ssh.Manager
	ExtTools   *exttools.Registry
	Watcher    *watcher.RepoWatcher
	Sysmon     *sysmon.Sampler
	Logger     *slog.Logger
	LogCloser  io.Closer
	StateDir   string
}

// NewAppContext initializes an AppContext with sensible defaults for omitted infrastructure components.
func NewAppContext(opts Options) (*AppContext, error) {
	proxyMgr := opts.Proxy
	if proxyMgr == nil {
		proxyMgr = proxy.NewManager()
	}

	gitCli := opts.Git
	if gitCli == nil {
		var err error
		gitCli, err = gitcli.NewClient(gitcli.ClientOptions{
			ProxyFunc: proxyMgr.GitProxyConfig,
		})
		if err != nil {
			return nil, err
		}
	}

	aiCli := opts.AI
	if aiCli == nil {
		aiCli = ai.NewClient(proxyMgr)
	}
	secrets := opts.Secrets
	if secrets == nil {
		secrets = keychain.NewSystemStore()
	}
	sshMgr := opts.SSH
	if sshMgr == nil {
		sshMgr = ssh.NewManager(nil)
	}
	ext := opts.ExtTools
	if ext == nil {
		ext = exttools.NewRegistry()
	}
	rw := opts.Watcher
	if rw == nil {
		rw = watcher.NewRepoWatcher(0)
	}
	sm := opts.Sysmon
	if sm == nil {
		sm = sysmon.NewSampler()
	}
	logger := opts.Logger
	if logger == nil {
		logger = slog.Default()
	}

	ctx := &AppContext{
		Workspaces:  opts.Workspaces,
		Settings:    opts.Settings,
		Git:         gitCli,
		AI:          aiCli,
		Secrets:     secrets,
		Proxy:       proxyMgr,
		SSH:         sshMgr,
		ExtTools:    ext,
		Watcher:     rw,
		Sysmon:      sm,
		Logger:      logger,
		logCloser:   opts.LogCloser,
		stateDir:    opts.StateDir,
		aiPreviews:  newPreviewStore(),
		syncCancels: newSyncCancelRegistry(),
	}

	// Hydrate persisted proxy settings if already stored.
	if ctx.Settings != nil {
		if _, err := ctx.LoadProxySettings(context.Background()); err != nil {
			ctx.Logger.Warn("failed to load persisted proxy settings", "error", err)
		}
	}
	return ctx, nil
}

// Close cleanly shuts down watchers, sampling, persistent Git pools, and log writers.
func (a *AppContext) Close() error {
	var firstErr error
	a.closeOnce.Do(func() {
		a.syncCancels.CancelAll()
		if a.Sysmon != nil {
			a.Sysmon.Stop()
		}
		if a.Watcher != nil {
			if err := a.Watcher.Close(); err != nil && firstErr == nil {
				firstErr = err
			}
		}
		if a.Git != nil {
			if err := a.Git.Close(); err != nil && firstErr == nil {
				firstErr = err
			}
		}
		if a.logCloser != nil {
			if err := a.logCloser.Close(); err != nil && firstErr == nil {
				firstErr = err
			}
		}
	})
	return firstErr
}

func (a *AppContext) resolveRepo(ctx context.Context, workspaceID, repoID string) (*domain.Workspace, domain.RepoRef, error) {
	ws, err := a.Workspaces.Get(ctx, workspaceID)
	if err != nil {
		return nil, domain.RepoRef{}, err
	}
	if ws == nil {
		return nil, domain.RepoRef{}, domain.NewProtocolErrorWith(
			errcodes.UsecaseWorkspaceNotFound,
			fmt.Sprintf("workspace not found: %s", workspaceID),
			domain.ErrorParam{Key: "id", Value: workspaceID},
		)
	}
	for _, r := range ws.Repos {
		if r.ID == repoID {
			return ws, r, nil
		}
	}
	return nil, domain.RepoRef{}, domain.NewProtocolErrorWith(
		errcodes.UsecaseRepoNotFound,
		fmt.Sprintf("repo not found: %s", repoID),
		domain.ErrorParam{Key: "repo_id", Value: repoID},
	)
}

func (a *AppContext) resolveActiveRepo(ctx context.Context, workspaceID string) (*domain.Workspace, domain.RepoRef, error) {
	ws, err := a.Workspaces.Get(ctx, workspaceID)
	if err != nil {
		return nil, domain.RepoRef{}, err
	}
	if ws == nil {
		return nil, domain.RepoRef{}, domain.NewProtocolErrorWith(
			errcodes.UsecaseWorkspaceNotFound,
			fmt.Sprintf("workspace not found: %s", workspaceID),
			domain.ErrorParam{Key: "id", Value: workspaceID},
		)
	}
	if ws.LastActiveRepoID == nil || *ws.LastActiveRepoID == "" {
		return nil, domain.RepoRef{}, domain.NewProtocolError(
			errcodes.UsecaseNoActiveRepo,
			"no active repository in workspace",
		)
	}
	for _, r := range ws.Repos {
		if r.ID == *ws.LastActiveRepoID {
			return ws, r, nil
		}
	}
	return nil, domain.RepoRef{}, domain.NewProtocolError(
		errcodes.UsecaseRepoNotFound,
		"active repository does not exist in workspace",
	)
}

// DataDir returns the active application data/state directory.
func (a *AppContext) DataDir() (string, error) {
	if a != nil && a.stateDir != "" {
		return a.stateDir, nil
	}
	return storage.StateDir()
}

// VerifyGitVersion ensures the system git executable is installed and meets MinGitVersion.
func (a *AppContext) VerifyGitVersion(ctx context.Context) (gitcli.GitVersion, error) {
	if a == nil || a.Git == nil {
		return gitcli.GitVersion{}, nil
	}
	return a.Git.VerifyGitVersion(ctx)
}

func effectiveWorkspaceSettings(ws *domain.Workspace, repo domain.RepoRef) domain.WorkspaceSettings {
	out := ws.Settings
	if repo.SettingsOverride == nil {
		return out
	}
	ov := repo.SettingsOverride
	if ov.AIProvider != nil {
		out.AIProvider = ov.AIProvider
	}
	if ov.AIModel != nil {
		out.AIModel = ov.AIModel
	}
	if ov.AIBaseURL != nil {
		out.AIBaseURL = ov.AIBaseURL
	}
	if ov.AIOffline {
		out.AIOffline = true
	}
	if len(ov.AIFailover) > 0 {
		out.AIFailover = ov.AIFailover
	}
	if ov.CommitConvention != nil {
		out.CommitConvention = ov.CommitConvention
	}
	if ov.ThemeOverride != nil {
		out.ThemeOverride = ov.ThemeOverride
	}
	if ov.KeyBindingProfile != nil {
		out.KeyBindingProfile = ov.KeyBindingProfile
	}
	return out
}

// SyncCancelRegistry tracks cancel functions for active Fetch/Pull/Push operations per (workspaceID, repoID).
type SyncCancelRegistry struct {
	mu      sync.Mutex
	cancels map[string]context.CancelFunc
}

func newSyncCancelRegistry() *SyncCancelRegistry {
	return &SyncCancelRegistry{cancels: make(map[string]context.CancelFunc)}
}

func syncKey(workspaceID, repoID string) string {
	return workspaceID + "\x00" + repoID
}

func (r *SyncCancelRegistry) Register(workspaceID, repoID string, parent context.Context) (context.Context, func()) {
	if parent == nil {
		parent = context.Background()
	}
	ctx, cancel := context.WithCancel(parent)
	key := syncKey(workspaceID, repoID)

	r.mu.Lock()
	if prev, ok := r.cancels[key]; ok {
		prev()
	}
	r.cancels[key] = cancel
	r.mu.Unlock()

	cleanup := func() {
		cancel()
		r.mu.Lock()
		delete(r.cancels, key)
		r.mu.Unlock()
	}
	return ctx, cleanup
}

// Cancel cancels an in-flight sync operation for (workspaceID, repoID).
func (r *SyncCancelRegistry) Cancel(workspaceID, repoID string) bool {
	r.mu.Lock()
	cancel, ok := r.cancels[syncKey(workspaceID, repoID)]
	r.mu.Unlock()
	if ok {
		cancel()
	}
	return ok
}

// CancelAll cancels every registered active sync operation.
func (r *SyncCancelRegistry) CancelAll() {
	r.mu.Lock()
	list := make([]context.CancelFunc, 0, len(r.cancels))
	for k, fn := range r.cancels {
		list = append(list, fn)
		delete(r.cancels, k)
	}
	r.mu.Unlock()
	for _, fn := range list {
		fn()
	}
}
