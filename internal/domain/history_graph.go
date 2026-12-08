package domain

import "slices"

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

// Route computes lane routing art for a page of commits, matching Rust's route() 1:1.
func Route(commits []CommitSummary) []RowArt {
	rows := make(map[string]int, len(commits))
	for i, c := range commits {
		rows[c.SHA] = i
	}
	art := make([]RowArt, len(commits))
	for i, child := range commits {
		k := 0
		for _, pSHA := range child.Parents {
			p, ok := rows[pSHA]
			if !ok {
				continue
			}
			target := commits[p].Lane
			travel := child.Lane
			if k > 0 {
				travel = target
			}
			if p > i {
				for r := i + 1; r < p; r++ {
					art[r].Through = appendUniqueLane(art[r].Through, travel)
				}
			}
			art[p].Incoming = appendUniqueLane(art[p].Incoming, travel)
			if k > 0 {
				art[i].Outgoing = appendUniqueLane(art[i].Outgoing, target)
			}
			k++
		}
	}
	return art
}
