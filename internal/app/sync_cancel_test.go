package app

import (
	"context"
	"errors"
	"fmt"
	"io"
	"sync"
	"sync/atomic"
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

func TestSyncCancelRegistryCanceledParentDoesNotEvict(t *testing.T) {
	reg := newSyncCancelRegistry()
	live, cleanupLive := reg.Register("ws", "repo", context.Background())
	defer cleanupLive()

	parent, cancelParent := context.WithCancel(context.Background())
	cancelParent()
	rejected, cleanupRejected := reg.Register("ws", "repo", parent)
	cleanupRejected()

	if live.Err() != nil {
		t.Fatal("canceled registration cancelled the live foreground operation")
	}
	if rejected.Err() == nil {
		t.Fatal("expected an already-canceled context")
	}
	if !reg.Cancel("ws", "repo") {
		t.Fatal("Cancel did not find the live foreground operation")
	}
	if live.Err() == nil {
		t.Fatal("Cancel did not cancel the live foreground operation")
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

func TestSyncCancelRegistryBackgroundCannotPreempt(t *testing.T) {
	reg := newSyncCancelRegistry()
	manual, cleanupManual := reg.Register("ws", "repo", context.Background())
	t.Cleanup(cleanupManual)
	rejected, cleanupRejected, ok := reg.TryRegister("ws", "repo", context.Background())
	cleanupRejected()
	if ok || rejected.Err() == nil || manual.Err() != nil {
		t.Fatal("a background registration must leave the current manual operation untouched")
	}

	cleanupManual()
	background, cleanupBackground, ok := reg.TryRegister("ws", "repo", context.Background())
	t.Cleanup(cleanupBackground)
	if !ok || background.Err() != nil {
		t.Fatal("an idle repository must allow a background operation")
	}
	manual, cleanupManual = reg.Register("ws", "repo", context.Background())
	t.Cleanup(cleanupManual)
	if manual.Err() != nil || background.Err() == nil {
		t.Fatal("a new manual operation must preempt background work")
	}
}

func TestAppCloseClosesSyncCancelRegistry(t *testing.T) {
	appCtx := newAppWithRunner(t, newBlockingFetchRunner())
	running, cleanup, ok := appCtx.syncCancels.TryRegister("ws", "repo", context.Background())
	t.Cleanup(cleanup)
	if !ok {
		t.Fatal("the live app did not accept a background registration")
	}
	if err := appCtx.Close(); err != nil {
		t.Fatal(err)
	}
	if running.Err() == nil {
		t.Fatal("Close did not cancel the operation")
	}
	background, cleanupBackground, ok := appCtx.syncCancels.TryRegister("ws", "other", context.Background())
	cleanupBackground()
	manual, cleanupManual := appCtx.syncCancels.Register("ws", "other", context.Background())
	cleanupManual()
	if ok || background.Err() == nil || manual.Err() == nil || appCtx.CancelSync("ws", "other") {
		t.Fatal("Close left the registry open to new operations")
	}
}

func TestFetchWorkspaceReposSkipsAnInFlightManualFetch(t *testing.T) {
	runner := newBlockingFetchRunner()
	appCtx := newAppWithRunner(t, runner)
	ws, repoID := seedActiveRepo(t, appCtx)
	manual, cancelManual := context.WithCancel(context.Background())
	finished := make(chan error, 1)
	go func() {
		finished <- appCtx.Fetch(manual, ws.ID, repoID, gitcli.FetchOptions{Remote: "origin"})
	}()
	t.Cleanup(func() {
		cancelManual()
		select {
		case err := <-finished:
			if !errors.Is(err, context.Canceled) {
				t.Errorf("manual fetch returned %v, want context.Canceled", err)
			}
		case <-time.After(5 * time.Second):
			t.Error("manual fetch did not exit")
		}
	})
	waitForFetch(t, runner)
	manualFetch := runner.fetchContext()
	batch, cancelBatch := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancelBatch()
	summary, err := appCtx.FetchWorkspaceRepos(batch, ws.ID)
	if err != nil || summary != (domain.WorkspaceFetchSummary{}) {
		t.Fatalf("busy repository was not skipped: %+v, %v", summary, err)
	}
	if manualFetch.Err() != nil || runner.remoteCount() != 0 || runner.streamCount() != 1 {
		t.Fatal("background refresh touched the manually syncing repository")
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
	parent, cancelParent := context.WithCancel(context.Background())
	done := make(chan fetchResult, 1)
	finished := make(chan struct{})
	go func() {
		defer close(finished)
		summary, err := appCtx.FetchWorkspaceRepos(parent, ws.ID)
		done <- fetchResult{summary: summary, err: err}
	}()
	t.Cleanup(func() {
		cancelParent()
		select {
		case <-finished:
		case <-time.After(5 * time.Second):
			t.Errorf("fetch goroutine leaked after cancel")
		}
	})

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

func TestFetchWorkspaceReposRegistersBeforeListingRemotes(t *testing.T) {
	runner := newBlockingFetchRunner()
	runner.blockRemotes = true
	appCtx := newAppWithRunner(t, runner)
	ws, repoID := seedActiveRepo(t, appCtx)
	parent, cancelParent := context.WithCancel(context.Background())
	defer cancelParent()
	done := make(chan error, 1)
	go func() {
		summary, err := appCtx.FetchWorkspaceRepos(parent, ws.ID)
		if err == nil && summary != (domain.WorkspaceFetchSummary{}) {
			err = fmt.Errorf("canceled remote enumeration counted as a fetch: %+v", summary)
		}
		done <- err
	}()
	select {
	case <-runner.remoteStarted:
	case <-time.After(2 * time.Second):
		t.Fatal("remote enumeration did not start")
	}
	if !appCtx.CancelSync(ws.ID, repoID) {
		t.Fatal("CancelSync could not reach the remote enumeration")
	}
	select {
	case err := <-done:
		if err != nil || runner.streamCount() != 0 {
			t.Fatalf("canceled remote enumeration proceeded to fetch: %v", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("remote enumeration did not stop after CancelSync")
	}
}

func TestFetchWorkspaceReposStopsTheBatchWhenTheParentIsCanceled(t *testing.T) {
	runner := newBlockingFetchRunner()
	appCtx := newAppWithRunner(t, runner)
	ws, _ := seedActiveRepo(t, appCtx)
	if err := appCtx.Workspaces.AddRepo(context.Background(), domain.RepoRef{
		ID: "repo-2", WorkspaceID: ws.ID, Path: t.TempDir(), Status: domain.RepoStatusActive,
	}); err != nil {
		t.Fatal(err)
	}
	parent, cancelParent := context.WithCancel(context.Background())
	defer cancelParent()
	done := make(chan error, 1)
	go func() {
		summary, err := appCtx.FetchWorkspaceRepos(parent, ws.ID)
		if summary != (domain.WorkspaceFetchSummary{Total: 1, Failed: 1}) {
			err = fmt.Errorf("unexpected partial summary: %+v (%w)", summary, err)
		}
		done <- err
	}()
	waitForFetch(t, runner)
	cancelParent()
	select {
	case err := <-done:
		if !errors.Is(err, context.Canceled) {
			t.Fatalf("FetchWorkspaceRepos returned %v, want context.Canceled", err)
		}
		if runner.remoteCount() != 1 || runner.streamCount() != 1 {
			t.Fatal("canceled batch ran commands for another repository")
		}
	case <-time.After(2 * time.Second):
		t.Fatal("the canceled batch did not return")
	}
}

func TestAutoRefreshStopCancelsInFlightFetch(t *testing.T) {
	runner := newBlockingFetchRunner()
	appCtx := newAppWithRunner(t, runner)
	ws, _ := seedActiveRepo(t, appCtx)

	sched := NewAutoRefreshScheduler(appCtx)
	var summaries atomic.Int32
	sched.Start(20*time.Millisecond, func() string { return ws.ID }, func(domain.WorkspaceFetchSummary) {
		summaries.Add(1)
	})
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
	if summaries.Load() != 0 {
		t.Fatal("Stop published a summary for the canceled fetch")
	}
}

func TestAutoRefreshRestartDoesNotCancelNextRun(t *testing.T) {
	runner := newBlockingFetchRunner()
	appCtx := newAppWithRunner(t, runner)
	ws, _ := seedActiveRepo(t, appCtx)

	entered := make(chan struct{})
	releaseCh := make(chan struct{})
	var releaseOnce sync.Once
	release := func() { releaseOnce.Do(func() { close(releaseCh) }) }
	var calls atomic.Int32
	provider := func() string {
		if calls.Add(1) == 1 {
			close(entered)
			<-releaseCh
		}
		return ws.ID
	}

	sched := NewAutoRefreshScheduler(appCtx)
	t.Cleanup(func() {
		release()
		sched.Stop()
	})
	sched.Start(10*time.Millisecond, provider, nil)
	select {
	case <-entered:
	case <-time.After(2 * time.Second):
		t.Fatal("first workspace provider was not called")
	}

	sched.mu.Lock()
	first := sched.current
	sched.mu.Unlock()
	if first == nil {
		t.Fatal("scheduler did not install a run")
	}

	start2Done := make(chan struct{})
	go func() {
		sched.Start(10*time.Millisecond, provider, nil)
		close(start2Done)
	}()
	waitUntil(t, func() bool { return first.ctx.Err() != nil }, "second Start to cancel the blocked run")
	select {
	case <-start2Done:
		t.Fatal("second Start finished while the first provider was blocked")
	default:
	}

	release()
	select {
	case <-start2Done:
	case <-time.After(2 * time.Second):
		t.Fatal("second Start did not finish after the first provider returned")
	}

	waitForFetch(t, runner)
	fetchCtx := runner.fetchContext()
	if fetchCtx.Err() != nil {
		t.Fatal("the finished run cancelled the next fetch")
	}
	deadline, ok := fetchCtx.Deadline()
	if !ok {
		t.Fatal("next fetch lost the per-tick timeout")
	}
	remaining := time.Until(deadline)
	if remaining < 90*time.Second || remaining > 2*time.Minute+5*time.Second {
		t.Fatalf("per-tick timeout = %s, want about 2 minutes", remaining)
	}

	stopped := time.Now()
	sched.Stop()
	if elapsed := time.Since(stopped); elapsed > 2*time.Second {
		t.Fatalf("Stop waited %s for the in-flight fetch", elapsed)
	}
	if fetchCtx.Err() == nil {
		t.Fatal("Stop did not cancel the second fetch")
	}
}

func TestAutoRefreshStopBlocksConcurrentStart(t *testing.T) {
	runner := newBlockingFetchRunner()
	appCtx := newAppWithRunner(t, runner)
	ws, _ := seedActiveRepo(t, appCtx)

	entered := make(chan struct{})
	releaseCh := make(chan struct{})
	var releaseOnce sync.Once
	release := func() { releaseOnce.Do(func() { close(releaseCh) }) }
	var calls atomic.Int32
	provider := func() string {
		if calls.Add(1) == 1 {
			close(entered)
			<-releaseCh
		}
		return ws.ID
	}

	sched := NewAutoRefreshScheduler(appCtx)
	var noHook func()
	t.Cleanup(func() {
		release()
		sched.onStopWait.Store(noHook)
		sched.Stop()
	})
	sched.Start(10*time.Millisecond, provider, nil)
	select {
	case <-entered:
	case <-time.After(2 * time.Second):
		t.Fatal("first provider was not called")
	}

	waiting := make(chan struct{})
	sched.onStopWait.Store(func() { close(waiting) })

	stopDone := make(chan struct{})
	go func() {
		sched.Stop()
		close(stopDone)
	}()
	select {
	case <-waiting:
	case <-time.After(2 * time.Second):
		t.Fatal("Stop did not reach its wait")
	}

	startDone := make(chan struct{})
	go func() {
		sched.Start(10*time.Millisecond, provider, nil)
		close(startDone)
	}()
	select {
	case <-startDone:
		t.Fatal("Start returned while the provider was still blocked")
	case <-time.After(100 * time.Millisecond):
	}

	release()
	select {
	case <-stopDone:
	case <-time.After(2 * time.Second):
		t.Fatal("Stop did not return after the provider was released")
	}
	select {
	case <-startDone:
	case <-time.After(2 * time.Second):
		t.Fatal("Start did not return after the provider was released")
	}
	sched.onStopWait.Store(noHook)

	sched.Stop()
	started := runner.streamCount()
	time.Sleep(100 * time.Millisecond)
	if got := runner.streamCount(); got != started {
		t.Fatalf("a stranded run started a fetch: before=%d after=%d", started, got)
	}
}

type blockingFetchRunner struct {
	mu            sync.Mutex
	started       chan struct{}
	once          sync.Once
	fetchCtx      context.Context
	spec          oscommands.CmdSpec
	streamCalls   int
	remoteCalls   int
	blockRemotes  bool
	remoteStarted chan struct{}
	remoteOnce    sync.Once
}

func newBlockingFetchRunner() *blockingFetchRunner {
	return &blockingFetchRunner{started: make(chan struct{}), remoteStarted: make(chan struct{})}
}

func (r *blockingFetchRunner) Run(ctx context.Context, spec oscommands.CmdSpec) (oscommands.Result, error) {
	if ctx.Err() != nil {
		return oscommands.Result{ExitCode: -1}, ctx.Err()
	}
	if cmdHasArg(spec, "remote") {
		r.mu.Lock()
		r.remoteCalls++
		r.mu.Unlock()
		r.remoteOnce.Do(func() { close(r.remoteStarted) })
		if r.blockRemotes {
			<-ctx.Done()
			return oscommands.Result{ExitCode: -1}, ctx.Err()
		}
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
	r.streamCalls++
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

func (r *blockingFetchRunner) streamCount() int {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.streamCalls
}

func (r *blockingFetchRunner) remoteCount() int {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.remoteCalls
}

func waitForFetch(t *testing.T, runner *blockingFetchRunner) {
	t.Helper()
	select {
	case <-runner.started:
	case <-time.After(2 * time.Second):
		t.Fatal("fetch did not start")
	}
}

func waitUntil(t *testing.T, cond func() bool, what string) {
	t.Helper()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if cond() {
			return
		}
		time.Sleep(2 * time.Millisecond)
	}
	t.Fatalf("timed out waiting for %s", what)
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
