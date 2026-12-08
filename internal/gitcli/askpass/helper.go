package askpass

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"time"
)

// DispatchInternalMode checks GITWAVE_INTERNAL_MODE or `--internal-*` CLI flags and runs
// the headless sub-mode helper if active. Returns (handled=true, exitCode).
func DispatchInternalMode(args []string) (bool, int) {
	if len(args) > 0 {
		switch args[0] {
		case "--internal-askpass":
			return true, RunAskPassHelper(args[1:])
		case "--internal-seq-editor":
			return true, RunSequenceEditor(args[1:])
		case "--internal-commit-editor":
			return true, RunCommitEditor(args[1:])
		}
	}
	switch os.Getenv("GITWAVE_INTERNAL_MODE") {
	case "askpass":
		return true, RunAskPassHelper(args)
	case "seq-editor":
		return true, RunSequenceEditor(args)
	case "commit-editor":
		return true, RunCommitEditor(args)
	}
	return false, 0
}

// RunAskPassHelper implements GIT_ASKPASS / SSH_ASKPASS by querying the parent Broker.
func RunAskPassHelper(args []string) int {
	askURL := os.Getenv("GITWAVE_ASKPASS_URL")
	token := os.Getenv("GITWAVE_ASKPASS_TOKEN")
	if askURL == "" || token == "" {
		return 1
	}

	prompt := "Password:"
	if len(args) > 0 && strings.TrimSpace(args[0]) != "" {
		prompt = args[0]
	}

	body, err := json.Marshal(askRequestPayload{Prompt: prompt})
	if err != nil {
		return 1
	}

	req, err := http.NewRequest(http.MethodPost, askURL, bytes.NewReader(body))
	if err != nil {
		return 1
	}
	req.Header.Set("Authorization", "Bearer "+token)
	req.Header.Set("Content-Type", "application/json")

	client := &http.Client{Timeout: 5 * time.Minute}
	resp, err := client.Do(req)
	if err != nil {
		return 1
	}
	defer func() { _ = resp.Body.Close() }()

	if resp.StatusCode != http.StatusOK {
		return 1
	}
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 64*1024))
	if err != nil {
		return 1
	}
	var res askResponsePayload
	if err := json.Unmarshal(raw, &res); err != nil || res.Cancelled {
		return 1
	}
	_, _ = fmt.Fprintln(os.Stdout, res.Answer)
	return 0
}

// RunSequenceEditor copies GITWAVE_REBASE_TODO_SRC into the todo file passed by `git rebase -i`.
func RunSequenceEditor(args []string) int {
	if len(args) == 0 {
		return 1
	}
	src := os.Getenv("GITWAVE_REBASE_TODO_SRC")
	if src == "" {
		return 1
	}
	data, err := os.ReadFile(src)
	if err != nil {
		return 1
	}
	if err := os.WriteFile(args[0], data, 0o644); err != nil {
		return 1
	}
	return 0
}

// RunCommitEditor pops the next message entry from GITWAVE_REBASE_MSGS JSON queue.
// A nil entry preserves Git's pre-populated COMMIT_EDITMSG file untouched.
func RunCommitEditor(args []string) int {
	if len(args) == 0 {
		return 1
	}
	msgsPath := os.Getenv("GITWAVE_REBASE_MSGS")
	if msgsPath == "" {
		return 0
	}
	raw, err := os.ReadFile(msgsPath)
	if err != nil {
		return 1
	}
	var queue []*string
	if err := json.Unmarshal(raw, &queue); err != nil {
		return 1
	}
	if len(queue) == 0 {
		return 0
	}

	next := queue[0]
	rest, err := json.Marshal(queue[1:])
	if err != nil {
		return 1
	}
	if err := os.WriteFile(msgsPath, rest, 0o644); err != nil {
		return 1
	}
	if next == nil {
		return 0
	}
	if err := os.WriteFile(args[0], []byte(*next), 0o644); err != nil {
		return 1
	}
	return 0
}
