package domain_test

import (
	"encoding/json"
	"reflect"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestWorkspaceSerializationRoundtrip(t *testing.T) {
	ws := domain.Workspace{
		ID:        "ws-1",
		Name:      "Default",
		Repos:     []domain.RepoRef{},
		Settings:  domain.DefaultWorkspaceSettings(),
		CreatedAt: 0,
		UpdatedAt: 0,
	}
	raw, err := json.Marshal(ws)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	if !strings.Contains(string(raw), `"repos":[]`) {
		t.Fatalf("expected empty repos array, got %s", raw)
	}
	var back domain.Workspace
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(ws, back) {
		t.Fatalf("mismatch: %+v vs %+v", ws, back)
	}
}

func TestWorkspaceNilSlicesSerializeAsEmptyArrays(t *testing.T) {
	ws := domain.Workspace{ID: "ws-1", Name: "Default"}
	raw, err := json.Marshal(ws)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	s := string(raw)
	if strings.Contains(s, `"repos":null`) || strings.Contains(s, `"ai_failover":null`) {
		t.Fatalf("expected [] instead of null in %s", s)
	}
}

func TestWorkspaceSettingsDefaultIsEmpty(t *testing.T) {
	s := domain.DefaultWorkspaceSettings()
	if s.AIProvider != nil ||
		s.PromptTemplates.Commit != nil ||
		s.PromptTemplates.Conflict != nil ||
		s.PromptTemplates.PR != nil ||
		s.CommitConvention != nil ||
		s.ThemeOverride != nil ||
		s.KeyBindingProfile != nil ||
		len(s.AIFailover) != 0 {
		t.Fatalf("unexpected default settings: %+v", s)
	}
}

func TestSettingsWithoutFailoverFieldStillDeserializes(t *testing.T) {
	raw := `{"ai_provider":"openai","prompt_templates":{},"unknown_future_field":123}`
	var s domain.WorkspaceSettings
	if err := json.Unmarshal([]byte(raw), &s); err != nil {
		t.Fatalf("unmarshal legacy: %v", err)
	}
	if s.AIProvider == nil || *s.AIProvider != "openai" {
		t.Fatalf("unexpected ai_provider: %v", s.AIProvider)
	}
	if s.AIFailover == nil || len(s.AIFailover) != 0 {
		t.Fatalf("expected non-nil empty ai_failover, got %#v", s.AIFailover)
	}
}

func TestSavingSettingsPreservesLegacyReflogTemplate(t *testing.T) {
	input := `{
		"ai_provider": "openai",
		"prompt_templates": {
			"commit": "Explain the change.",
			"conflict": "Summarize conflicting edits.",
			"pr": "Draft an overview.",
			"reflog": "  保留我的恢复模板。\nExplain {{entry}}.  ",
			"health": "Summarize repository health."
		},
		"theme_override": "light"
	}`
	var settings domain.WorkspaceSettings
	if err := json.Unmarshal([]byte(input), &settings); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	dark := "dark"
	settings.ThemeOverride = &dark

	savedRaw, err := json.Marshal(settings)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var saved map[string]any
	if err := json.Unmarshal(savedRaw, &saved); err != nil {
		t.Fatalf("unmarshal saved map: %v", err)
	}
	if saved["theme_override"] != "dark" || saved["ai_provider"] != "openai" {
		t.Fatalf("unexpected top-level fields: %v", saved)
	}
	var inputObj map[string]any
	_ = json.Unmarshal([]byte(input), &inputObj)
	if !reflect.DeepEqual(saved["prompt_templates"], inputObj["prompt_templates"]) {
		t.Fatalf("prompt_templates altered: got %v, want %v", saved["prompt_templates"], inputObj["prompt_templates"])
	}
}

func TestFailoverChainRoundtrips(t *testing.T) {
	openai := "openai"
	model := "claude-3-5-haiku-latest"
	ollamaURL := "http://127.0.0.1:11434"
	s := domain.WorkspaceSettings{
		AIProvider: &openai,
		AIFailover: []domain.AIProviderConfig{
			{Provider: "anthropic", Model: &model, BaseURL: nil},
			{Provider: "ollama", Model: nil, BaseURL: &ollamaURL},
		},
	}
	raw, err := json.Marshal(s)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.WorkspaceSettings
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(s, back) {
		t.Fatalf("mismatch: %+v vs %+v", s, back)
	}
}

func TestWorkspaceSummaryRoundtrip(t *testing.T) {
	lastID := "r-1"
	summary := domain.WorkspaceSummary{
		ID:               "ws-1",
		Name:             "Default",
		LastActiveRepoID: &lastID,
		UpdatedAt:        1000,
	}
	raw, err := json.Marshal(summary)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.WorkspaceSummary
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(summary, back) {
		t.Fatalf("mismatch: %+v vs %+v", summary, back)
	}
}

func TestRepoRefDefaultsStatusToActive(t *testing.T) {
	raw := `{"id":"r-1","workspace_id":"ws-1","path":"/tmp","added_at":1000}`
	var r domain.RepoRef
	if err := json.Unmarshal([]byte(raw), &r); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if r.Status != domain.RepoStatusActive {
		t.Fatalf("got %q, want active", r.Status)
	}
	if r.MissingSince != nil {
		t.Fatalf("expected nil missing_since, got %v", *r.MissingSince)
	}
}

func TestRepoStatusSerializesSnakeCase(t *testing.T) {
	missing, _ := json.Marshal(domain.RepoStatusMissing)
	if string(missing) != `"missing"` {
		t.Fatalf("got %s, want \"missing\"", missing)
	}
	active, _ := json.Marshal(domain.RepoStatusActive)
	if string(active) != `"active"` {
		t.Fatalf("got %s, want \"active\"", active)
	}
}
