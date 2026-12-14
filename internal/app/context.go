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
	extTools   *exttools.Registry
	watcher    *watcher.RepoWatcher
	sysmon     *sysmon.Sampler
	Logger     *slog.Logger

	lifetime       context.Context
	cancel         context.CancelFunc
	undoLifecycle  undoLifecycle
	undoLocks      *gitcli.RepoLocker
	undoObserverMu sync.RWMutex
	undoObserver   func(string, RefChange)
	logCloser      io.Closer
	stateDir       string
	aiPreviews     *PreviewStore
	syncCancels    *SyncCancelRegistry
	closeOnce      sync.Once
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

	lifetime, cancel := context.WithCancel(context.Background())
	ctx := &AppContext{
		lifetime: lifetime, cancel: cancel,
		undoLocks:   gitcli.NewRepoLocker(),
		Workspaces:  opts.Workspaces,
		Settings:    opts.Settings,
		Git:         gitCli,
		AI:          aiCli,
		Secrets:     secrets,
		Proxy:       proxyMgr,
		SSH:         sshMgr,
		extTools:    ext,
		watcher:     rw,
		sysmon:      sm,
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

// Lifetime is canceled before Close starts tearing down application services.
func (a *AppContext) Lifetime() context.Context {
	if a == nil || a.lifetime == nil {
		return context.Background()
	}
	return a.lifetime
}

// Close cleanly shuts down watchers, sampling, persistent Git pools, and log writers.
func (a *AppContext) Close() error {
	var firstErr error
	a.closeOnce.Do(func() {
		if a.cancel != nil {
			a.cancel()
		}
		a.stopUndoMutations()
		a.syncCancels.Close()
		if a.sysmon != nil {
			a.sysmon.Stop()
		}
		if a.watcher != nil {
			if err := a.watcher.Close(); err != nil && firstErr == nil {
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

// syncRegistration is one in-flight cancel registration.
// id is monotonic and owned by the registry so cleanup can tell its own
// entry from a newer one. Cancel functions are not comparable.
type syncRegistration struct {
	id     uint64
	cancel context.CancelFunc
}

// SyncCancelRegistry tracks cancel functions for active Fetch/Pull/Push,
// background fetch operations, and tracked remote mutations per (workspaceID, repoID).
type SyncCancelRegistry struct {
	mu      sync.Mutex
	nextID  uint64
	cancels map[string]syncRegistration
	shared  map[string]map[uint64]context.CancelFunc
	closed  bool
}

func newSyncCancelRegistry() *SyncCancelRegistry {
	return &SyncCancelRegistry{
		cancels: make(map[string]syncRegistration),
		shared:  make(map[string]map[uint64]context.CancelFunc),
	}
}

func syncKey(workspaceID, repoID string) string {
	return workspaceID + "\x00" + repoID
}

func (r *SyncCancelRegistry) Register(workspaceID, repoID string, parent context.Context) (context.Context, func()) {
	ctx, cleanup, _ := r.register(workspaceID, repoID, parent, true)
	return ctx, cleanup
}

// TryRegister registers a background operation only if the repository is idle.
// A rejected operation receives a canceled context and harmless cleanup.
func (r *SyncCancelRegistry) TryRegister(workspaceID, repoID string, parent context.Context) (context.Context, func(), bool) {
	return r.register(workspaceID, repoID, parent, false)
}

// Track registers a non-preemptive operation so CancelAll/Close cancels it and
// TryRegister skips the busy repository, without preempting or being preempted by
// primary sync operations.
func (r *SyncCancelRegistry) Track(workspaceID, repoID string, parent context.Context) (context.Context, func()) {
	if parent == nil {
		parent = context.Background()
	}
	ctx, cancel := context.WithCancel(parent)
	key := syncKey(workspaceID, repoID)

	r.mu.Lock()
	if r.closed || parent.Err() != nil {
		r.mu.Unlock()
		cancel()
		return ctx, cancel
	}
	if r.shared == nil {
		r.shared = make(map[string]map[uint64]context.CancelFunc)
	}
	entries := r.shared[key]
	if entries == nil {
		entries = make(map[uint64]context.CancelFunc)
		r.shared[key] = entries
	}
	r.nextID++
	id := r.nextID
	entries[id] = cancel
	r.mu.Unlock()

	cleanup := func() {
		cancel()
		r.mu.Lock()
		if cur := r.shared[key]; cur != nil {
			delete(cur, id)
			if len(cur) == 0 {
				delete(r.shared, key)
			}
		}
		r.mu.Unlock()
	}
	return ctx, cleanup
}

func (r *SyncCancelRegistry) register(workspaceID, repoID string, parent context.Context, preempt bool) (context.Context, func(), bool) {
	if parent == nil {
		parent = context.Background()
	}
	ctx, cancel := context.WithCancel(parent)
	key := syncKey(workspaceID, repoID)

	r.mu.Lock()
	// Decide under the same lock that would evict. An already-canceled parent
	// must not publish a dead child or cancel the live registration.
	prev, hasPrimary := r.cancels[key]
	hasShared := len(r.shared[key]) > 0
	if r.closed || parent.Err() != nil || (!preempt && (hasPrimary || hasShared)) {
		r.mu.Unlock()
		cancel()
		return ctx, cancel, false
	}
	r.nextID++
	id := r.nextID
	r.cancels[key] = syncRegistration{id: id, cancel: cancel}
	r.mu.Unlock()
	if hasPrimary {
		prev.cancel()
	}

	cleanup := func() {
		cancel()
		r.mu.Lock()
		if cur, ok := r.cancels[key]; ok && cur.id == id {
			delete(r.cancels, key)
		}
		r.mu.Unlock()
	}
	return ctx, cleanup, true
}

// Cancel cancels an in-flight sync operation for (workspaceID, repoID).
func (r *SyncCancelRegistry) Cancel(workspaceID, repoID string) bool {
	r.mu.Lock()
	entry, ok := r.cancels[syncKey(workspaceID, repoID)]
	r.mu.Unlock()
	if ok {
		entry.cancel()
	}
	return ok
}

// CancelAll cancels every registered active sync operation.
func (r *SyncCancelRegistry) CancelAll() {
	r.cancelAll(false)
}

// Close stops accepting new registrations and cancels every active operation.
func (r *SyncCancelRegistry) Close() {
	r.cancelAll(true)
}

func (r *SyncCancelRegistry) cancelAll(closeRegistry bool) {
	r.mu.Lock()
	r.closed = r.closed || closeRegistry
	list := make([]context.CancelFunc, 0, len(r.cancels))
	for k, entry := range r.cancels {
		list = append(list, entry.cancel)
		delete(r.cancels, k)
	}
	for k, entries := range r.shared {
		for _, fn := range entries {
			list = append(list, fn)
		}
		delete(r.shared, k)
	}
	r.mu.Unlock()
	for _, fn := range list {
		fn()
	}
}
