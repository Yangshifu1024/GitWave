package domain_test

import (
	"encoding/json"
	"reflect"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func u32(v uint32) *uint32 { return &v }
func str(v string) *string { return &v }
func bptr(v bool) *bool    { return &v }

func TestDiffLineKindSerializes(t *testing.T) {
	cases := []struct {
		kind domain.DiffLineKind
		want string
	}{
		{domain.DiffLineAdded, `"added"`},
		{domain.DiffLineRemoved, `"removed"`},
		{domain.DiffLineContext, `"context"`},
	}
	for _, tc := range cases {
		raw, _ := json.Marshal(tc.kind)
		if string(raw) != tc.want {
			t.Fatalf("got %s, want %s", raw, tc.want)
		}
	}
}

func TestDiffLineAddedHasNoOldLineNo(t *testing.T) {
	line := domain.DiffLine{
		Kind:      domain.DiffLineAdded,
		Content:   "new line",
		OldLineNo: nil,
		NewLineNo: u32(42),
	}
	raw, err := json.Marshal(line)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.DiffLine
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(line, back) {
		t.Fatalf("mismatch: %+v vs %+v", line, back)
	}
}

func TestDiffLineRemovedHasNoNewLineNo(t *testing.T) {
	line := domain.DiffLine{
		Kind:      domain.DiffLineRemoved,
		Content:   "old line",
		OldLineNo: u32(7),
		NewLineNo: nil,
	}
	raw, err := json.Marshal(line)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.DiffLine
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(line, back) {
		t.Fatalf("mismatch: %+v vs %+v", line, back)
	}
}

func TestFileDiffRoundtrip(t *testing.T) {
	d := domain.FileDiff{
		Path:      "src/lib.rs",
		OldSHA:    str("a"),
		NewSHA:    str("b"),
		Additions: 3,
		Deletions: 1,
		Hunks: []domain.DiffHunk{
			{
				OldStart: 1,
				OldLines: 4,
				NewStart: 1,
				NewLines: 6,
				Lines: []domain.DiffLine{
					{
						Kind:      domain.DiffLineContext,
						Content:   "fn main() {",
						OldLineNo: u32(1),
						NewLineNo: u32(1),
					},
					{
						Kind:      domain.DiffLineAdded,
						Content:   "    println!(\"hi\");",
						OldLineNo: nil,
						NewLineNo: u32(2),
					},
				},
			},
		},
	}
	raw, err := json.Marshal(d)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	if strings.Contains(string(raw), "untracked") {
		t.Fatalf("nil untracked must be omitted: %s", raw)
	}
	var back domain.FileDiff
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(d, back) {
		t.Fatalf("mismatch: %+v vs %+v", d, back)
	}
}

func TestFileDiffUntrackedFlagIsOptionalAndBackwardCompatible(t *testing.T) {
	d := domain.FileDiff{
		Path:      "new.txt",
		OldSHA:    nil,
		NewSHA:    str("b"),
		Additions: 1,
		Deletions: 0,
		Hunks:     []domain.DiffHunk{},
		Untracked: bptr(true),
	}
	raw, err := json.Marshal(d)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	if !strings.Contains(string(raw), `"untracked":true`) {
		t.Fatalf("expected untracked:true in %s", raw)
	}
	var back domain.FileDiff
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(d, back) {
		t.Fatalf("mismatch: %+v vs %+v", d, back)
	}

	legacy := `{"path":"new.txt","old_sha":null,"new_sha":"b","additions":1,"deletions":0,"hunks":[]}`
	var parsed domain.FileDiff
	if err := json.Unmarshal([]byte(legacy), &parsed); err != nil {
		t.Fatalf("unmarshal legacy: %v", err)
	}
	if parsed.Untracked != nil {
		t.Fatalf("expected nil untracked, got %v", *parsed.Untracked)
	}

	d.Untracked = nil
	raw2, _ := json.Marshal(d)
	if strings.Contains(string(raw2), "untracked") {
		t.Fatalf("expected untracked omitted when nil: %s", raw2)
	}
}
