package domain_test

import (
	"encoding/json"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestFileStatusKindSnakeCase(t *testing.T) {
	raw, err := json.Marshal(domain.FileStatusKindUntracked)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	if string(raw) != `"untracked"` {
		t.Fatalf("got %s, want \"untracked\"", raw)
	}
}
