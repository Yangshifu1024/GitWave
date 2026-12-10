package app

import (
	"context"
	"encoding/json"
	"sync"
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

// autoRefreshRun is one Start lifetime. The loop goroutine only touches this
// value, so an older run cannot cancel or clear a newer one.
type autoRefreshRun struct {
	ctx        context.Context
	cancel     context.CancelFunc
	done       chan struct{}
	mu         sync.Mutex
	tickCancel context.CancelFunc
}

// AutoRefreshScheduler periodically fetches active workspace remotes in non-interactive mode.
type AutoRefreshScheduler struct {
	app     *AppContext
	mu      sync.Mutex
	current *autoRefreshRun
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
	s.Stop()

	ctx, cancel := context.WithCancel(context.Background())
	run := &autoRefreshRun{
		ctx:    ctx,
		cancel: cancel,
		done:   make(chan struct{}),
	}
	s.mu.Lock()
	s.current = run
	s.mu.Unlock()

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
				run.mu.Lock()
				if run.ctx.Err() != nil {
					run.mu.Unlock()
					tickCancel()
					return
				}
				run.tickCancel = tickCancel
				run.mu.Unlock()

				summary, err := s.app.FetchWorkspaceRepos(tickCtx, wsID)

				run.mu.Lock()
				finishTick := run.tickCancel
				run.tickCancel = nil
				run.mu.Unlock()
				if finishTick != nil {
					finishTick()
				}
				if err == nil && onSummary != nil {
					onSummary(summary)
				}
			}
		}
	}()
}

// Stop detaches the current run, cancels it, and waits only for that run to exit.
func (s *AutoRefreshScheduler) Stop() {
	s.mu.Lock()
	run := s.current
	s.current = nil
	s.mu.Unlock()
	if run == nil {
		return
	}
	run.cancel()
	<-run.done
}
