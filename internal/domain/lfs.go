package domain

import "encoding/json"

// LfsStatus snapshots the active repository's Git LFS state for the LFS panel.
type LfsStatus struct {
	Available bool     `json:"available"`
	Installed bool     `json:"installed"`
	Patterns  []string `json:"patterns"`
}

// MarshalJSON ensures nil Patterns serializes as [] rather than null.
func (s LfsStatus) MarshalJSON() ([]byte, error) {
	type alias LfsStatus
	aux := alias(s)
	if aux.Patterns == nil {
		aux.Patterns = []string{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null Patterns decodes to a non-nil empty slice.
func (s *LfsStatus) UnmarshalJSON(data []byte) error {
	type alias LfsStatus
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Patterns == nil {
		aux.Patterns = []string{}
	}
	*s = LfsStatus(aux)
	return nil
}
