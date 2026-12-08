package domain

// BranchKind identifies whether a branch is local or remote.
type BranchKind string

const (
	BranchKindLocal  BranchKind = "local"
	BranchKindRemote BranchKind = "remote"
)

// BranchInfo summarizes a local or remote Git branch.
type BranchInfo struct {
	Name           string     `json:"name"`
	Kind           BranchKind `json:"kind"`
	IsCurrent      bool       `json:"is_current"`
	Upstream       *string    `json:"upstream"`
	Ahead          uint32     `json:"ahead"`
	Behind         uint32     `json:"behind"`
	LastCommitSHA  string     `json:"last_commit_sha"`
	LastCommitTime int64      `json:"last_commit_time"`
}

// CheckoutRemoteOutcome describes the result of DWIM remote branch checkout.
// Uses camelCase JSON keys to match Rust's #[serde(rename_all = "camelCase")].
type CheckoutRemoteOutcome struct {
	Created        bool   `json:"created"`
	AlreadyCurrent bool   `json:"alreadyCurrent"`
	LocalName      string `json:"localName"`
}
