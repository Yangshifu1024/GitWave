package domain_test

import (
	"encoding/json"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestStashEntryRoundtrip(t *testing.T) {
	e := domain.StashEntry{
		Index:   0,
		Message: "WIP",
		OID:     "abc",
	}
	raw, err := json.Marshal(e)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.StashEntry
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if back.Message != "WIP" {
		t.Fatalf("got %q, want WIP", back.Message)
	}
}
