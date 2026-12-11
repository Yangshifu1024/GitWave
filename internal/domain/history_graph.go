package domain

import (
	"slices"
	"strings"
)

// RowArt captures the lane lines passing through, arriving at, or branching out of a commit row.
type RowArt struct {
	Through  []uint32
	Incoming []uint32
	Outgoing []uint32
}

func appendUniqueLane(lanes []uint32, lane uint32) []uint32 {
	if slices.Contains(lanes, lane) {
		return lanes
	}
	return append(lanes, lane)
}

// HistoryRow holds a stable row in a topologically ordered commit graph.
type HistoryRow struct {
	CommitSummary
	Index int
	Art   RowArt
}

type pendingEdge struct {
	child      *HistoryRow
	additional bool
}

// HistoryGraph appends pages in topological order. An unresolved parent keeps
// its child edge until the page containing that parent arrives.
type HistoryGraph struct {
	Rows    []*HistoryRow
	bySHA   map[string]*HistoryRow
	pending map[string][]pendingEdge
	MaxLane int
	Fixups  int
}

func (g *HistoryGraph) Find(sha string) (*HistoryRow, bool) {
	row, ok := g.bySHA[sha]
	return row, ok
}

func (g *HistoryGraph) Append(commits []CommitSummary) {
	if g.bySHA == nil {
		g.bySHA = make(map[string]*HistoryRow, len(commits))
		g.pending = make(map[string][]pendingEdge)
	}
	page := make([]HistoryRow, len(commits))
	g.Rows = slices.Grow(g.Rows, len(page))
	for i, c := range commits {
		row := &page[i]
		row.CommitSummary, row.Index = c, len(g.Rows)
		g.Rows = append(g.Rows, row)
		g.bySHA[c.SHA] = row
		g.MaxLane = max(g.MaxLane, int(c.Lane))
		subject := strings.TrimSpace(c.MessageSummary)
		if strings.HasPrefix(subject, "fixup! ") || strings.HasPrefix(subject, "squash! ") {
			g.Fixups++
		}
		for _, edge := range g.pending[c.SHA] {
			g.connect(edge, row)
		}
		delete(g.pending, c.SHA)
		for j, parent := range c.Parents {
			edge := pendingEdge{row, j > 0}
			if known, ok := g.bySHA[parent]; ok {
				g.connect(edge, known)
			} else {
				g.pending[parent] = append(g.pending[parent], edge)
			}
		}
	}
}

func (g *HistoryGraph) connect(edge pendingEdge, parent *HistoryRow) {
	lane := edge.child.Lane
	if edge.additional {
		lane = parent.Lane
		edge.child.Art.Outgoing = appendUniqueLane(edge.child.Art.Outgoing, lane)
	}
	for i := edge.child.Index + 1; i < parent.Index; i++ {
		row := g.Rows[i]
		row.Art.Through = appendUniqueLane(row.Art.Through, lane)
	}
	parent.Art.Incoming = appendUniqueLane(parent.Art.Incoming, lane)
}

// Route returns the complete lane art for a topologically ordered history.
func Route(commits []CommitSummary) []RowArt {
	var graph HistoryGraph
	graph.Append(commits)
	art := make([]RowArt, len(commits))
	for i, row := range graph.Rows {
		art[i] = row.Art
	}
	return art
}
