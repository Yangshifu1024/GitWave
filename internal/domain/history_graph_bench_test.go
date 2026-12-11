package domain_test

import (
	"fmt"
	"strconv"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

// Compare appending one page at different depths on a linear history.
func BenchmarkAppendHistoryPage(b *testing.B) {
	for _, depth := range []int{10_000, 100_000, 1_000_000} {
		b.Run(strconv.Itoa(depth), func(b *testing.B) {
			b.StopTimer()
			commits := make([]domain.CommitSummary, depth+250)
			for i := range commits {
				commits[i] = domain.CommitSummary{SHA: fmt.Sprint(i), Parents: []string{fmt.Sprint(i + 1)}}
			}
			b.ReportAllocs()
			for range b.N {
				var graph domain.HistoryGraph
				graph.Append(commits[:depth])
				b.StartTimer()
				graph.Append(commits[depth:])
				b.StopTimer()
			}
		})
	}
}
