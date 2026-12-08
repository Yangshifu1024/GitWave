package domain_test

import (
	"encoding/json"
	"reflect"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestBranchKindSerializes(t *testing.T) {
	local, _ := json.Marshal(domain.BranchKindLocal)
	if string(local) != `"local"` {
		t.Fatalf("got %s, want \"local\"", local)
	}
	remote, _ := json.Marshal(domain.BranchKindRemote)
	if string(remote) != `"remote"` {
		t.Fatalf("got %s, want \"remote\"", remote)
	}
}

func TestBranchInfoRoundtrip(t *testing.T) {
	upstream := "origin/main"
	b := domain.BranchInfo{
		Name:           "main",
		Kind:           domain.BranchKindLocal,
		IsCurrent:      true,
		Upstream:       &upstream,
		Ahead:          2,
		Behind:         0,
		LastCommitSHA:  "abc123",
		LastCommitTime: 1_700_000_000,
	}
	raw, err := json.Marshal(b)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.BranchInfo
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(b, back) {
		t.Fatalf("mismatch: %+v vs %+v", b, back)
	}
}

func TestBranchInfoNoUpstream(t *testing.T) {
	b := domain.BranchInfo{
		Name:           "feature/x",
		Kind:           domain.BranchKindLocal,
		IsCurrent:      false,
		Upstream:       nil,
		Ahead:          0,
		Behind:         0,
		LastCommitSHA:  "deadbeef",
		LastCommitTime: 1_700_000_100,
	}
	raw, err := json.Marshal(b)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.BranchInfo
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(b, back) || back.Upstream != nil {
		t.Fatalf("unexpected back: %+v", back)
	}
}

func TestCheckoutRemoteOutcomeCamelCase(t *testing.T) {
	out := domain.CheckoutRemoteOutcome{
		Created:        true,
		AlreadyCurrent: false,
		LocalName:      "feat/x",
	}
	raw, err := json.Marshal(out)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	s := string(raw)
	for _, want := range []string{`"created":true`, `"alreadyCurrent":false`, `"localName":"feat/x"`} {
		if !strings.Contains(s, want) {
			t.Fatalf("expected %s in %s", want, s)
		}
	}
}
