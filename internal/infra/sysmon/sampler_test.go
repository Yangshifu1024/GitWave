package sysmon

import "testing"

func TestSamplerSampleReturnsValidMetrics(t *testing.T) {
	s := NewSampler()
	first := s.Sample()
	second := s.Sample()

	if first.MemoryBytes == 0 || second.MemoryBytes == 0 {
		t.Fatalf("expected non-zero MemoryBytes, got first=%d second=%d", first.MemoryBytes, second.MemoryBytes)
	}
	if first.Goroutines <= 0 || second.Goroutines <= 0 {
		t.Fatalf("expected positive Goroutines, got first=%d second=%d", first.Goroutines, second.Goroutines)
	}
	if first.CPUPercent < 0 || second.CPUPercent < 0 {
		t.Fatalf("expected non-negative CPUPercent, got first=%v second=%v", first.CPUPercent, second.CPUPercent)
	}
}
