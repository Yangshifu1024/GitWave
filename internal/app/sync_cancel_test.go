package app

import (
	"context"
	"fmt"
	"io"
	"sync"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/keychain"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
	"github.com/Yangshifu1024/GitWave/internal/storage"
)

func TestSyncCancelRegistryCleanupKeepsNewerRegistration(t *testing.T) {
	reg := newSyncCancelRegistry()
	ctxA, cleanupA := reg.Register("ws", "repo", context.Background())
	ctxB, cleanupB := reg.Register("ws", "repo", context.Background())
	defer cleanupB()

	if ctxA.Err() == nil {
		t.Fatal("replacing a registration must cancel the previous operation")
	}
	if ctxB.Err() != nil {
		t.Fatal("the replacement operation was cancelled before its own cleanup")
	}

	cleanupA()
	if ctxB.Err() != nil {
		t.Fatal("the older cleanup cancelled the newer operation")
	}
	if !reg.Cancel("ws", "repo") {
		t.Fatal("Cancel reported nothing registered after the older cleanup")
	}
	if ctxB.Err() == nil {
		t.Fatal("Cancel did not cancel the newer operation")
	}
}

func TestSyncCancelRegistryParentCancelVisible(t *testing.T) {
	parent, cancelParent := context.WithCancel(context.Background())
	cancelParent()

	ctx, cleanup := newSyncCancelRegistry().Register("ws", "repo", parent)
	defer cleanup()
	if ctx.Err() == nil {
		t.Fatal("cancelled parent context was not visible on the registered context")
	}
}

func TestSyncCancelRegistryCancelAll(t *testing.T) {
	reg := newSyncCancelRegistry()
	ctxA, cleanupA := reg.Register("ws", "a", context.Background())
	ctxB, cleanupB := reg.Register("ws", "b", context.Background())
	defer cleanupA()
	defer cleanupB()

	reg.CancelAll()
	if ctxA.Err() == nil || ctxB.Err() == nil {
		t.Fatal("CancelAll left an operation running")
	}
	if reg.Cancel("ws", "a") || reg.Cancel("ws", "b") {
		t.Fatal("CancelAll left a registration in place")
	}
}

func TestFetchWorkspaceReposRegistersCancelableFetch(t *testing.T) {
	runner := newBlockingFetchRunner()
	appCtx := newAppWithRunner(t, runner)
	ws, repoID := seedActiveRepo(t, appCtx)

	type fetchResult struct {
		summary domain.WorkspaceFetchSummary
		err     error
	}
	done := make(chan fetchResult, 1)
	go func() {
		summary, err := appCtx.FetchWorkspaceRepos(context.Background(), ws.ID)
		done <- fetchResult{summary: summary, err: err}
	}()

	waitForFetch(t, runner)

	spec := runner.fetchSpec()
	if !envHas(spec.Env, "GCM_INTERACTIVE=never") {
		t.Fatalf("background fetch was interactive: %v", spec.Env)
	}
	if !appCtx.CancelSync(ws.ID, repoID) {
		t.Fatal("CancelSync did not see the in-flight background fetch")
	}

	select {
	case result := <-done:
		if result.err != nil {
			t.Fatalf("FetchWorkspaceRepos: %v", result.err)
		}
		if result.summary.Total != 1 || result.summary.Failed != 1 || result.summary.Succeeded != 0 {
			t.Fatalf("FetchWorkspaceRepos summary = %+v", result.summary)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("cancelled background fetch did not return")
	}
	if appCtx.CancelSync(ws.ID, repoID) {
		t.Fatal("finished fetch stayed registered")
	}
}

func TestAutoRefreshStopCancelsInFlightFetch(t *testing.T) {
	runner := newBlockingFetchRunner()
	appCtx := newAppWithRunner(t, runner)
	ws, _ := seedActiveRepo(t, appCtx)

	sched := NewAutoRefreshScheduler(appCtx)
	sched.Start(20*time.Millisecond, func() string { return ws.ID }, nil)
	t.Cleanup(sched.Stop)

	waitForFetch(t, runner)

	fetchCtx := runner.fetchContext()
	deadline, ok := fetchCtx.Deadline()
	if !ok {
		t.Fatal("in-flight fetch lost the per-tick timeout")
	}
	remaining := time.Until(deadline)
	if remaining < 90*time.Second || remaining > 2*time.Minute+5*time.Second {
		t.Fatalf("per-tick timeout = %s, want about 2 minutes", remaining)
	}

	stopped := time.Now()
	sched.Stop()
	if elapsed := time.Since(stopped); elapsed > 3*time.Second {
		t.Fatalf("Stop waited %s for the in-flight fetch", elapsed)
	}
	if fetchCtx.Err() == nil {
		t.Fatal("Stop did not cancel the in-flight fetch context")
	}
}

type blockingFetchRunner struct {
	mu       sync.Mutex
	started  chan struct{}
	once     sync.Once
	fetchCtx context.Context
	spec     oscommands.CmdSpec
}

func newBlockingFetchRunner() *blockingFetchRunner {
	return &blockingFetchRunner{started: make(chan struct{})}
}

func (r *blockingFetchRunner) Run(ctx context.Context, spec oscommands.CmdSpec) (oscommands.Result, error) {
	if ctx.Err() != nil {
		return oscommands.Result{ExitCode: -1}, ctx.Err()
	}
	if cmdHasArg(spec, "remote") {
		return oscommands.Result{Stdout: []byte("origin\n")}, nil
	}
	return oscommands.Result{ExitCode: 1}, fmt.Errorf("unexpected command: %v", spec.Args)
}

func (r *blockingFetchRunner) RunStream(ctx context.Context, spec oscommands.CmdSpec, stdout, stderr io.Writer) (int, error) {
	if !cmdHasArg(spec, "fetch") {
		res, err := r.Run(ctx, spec)
		if err == nil && stdout != nil && len(res.Stdout) > 0 {
			_, _ = stdout.Write(res.Stdout)
		}
		return res.ExitCode, err
	}
	r.mu.Lock()
	r.fetchCtx = ctx
	r.spec = spec
	r.mu.Unlock()
	r.once.Do(func() { close(r.started) })
	<-ctx.Done()
	return -1, ctx.Err()
}

func (r *blockingFetchRunner) fetchContext() context.Context {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.fetchCtx
}

func (r *blockingFetchRunner) fetchSpec() oscommands.CmdSpec {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.spec
}

func waitForFetch(t *testing.T, runner *blockingFetchRunner) {
	t.Helper()
	select {
	case <-runner.started:
	case <-time.After(5 * time.Second):
		t.Fatal("fetch did not start")
	}
}

func newAppWithRunner(t *testing.T, runner oscommands.CmdRunner) *AppContext {
	t.Helper()
	db, err := storage.OpenInMemory()
	if err != nil {
		t.Fatalf("OpenInMemory: %v", err)
	}
	gitCli, err := gitcli.NewClient(gitcli.ClientOptions{Runner: runner})
	if err != nil {
		_ = db.Close()
		t.Fatalf("NewClient: %v", err)
	}
	appCtx, err := NewAppContext(Options{
		Workspaces: storage.NewSQLiteWorkspaceRepo(db),
		Settings:   storage.NewSQLiteAppSettingsRepo(db),
		Git:        gitCli,
		Secrets:    keychain.NewMemoryStore(),
	})
	if err != nil {
		_ = db.Close()
		t.Fatalf("NewAppContext: %v", err)
	}
	t.Cleanup(func() {
		_ = appCtx.Close()
		_ = db.Close()
	})
	return appCtx
}

func seedActiveRepo(t *testing.T, appCtx *AppContext) (domain.Workspace, string) {
	t.Helper()
	ws, err := appCtx.CreateWorkspace(context.Background(), "Sync WS")
	if err != nil {
		t.Fatalf("CreateWorkspace: %v", err)
	}
	const repoID = "repo-1"
	err = appCtx.Workspaces.AddRepo(context.Background(), domain.RepoRef{
		ID:          repoID,
		WorkspaceID: ws.ID,
		Path:        t.TempDir(),
		Status:      domain.RepoStatusActive,
		AddedAt:     time.Now().Unix(),
	})
	if err != nil {
		t.Fatalf("AddRepo: %v", err)
	}
	return ws, repoID
}

func cmdHasArg(spec oscommands.CmdSpec, want string) bool {
	for _, arg := range spec.Args {
		if arg == want {
			return true
		}
	}
	return false
}

func envHas(env []string, entry string) bool {
	for _, item := range env {
		if item == entry {
			return true
		}
	}
	return false
}
