package domain

import "encoding/json"

// RepoStatus tracks whether a repo reference's local directory exists as a valid Git tree.
type RepoStatus string

const (
	RepoStatusActive  RepoStatus = "active"
	RepoStatusMissing RepoStatus = "missing"
)

// Workspace is an abstract, persistent collection of Git repositories plus shared settings.
type Workspace struct {
	ID               string            `json:"id"`
	Name             string            `json:"name"`
	Repos            []RepoRef         `json:"repos"`
	Settings         WorkspaceSettings `json:"settings"`
	LastActiveRepoID *string           `json:"last_active_repo_id"`
	CreatedAt        int64             `json:"created_at"`
	UpdatedAt        int64             `json:"updated_at"`
}

// MarshalJSON ensures nil Repos serializes as [] rather than null.
func (w Workspace) MarshalJSON() ([]byte, error) {
	type alias Workspace
	aux := alias(w)
	if aux.Repos == nil {
		aux.Repos = []RepoRef{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null Repos decodes to a non-nil empty slice.
func (w *Workspace) UnmarshalJSON(data []byte) error {
	type alias Workspace
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Repos == nil {
		aux.Repos = []RepoRef{}
	}
	*w = Workspace(aux)
	return nil
}

// RenamedWorkspace holds the updated workspace metadata returned after renaming.
type RenamedWorkspace struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	UpdatedAt int64  `json:"updated_at"`
}

// WorkspaceSettings holds shared configuration for a Workspace or per-repo override.
type WorkspaceSettings struct {
	AIProvider        *string            `json:"ai_provider"`
	AIModel           *string            `json:"ai_model"`
	AIBaseURL         *string            `json:"ai_base_url"`
	AIOffline         bool               `json:"ai_offline"`
	AIFailover        []AIProviderConfig `json:"ai_failover"`
	PromptTemplates   PromptTemplates    `json:"prompt_templates"`
	CommitConvention  *string            `json:"commit_convention"`
	ThemeOverride     *string            `json:"theme_override"`
	KeyBindingProfile *string            `json:"key_binding_profile"`
}

// DefaultWorkspaceSettings returns a WorkspaceSettings with non-nil empty AIFailover.
func DefaultWorkspaceSettings() WorkspaceSettings {
	return WorkspaceSettings{
		AIFailover: []AIProviderConfig{},
	}
}

// MarshalJSON ensures nil AIFailover serializes as [] rather than null.
func (s WorkspaceSettings) MarshalJSON() ([]byte, error) {
	type alias WorkspaceSettings
	aux := alias(s)
	if aux.AIFailover == nil {
		aux.AIFailover = []AIProviderConfig{}
	}
	return json.Marshal(aux)
}

// UnmarshalJSON ensures omitted or null AIFailover decodes to a non-nil empty slice.
func (s *WorkspaceSettings) UnmarshalJSON(data []byte) error {
	type alias WorkspaceSettings
	var aux alias
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.AIFailover == nil {
		aux.AIFailover = []AIProviderConfig{}
	}
	*s = WorkspaceSettings(aux)
	return nil
}

// AIProviderConfig configures one fallback entry in the AI provider chain.
type AIProviderConfig struct {
	Provider string  `json:"provider"`
	Model    *string `json:"model"`
	BaseURL  *string `json:"base_url"`
}

// PromptTemplates stores custom prompt overrides, preserving legacy_reflog on round-trip.
type PromptTemplates struct {
	Commit       *string `json:"commit"`
	Conflict     *string `json:"conflict"`
	PR           *string `json:"pr"`
	LegacyReflog *string `json:"reflog,omitempty"`
	Health       *string `json:"health"`
}

// RepoRef represents a repository attached to a Workspace.
type RepoRef struct {
	ID               string             `json:"id"`
	WorkspaceID      string             `json:"workspace_id"`
	Path             string             `json:"path"`
	Nickname         *string            `json:"nickname"`
	SettingsOverride *WorkspaceSettings `json:"settings_override"`
	Status           RepoStatus         `json:"status"`
	MissingSince     *int64             `json:"missing_since"`
	AddedAt          int64              `json:"added_at"`
}

// UnmarshalJSON defaults empty/omitted Status to RepoStatusActive.
func (r *RepoRef) UnmarshalJSON(data []byte) error {
	type alias RepoRef
	aux := alias{Status: RepoStatusActive}
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Status == "" {
		aux.Status = RepoStatusActive
	}
	*r = RepoRef(aux)
	return nil
}

// WorkspaceFetchSummary summarizes best-effort fetching across a workspace's repositories.
type WorkspaceFetchSummary struct {
	Total     int `json:"total"`
	Succeeded int `json:"succeeded"`
	Failed    int `json:"failed"`
}

// RepoSummary is a lightweight projection of RepoRef for sidebar/listing UIs.
type RepoSummary struct {
	ID          string     `json:"id"`
	WorkspaceID string     `json:"workspace_id"`
	Path        string     `json:"path"`
	Nickname    *string    `json:"nickname"`
	Status      RepoStatus `json:"status"`
	IsActive    bool       `json:"is_active"`
}

// WorkspaceSummary is a lightweight projection of Workspace for workspace switchers.
type WorkspaceSummary struct {
	ID               string  `json:"id"`
	Name             string  `json:"name"`
	LastActiveRepoID *string `json:"last_active_repo_id"`
	UpdatedAt        int64   `json:"updated_at"`
}
