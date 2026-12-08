package askpass_test

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/gitcli/askpass"
)

func TestBrokerTokenAuthAndPromptRoundtrip(t *testing.T) {
	broker, err := askpass.StartBroker(context.Background(), func(_ context.Context, req askpass.Request) (string, error) {
		if req.IsSecret {
			return "s3cr3t-token", nil
		}
		return "alice", nil
	})
	if err != nil {
		t.Fatalf("StartBroker: %v", err)
	}
	defer func() { _ = broker.Close() }()

	// Unauthorized request must get 401.
	resp, err := http.Post(broker.URL(), "application/json", strings.NewReader(`{"prompt":"Password:"}`))
	if err != nil {
		t.Fatalf("unauth post: %v", err)
	}
	_ = resp.Body.Close()
	if resp.StatusCode != http.StatusUnauthorized {
		t.Fatalf("status = %d, want 401", resp.StatusCode)
	}

	// Authorized request returns answer.
	req, _ := http.NewRequest(http.MethodPost, broker.URL(), bytes.NewBufferString(`{"prompt":"Username for 'https://github.com':"}`))
	req.Header.Set("Authorization", "Bearer "+broker.Token())
	req.Header.Set("Content-Type", "application/json")
	resp2, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatalf("auth post: %v", err)
	}
	defer func() { _ = resp2.Body.Close() }()
	if resp2.StatusCode != http.StatusOK {
		t.Fatalf("status = %d, want 200", resp2.StatusCode)
	}
	var body struct {
		Answer    string `json:"answer"`
		Cancelled bool   `json:"cancelled"`
	}
	if err := json.NewDecoder(resp2.Body).Decode(&body); err != nil {
		t.Fatalf("decode: %v", err)
	}
	if body.Cancelled || body.Answer != "alice" {
		t.Fatalf("unexpected response: %+v", body)
	}
}

func TestSequenceAndCommitEditorHelpers(t *testing.T) {
	dir := t.TempDir()
	srcTodo := filepath.Join(dir, "src.todo")
	dstTodo := filepath.Join(dir, "git-rebase-todo")
	_ = os.WriteFile(srcTodo, []byte("pick abc msg\n"), 0o644)

	t.Setenv("GITWAVE_REBASE_TODO_SRC", srcTodo)
	if code := askpass.RunSequenceEditor([]string{dstTodo}); code != 0 {
		t.Fatalf("RunSequenceEditor exit=%d", code)
	}
	gotTodo, _ := os.ReadFile(dstTodo)
	if string(gotTodo) != "pick abc msg\n" {
		t.Fatalf("todo = %q", gotTodo)
	}

	msgsFile := filepath.Join(dir, "msgs.json")
	msg := "reworded subject"
	rawMsgs, _ := json.Marshal([]*string{&msg, nil})
	_ = os.WriteFile(msgsFile, rawMsgs, 0o644)

	editMsg := filepath.Join(dir, "COMMIT_EDITMSG")
	_ = os.WriteFile(editMsg, []byte("original"), 0o644)
	t.Setenv("GITWAVE_REBASE_MSGS", msgsFile)

	if code := askpass.RunCommitEditor([]string{editMsg}); code != 0 {
		t.Fatalf("RunCommitEditor 1 exit=%d", code)
	}
	gotMsg, _ := os.ReadFile(editMsg)
	if string(gotMsg) != "reworded subject" {
		t.Fatalf("editMsg = %q", gotMsg)
	}

	// Second entry is nil -> preserves COMMIT_EDITMSG untouched.
	_ = os.WriteFile(editMsg, []byte("combined squash"), 0o644)
	if code := askpass.RunCommitEditor([]string{editMsg}); code != 0 {
		t.Fatalf("RunCommitEditor 2 exit=%d", code)
	}
	gotMsg2, _ := os.ReadFile(editMsg)
	if string(gotMsg2) != "combined squash" {
		t.Fatalf("editMsg2 = %q", gotMsg2)
	}
}
