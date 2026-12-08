package domain

import "encoding/json"

// FileStatusKind classifies a working copy file change.
type FileStatusKind string

const (
	FileStatusKindModified  FileStatusKind = "modified"
	FileStatusKindAdded     FileStatusKind = "added"
	FileStatusKindDeleted   FileStatusKind = "deleted"
	FileStatusKindUntracked FileStatusKind = "untracked"
	FileStatusKindRenamed   FileStatusKind = "renamed"
	FileStatusKindCopied    FileStatusKind = "copied"
)

// FileChange represents one staged or unstaged path change in the working copy.
type FileChange struct {
	Path      string         `json:"path"`
	OldPath   *string        `json:"old_path,omitempty"`
	Kind      FileStatusKind `json:"kind"`
	Staged    bool           `json:"staged"`
	Additions uint32         `json:"additions"`
	Deletions uint32         `json:"deletions"`
}

// WorkingCopy snapshots the active repository's working tree and index.
type WorkingCopy struct {
	RepoID      string       `json:"repo_id"`
	Branch      string       `json:"branch"`
	Upstream    *string      `json:"upstream"`
	SHA         string       `json:"sha"`
	HeadMessage *string      `json:"head_message"`
	Ahead       uint32       `json:"ahead"`
	Behind      uint32       `json:"behind"`
	Files       []FileChange `json:"files"`
}

// MarshalJSON ensures nil Files serializes as [] rather than null.
func (w WorkingCopy) MarshalJSON() ([]byte, error) {
	type alias WorkingCopy
	aux := alias(w)
	if aux.Files == nil {
		aux.Files = []FileChange{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null Files decodes to a non-nil empty slice.
func (w *WorkingCopy) UnmarshalJSON(data []byte) error {
	type alias WorkingCopy
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Files == nil {
		aux.Files = []FileChange{}
	}
	*w = WorkingCopy(aux)
	return nil
}
