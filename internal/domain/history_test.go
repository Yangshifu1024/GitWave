package domain_test

import (
	"encoding/json"
	"reflect"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestFileStatusSerializesSnakeCase(t *testing.T) {
	cases := []struct {
		status domain.FileStatus
		want   string
	}{
		{domain.FileStatusAdded, `"added"`},
		{domain.FileStatusModified, `"modified"`},
		{domain.FileStatusDeleted, `"deleted"`},
		{domain.FileStatusRenamed, `"renamed"`},
		{domain.FileStatusCopied, `"copied"`},
		{domain.FileStatusUntracked, `"untracked"`},
	}
	for _, tc := range cases {
		raw, _ := json.Marshal(tc.status)
		if string(raw) != tc.want {
			t.Fatalf("got %s, want %s", raw, tc.want)
		}
	}
}

func TestCommitSummaryRoundtrip(t *testing.T) {
	c := domain.CommitSummary{
		SHA:            "abc123",
		Author:         "Alice",
		AuthorEmail:    "alice@example.com",
		Time:           1_700_000_000,
		MessageSummary: "feat: add thing",
		Lane:           0,
		Parents:        []string{"def456"},
		Refs: []domain.CommitRef{
			{Name: "main", Kind: domain.CommitRefLocalBranch},
		},
	}
	raw, err := json.Marshal(c)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.CommitSummary
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(c, back) {
		t.Fatalf("mismatch: %+v vs %+v", c, back)
	}
}

func TestCommitSummaryDefaultParentsAndRefsEmpty(t *testing.T) {
	raw := `{
		"sha": "abc",
		"author": "x",
		"author_email": "x@y",
		"time": 0,
		"message_summary": "root",
		"lane": 0
	}`
	var c domain.CommitSummary
	if err := json.Unmarshal([]byte(raw), &c); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if c.Parents == nil || len(c.Parents) != 0 {
		t.Fatalf("expected non-nil empty parents, got %#v", c.Parents)
	}
	if c.Refs == nil || len(c.Refs) != 0 {
		t.Fatalf("expected non-nil empty refs, got %#v", c.Refs)
	}
}

func TestCommitDetailsRoundtrip(t *testing.T) {
	d := domain.CommitDetails{
		SHA:         "abc",
		Author:      "Bob",
		AuthorEmail: "b@x",
		Time:        1_700_000_000,
		MessageFull: "feat: subject\n\nbody paragraph",
		Parents:     []string{"p1", "p2"},
		Files: []domain.FileSummary{
			{
				Path:            "src/lib.rs",
				OldPath:         nil,
				OldPathIsLossy:  false,
				Kind:            domain.FileStatusModified,
				Additions:       3,
				Deletions:       1,
				LineCountsKnown: true,
			},
		},
	}
	raw, err := json.Marshal(d)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.CommitDetails
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(d, back) {
		t.Fatalf("mismatch: %+v vs %+v", d, back)
	}
}
