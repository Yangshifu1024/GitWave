package domain

// StashEntry represents one Git stash entry.
type StashEntry struct {
	Index   uint32 `json:"index"`
	Message string `json:"message"`
	OID     string `json:"oid"`
}

// StashAction identifies an action to perform on a stash entry.
type StashAction int

const (
	StashActionApply StashAction = iota
	StashActionPop
	StashActionDrop
)
