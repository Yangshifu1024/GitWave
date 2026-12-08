package sysmon

import (
	"runtime"
	"sync"
	"time"
)

// Snapshot captures process CPU percentage, memory bytes, and goroutine count.
type Snapshot struct {
	CPUPercent  float64
	MemoryBytes uint64
	Goroutines  int
	SampledAt   time.Time
}

// Sampler periodically samples process resource usage with zero overhead when stopped.
type Sampler struct {
	mu       sync.Mutex
	prevWall time.Time
	prevCPU  time.Duration
	stopCh   chan struct{}
	wg       sync.WaitGroup
	running  bool
}

// NewSampler creates an idle Sampler.
func NewSampler() *Sampler {
	return &Sampler{}
}

// Sample takes an immediate CPU/memory snapshot for the current process.
func (s *Sampler) Sample() Snapshot {
	now := time.Now()
	var mem runtime.MemStats
	runtime.ReadMemStats(&mem)
	cpuTime, hasCPU := processCPUTime()

	s.mu.Lock()
	var cpuPct float64
	if hasCPU && !s.prevWall.IsZero() {
		wallDelta := now.Sub(s.prevWall)
		if wallDelta > 0 && cpuTime >= s.prevCPU {
			cpuPct = (cpuTime - s.prevCPU).Seconds() / wallDelta.Seconds() * 100.0
		}
	}
	if hasCPU {
		s.prevWall = now
		s.prevCPU = cpuTime
	}
	s.mu.Unlock()

	return Snapshot{
		CPUPercent:  cpuPct,
		MemoryBytes: mem.Sys,
		Goroutines:  runtime.NumGoroutine(),
		SampledAt:   now,
	}
}

// Start begins periodic sampling every interval, invoking onSample until Stop is called.
func (s *Sampler) Start(interval time.Duration, onSample func(Snapshot)) {
	if interval <= 0 {
		interval = 2 * time.Second
	}
	s.mu.Lock()
	if s.running {
		s.mu.Unlock()
		return
	}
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
				snap := s.Sample()
				if onSample != nil {
					onSample(snap)
				}
			}
		}
	}()
}

// Stop halts background sampling cleanly.
func (s *Sampler) Stop() {
	s.mu.Lock()
	if !s.running {
		s.mu.Unlock()
		return
	}
	s.running = false
	close(s.stopCh)
	s.mu.Unlock()
	s.wg.Wait()
}
