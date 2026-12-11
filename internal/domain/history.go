package domain

import (
	"encoding/json"
	"strings"
)

// FileStatus represents a file's status relative to its parent commit.
type FileStatus string

const (
	FileStatusAdded     FileStatus = "added"
	FileStatusModified  FileStatus = "modified"
	FileStatusDeleted   FileStatus = "deleted"
	FileStatusRenamed   FileStatus = "renamed"
	FileStatusCopied    FileStatus = "copied"
	FileStatusUntracked FileStatus = "untracked"
)

// FileSummary describes one file changed in a commit.
type FileSummary struct {
	Path            string     `json:"path"`
	OldPath         *string    `json:"old_path"`
	OldPathIsLossy  bool       `json:"old_path_is_lossy,omitempty"`
	Kind            FileStatus `json:"kind"`
	Additions       uint32     `json:"additions"`
	Deletions       uint32     `json:"deletions"`
	LineCountsKnown bool       `json:"line_counts_known"`
}

// LineCounts returns (additions, deletions, true) when line counts were computed or non-zero.
func (f FileSummary) LineCounts() (uint32, uint32, bool) {
	if f.LineCountsKnown || f.Additions > 0 || f.Deletions > 0 {
		return f.Additions, f.Deletions, true
	}
	return 0, 0, false
}

// FirstTreeFilePath returns the first leaf file path in directory-first alphabetical tree order,
// matching the Changed Files directory tree where subdirectories appear before files at each level.
func FirstTreeFilePath(files []FileSummary) string {
	best := ""
	for _, f := range files {
		if f.Path == "" {
			continue
		}
		if best == "" || compareTreeFilePath(f.Path, best) < 0 {
			best = f.Path
		}
	}
	return best
}

func compareTreeFilePath(a, b string) int {
	for {
		segA, restA, hasSlashA := strings.Cut(a, "/")
		segB, restB, hasSlashB := strings.Cut(b, "/")
		if hasSlashA != hasSlashB {
			if hasSlashA {
				return -1
			}
			return 1
		}
		if segA != segB {
			return strings.Compare(segA, segB)
		}
		if !hasSlashA {
			return 0
		}
		a, b = restA, restB
	}
}

// CommitRefKind distinguishes local branches, remote branches, and tags.
type CommitRefKind string

const (
	CommitRefLocalBranch  CommitRefKind = "local_branch"
	CommitRefRemoteBranch CommitRefKind = "remote_branch"
	CommitRefTag          CommitRefKind = "tag"
)

// CommitRef decorates a commit tip in the History graph.
type CommitRef struct {
	Name string        `json:"name"`
	Kind CommitRefKind `json:"kind"`
}

// CommitSummary is a lightweight commit entry used to render the commit graph.
type CommitSummary struct {
	SHA            string      `json:"sha"`
	Author         string      `json:"author"`
	AuthorEmail    string      `json:"author_email"`
	Time           int64       `json:"time"`
	MessageSummary string      `json:"message_summary"`
	Lane           uint32      `json:"lane"`
	Parents        []string    `json:"parents"`
	Refs           []CommitRef `json:"refs"`
}

// MarshalJSON ensures nil Parents and Refs serialize as [] rather than null.
func (c CommitSummary) MarshalJSON() ([]byte, error) {
	type alias CommitSummary
	aux := alias(c)
	if aux.Parents == nil {
		aux.Parents = []string{}
	}
	if aux.Refs == nil {
		aux.Refs = []CommitRef{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null Parents/Refs decode to non-nil empty slices.
func (c *CommitSummary) UnmarshalJSON(data []byte) error {
	type alias CommitSummary
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Parents == nil {
		aux.Parents = []string{}
	}
	if aux.Refs == nil {
		aux.Refs = []CommitRef{}
	}
	*c = CommitSummary(aux)
	return nil
}

// CommitPage is a bounded page from a stable history snapshot.
type CommitPage struct {
	Commits           []CommitSummary `json:"commits"`
	NextCursor        *string         `json:"next_cursor"`
	HasMore           bool            `json:"has_more"`
	Scanned           uint32          `json:"scanned"`
	SnapshotSize      uint32          `json:"snapshot_size"`
	SnapshotTruncated bool            `json:"snapshot_truncated"`
}

// MarshalJSON ensures nil Commits serializes as [] rather than null.
func (p CommitPage) MarshalJSON() ([]byte, error) {
	type alias CommitPage
	aux := alias(p)
	if aux.Commits == nil {
		aux.Commits = []CommitSummary{}
	}
	return json.Marshal(aux)
}

type SignatureStatus string

const (
	SignatureVerified   SignatureStatus = "verified"
	SignatureInvalid    SignatureStatus = "invalid"
	SignatureUnverified SignatureStatus = "unverified"
)

// CommitSignature is the result of verifying one signed commit on this machine.
type CommitSignature struct {
	Status      SignatureStatus `json:"status"`
	Signer      string          `json:"signer,omitempty"`
	Fingerprint string          `json:"fingerprint,omitempty"`
}

// CommitDetails holds full commit metadata and changed files loaded on demand.
type CommitDetails struct {
	SHA         string        `json:"sha"`
	Author      string        `json:"author"`
	AuthorEmail string        `json:"author_email"`
	Time        int64         `json:"time"`
	MessageFull string        `json:"message_full"`
	Parents     []string      `json:"parents"`
	Files       []FileSummary `json:"files"`
}

// MarshalJSON ensures nil Parents and Files serialize as [] rather than null.
func (d CommitDetails) MarshalJSON() ([]byte, error) {
	type alias CommitDetails
	aux := alias(d)
	if aux.Parents == nil {
		aux.Parents = []string{}
	}
	if aux.Files == nil {
		aux.Files = []FileSummary{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null Parents/Files decode to non-nil empty slices.
func (d *CommitDetails) UnmarshalJSON(data []byte) error {
	type alias CommitDetails
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Parents == nil {
		aux.Parents = []string{}
	}
	if aux.Files == nil {
		aux.Files = []FileSummary{}
	}
	*d = CommitDetails(aux)
	return nil
}

// PrCommit represents one commit ahead of a base branch for PR description prompts.
type PrCommit struct {
	SHA         string `json:"sha"`
	Subject     string `json:"subject"`
	MessageFull string `json:"message_full"`
}
