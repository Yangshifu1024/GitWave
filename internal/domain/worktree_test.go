package domain_test

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestWorktreeInfoSerde(t *testing.T) {
	branch := "feature"
	w := domain.WorktreeInfo{
		Name:     "feature",
		Path:     "/tmp/wt",
		IsMain:   false,
		IsLocked: false,
		Branch:   &branch,
	}
	raw, err := json.Marshal(w)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	if !strings.Contains(string(raw), "feature") {
		t.Fatalf("unexpected json: %s", raw)
	}
}
