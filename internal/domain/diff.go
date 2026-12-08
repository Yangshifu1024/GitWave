package domain

import "encoding/json"

// DiffLineKind classifies a line inside a diff hunk.
type DiffLineKind string

const (
	DiffLineAdded   DiffLineKind = "added"
	DiffLineRemoved DiffLineKind = "removed"
	DiffLineContext DiffLineKind = "context"
)

// DiffLine represents a single line in a diff hunk.
type DiffLine struct {
	Kind      DiffLineKind `json:"kind"`
	Content   string       `json:"content"`
	OldLineNo *uint32      `json:"old_line_no"`
	NewLineNo *uint32      `json:"new_line_no"`
}

// DiffHunk represents one contiguous changed region in a file diff.
type DiffHunk struct {
	OldStart uint32     `json:"old_start"`
	OldLines uint32     `json:"old_lines"`
	NewStart uint32     `json:"new_start"`
	NewLines uint32     `json:"new_lines"`
	Lines    []DiffLine `json:"lines"`
}

// MarshalJSON ensures nil Lines serializes as [] rather than null.
func (h DiffHunk) MarshalJSON() ([]byte, error) {
	type alias DiffHunk
	aux := alias(h)
	if aux.Lines == nil {
		aux.Lines = []DiffLine{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null Lines becomes a non-nil empty slice.
func (h *DiffHunk) UnmarshalJSON(data []byte) error {
	type alias DiffHunk
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Lines == nil {
		aux.Lines = []DiffLine{}
	}
	*h = DiffHunk(aux)
	return nil
}

// FileDiff holds the full diff for one file between two revisions.
type FileDiff struct {
	Path      string     `json:"path"`
	OldSHA    *string    `json:"old_sha"`
	NewSHA    *string    `json:"new_sha"`
	Additions uint32     `json:"additions"`
	Deletions uint32     `json:"deletions"`
	Hunks     []DiffHunk `json:"hunks"`
	Staged    *bool      `json:"staged,omitempty"`
	Untracked *bool      `json:"untracked,omitempty"`
}

// MarshalJSON ensures nil Hunks serializes as [] rather than null.
func (d FileDiff) MarshalJSON() ([]byte, error) {
	type alias FileDiff
	aux := alias(d)
	if aux.Hunks == nil {
		aux.Hunks = []DiffHunk{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null Hunks becomes a non-nil empty slice.
func (d *FileDiff) UnmarshalJSON(data []byte) error {
	type alias FileDiff
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Hunks == nil {
		aux.Hunks = []DiffHunk{}
	}
	*d = FileDiff(aux)
	return nil
}
