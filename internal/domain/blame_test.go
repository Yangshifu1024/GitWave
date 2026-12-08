package domain_test

import (
	"encoding/json"
	"reflect"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestBlameLineRoundtrip(t *testing.T) {
	line := domain.BlameLine{
		LineNo:      42,
		SHA:         "abc123",
		Author:      "Bob",
		AuthorEmail: "bob@example.com",
		Time:        1_700_000_000,
		Content:     "fn main() {}",
	}
	raw, err := json.Marshal(line)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.BlameLine
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(line, back) {
		t.Fatalf("mismatch: %+v vs %+v", line, back)
	}
}

func TestBlameLineUnicodeContent(t *testing.T) {
	line := domain.BlameLine{
		LineNo:      1,
		SHA:         "x",
		Author:      "a",
		AuthorEmail: "a@x",
		Time:        0,
		Content:     "中文 / emoji 🎉",
	}
	raw, err := json.Marshal(line)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var back domain.BlameLine
	if err := json.Unmarshal(raw, &back); err != nil {
		t.Fatalf("unmarshal: %v", err)
	}
	if !reflect.DeepEqual(line, back) {
		t.Fatalf("mismatch: %+v vs %+v", line, back)
	}
}
