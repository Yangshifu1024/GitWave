package domain_test

import (
	"reflect"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestAdditionalParentCurvesOutAndContinuesThroughIntermediateRows(t *testing.T) {
	mk := func(sha string, lane uint32, parents ...string) domain.CommitSummary {
		return domain.CommitSummary{
			SHA:     sha,
			Lane:    lane,
			Parents: parents,
			Refs:    []domain.CommitRef{},
		}
	}
	commits := []domain.CommitSummary{
		mk("merge", 0, "main", "topic"),
		mk("main", 0, "base"),
		mk("topic", 1, "base"),
		mk("base", 0),
	}
	art := domain.Route(commits)
	if !reflect.DeepEqual(art[0].Outgoing, []uint32{1}) {
		t.Fatalf("art[0].Outgoing = %v, want [1]", art[0].Outgoing)
	}
	if !reflect.DeepEqual(art[1].Through, []uint32{1}) {
		t.Fatalf("art[1].Through = %v, want [1]", art[1].Through)
	}
	if !reflect.DeepEqual(art[2].Incoming, []uint32{1}) {
		t.Fatalf("art[2].Incoming = %v, want [1]", art[2].Incoming)
	}
	if !reflect.DeepEqual(art[3].Incoming, []uint32{0, 1}) {
		t.Fatalf("art[3].Incoming = %v, want [0 1]", art[3].Incoming)
	}
	single := domain.Route(commits[:1])
	if !reflect.DeepEqual(single, []domain.RowArt{{}}) {
		t.Fatalf("single = %+v, want [{}]", single)
	}
}

func TestHistoryGraphClosesParentsAcrossPages(t *testing.T) {
	var graph domain.HistoryGraph
	graph.Append([]domain.CommitSummary{{SHA: "merge", Parents: []string{"first", "second"}}, {SHA: "first", Parents: []string{"base"}, MessageSummary: "fixup! abc"}})
	merge, _ := graph.Find("merge")
	first, _ := graph.Find("first")
	graph.Append([]domain.CommitSummary{{SHA: "second", Lane: 1, Parents: []string{"base"}}, {SHA: "base"}})
	if merge != graph.Rows[0] || first != graph.Rows[1] || !reflect.DeepEqual(merge.Art.Outgoing, []uint32{1}) || !reflect.DeepEqual(first.Art.Through, []uint32{1}) {
		t.Fatalf("older rows lost cross-page edges: %+v %+v", merge.Art, first.Art)
	}
	if graph.MaxLane != 1 || graph.Fixups != 1 || !reflect.DeepEqual(graph.Rows[3].Art.Incoming, []uint32{0, 1}) {
		t.Fatalf("wrong counters or parent routes: %d %d %+v", graph.MaxLane, graph.Fixups, graph.Rows[3].Art)
	}
}
