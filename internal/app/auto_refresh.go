package app

import (
	"context"
	"encoding/json"
	"sync"
	"sync/atomic"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

const autoRefreshSettingsKey = "auto_refresh"

// AutoRefreshConfig configures periodic background fetches across the active workspace.
type AutoRefreshConfig struct {
	Enabled         bool `json:"enabled"`
	IntervalSeconds int  `json:"interval_seconds"`
}

// GetAutoRefreshConfig reads the persisted auto-refresh schedule.
func (a *AppContext) GetAutoRefreshConfig(ctx context.Context) (AutoRefreshConfig, error) {
	cfg := AutoRefreshConfig{Enabled: false, IntervalSeconds: 300}
	if a.Settings == nil {
		return cfg, nil
	}
	raw, ok, err := a.Settings.Get(ctx, autoRefreshSettingsKey)
	if err != nil || !ok {
		return cfg, err
	}
	_ = json.Unmarshal([]byte(raw), &cfg)
	if cfg.IntervalSeconds <= 0 {
		cfg.IntervalSeconds = 300
	}
	return cfg, nil
}

// SaveAutoRefreshConfig persists auto-refresh settings.
func (a *AppContext) SaveAutoRefreshConfig(ctx context.Context, cfg AutoRefreshConfig) error {
	return a.SavePreference(ctx, autoRefreshSettingsKey, cfg)
}

// autoRefreshRun is one Start lifetime. The loop goroutine reads this value
// and must not acquire the scheduler mutex, or Stop would deadlock.
type autoRefreshRun struct {
	ctx    context.Context
	cancel context.CancelFunc
	done   chan struct{}
}

// AutoRefreshScheduler periodically fetches active workspace remotes in non-interactive mode.
type AutoRefreshScheduler struct {
	app     *AppContext
	mu      sync.Mutex
	current *autoRefreshRun
	// onStopWait is a nil-by-default test hook invoked after Stop cancels the
	// current run and before it waits for that run to exit. func().
	onStopWait atomic.Value
}

// NewAutoRefreshScheduler creates a scheduler bound to app.
func NewAutoRefreshScheduler(app *AppContext) *AutoRefreshScheduler {
	return &AutoRefreshScheduler{app: app}
}

// Start begins periodic background fetches for workspaceIDProvider() every interval.
func (s *AutoRefreshScheduler) Start(
	interval time.Duration,
	workspaceIDProvider func() string,
	onSummary func(domain.WorkspaceFetchSummary),
) {
	if interval <= 0 {
		interval = 5 * time.Minute
	}

	ctx, cancel := context.WithCancel(context.Background())
	run := &autoRefreshRun{
		ctx:    ctx,
		cancel: cancel,
		done:   make(chan struct{}),
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	s.stopLocked()
	s.current = run

	go func() {
		defer close(run.done)
		ticker := time.NewTicker(interval)
		defer ticker.Stop()
		for {
			select {
			case <-run.ctx.Done():
				return
			case <-ticker.C:
				if run.ctx.Err() != nil {
					return
				}
				wsID := ""
				if workspaceIDProvider != nil {
					wsID = workspaceIDProvider()
				}
				if run.ctx.Err() != nil {
					return
				}
				if wsID == "" {
					continue
				}
				tickCtx, tickCancel := context.WithTimeout(run.ctx, 2*time.Minute)
				summary, err := s.app.FetchWorkspaceRepos(tickCtx, wsID)
				complete := err == nil && tickCtx.Err() == nil
				tickCancel()
				if complete && run.ctx.Err() == nil && onSummary != nil {
					onSummary(summary)
				}
			}
		}
	}()
}

// Stop cancels the current run and waits for that goroutine to exit.
// The scheduler mutex stays held until the wait finishes, so a concurrent
// Start or Stop cannot install another run in between.
func (s *AutoRefreshScheduler) Stop() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.stopLocked()
}

func (s *AutoRefreshScheduler) stopLocked() {
	run := s.current
	if run == nil {
		return
	}
	s.current = nil
	run.cancel()
	if hook, _ := s.onStopWait.Load().(func()); hook != nil {
		hook()
	}
	<-run.done
}
