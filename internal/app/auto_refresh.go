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

// AutoRefreshScheduler periodically fetches active workspace remotes in non-interactive mode.
type AutoRefreshScheduler struct {
	app        *AppContext
	mu         sync.Mutex
	stopCh     chan struct{}
	wg         sync.WaitGroup
	running    bool
	tickCancel context.CancelFunc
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

	s.mu.Lock()
	s.running = true
	stopCh := make(chan struct{})
	s.stopCh = stopCh
	s.wg.Add(1)
	s.mu.Unlock()

	go func() {
		defer s.wg.Done()
		ticker := time.NewTicker(interval)
		defer ticker.Stop()
		for {
			select {
			case <-stopCh:
				return
			case <-ticker.C:
				wsID := ""
				if workspaceIDProvider != nil {
					wsID = workspaceIDProvider()
				}
				if wsID == "" {
					continue
				}
				ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
				s.mu.Lock()
				if !s.running {
					s.mu.Unlock()
					cancel()
					return
				}
				s.tickCancel = cancel
				s.mu.Unlock()

				summary, err := s.app.FetchWorkspaceRepos(ctx, wsID)

				s.mu.Lock()
				s.tickCancel = nil
				s.mu.Unlock()
				cancel()
				if err == nil && onSummary != nil {
					onSummary(summary)
				}
			}
		}
	}()
}

// Stop cancels an in-flight background fetch, then waits for the goroutine to exit.
func (s *AutoRefreshScheduler) Stop() {
	s.mu.Lock()
	if !s.running {
		s.mu.Unlock()
		return
	}
	s.running = false
	close(s.stopCh)
	cancel := s.tickCancel
	s.tickCancel = nil
	s.mu.Unlock()
	if cancel != nil {
		cancel()
	}
	s.wg.Wait()
}
