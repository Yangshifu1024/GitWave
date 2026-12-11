package gitcli

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// InteractiveRebaseAction represents a todo action in an interactive rebase plan.
type InteractiveRebaseAction string

const (
	IRebasePick   InteractiveRebaseAction = "pick"
	IRebaseReword InteractiveRebaseAction = "reword"
	IRebaseEdit   InteractiveRebaseAction = "edit"
	IRebaseSquash InteractiveRebaseAction = "squash"
	IRebaseFixup  InteractiveRebaseAction = "fixup"
	IRebaseDrop   InteractiveRebaseAction = "drop"
)

// InteractiveRebaseTodo represents one commit entry in an interactive rebase plan.
type InteractiveRebaseTodo struct {
	Action     InteractiveRebaseAction `json:"action"`
	SHA        string                  `json:"sha"`
	Summary    string                  `json:"summary"`
	NewMessage *string                 `json:"new_message,omitempty"`
}

// AutosquashPrefix parses a commit subject for `fixup! `, `squash! `, or `amend! ` prefixes.
func AutosquashPrefix(summary string) (InteractiveRebaseAction, string, bool) {
	trimmed := strings.TrimSpace(summary)
	for _, entry := range []struct {
		prefix string
		action InteractiveRebaseAction
	}{
		{"fixup! ", IRebaseFixup},
		{"squash! ", IRebaseSquash},
		{"amend! ", IRebaseFixup},
	} {
		if strings.HasPrefix(trimmed, entry.prefix) {
			target := strings.TrimSpace(strings.TrimPrefix(trimmed, entry.prefix))
			return entry.action, target, target != ""
		}
	}
	return "", "", false
}

// AutosquashTodos reorders matching fixup!/squash!/amend! entries directly after their target commits.
func AutosquashTodos(todos []InteractiveRebaseTodo) []InteractiveRebaseTodo {
	if len(todos) <= 1 {
		out := make([]InteractiveRebaseTodo, len(todos))
		copy(out, todos)
		return out
	}

	var kept []InteractiveRebaseTodo
	var fixups []InteractiveRebaseTodo
	for _, td := range todos {
		if act, targetSubj, ok := AutosquashPrefix(td.Summary); ok {
			td.Action = act
			_ = targetSubj
			fixups = append(fixups, td)
		} else {
			kept = append(kept, td)
		}
	}

	if len(fixups) == 0 {
		out := make([]InteractiveRebaseTodo, len(todos))
		copy(out, todos)
		return out
	}

	var unmatched []InteractiveRebaseTodo
	attachments := make(map[int][]InteractiveRebaseTodo)
	for _, fx := range fixups {
		_, targetSubj, _ := AutosquashPrefix(fx.Summary)
		matchedIdx := -1
		for i, k := range kept {
			if strings.TrimSpace(k.Summary) == targetSubj || strings.HasPrefix(k.SHA, targetSubj) {
				matchedIdx = i
				break
			}
		}
		if matchedIdx >= 0 {
			attachments[matchedIdx] = append(attachments[matchedIdx], fx)
		} else {
			unmatched = append(unmatched, fx)
		}
	}

	out := make([]InteractiveRebaseTodo, 0, len(todos))
	for i, k := range kept {
		out = append(out, k)
		if attached, ok := attachments[i]; ok {
			out = append(out, attached...)
		}
	}
	out = append(out, unmatched...)
	return out
}

// PlanInteractiveRebase collects the ordered list of commits between base and HEAD (`base..HEAD`).
func (c *GitClient) PlanInteractiveRebase(ctx context.Context, repoPath, base string) ([]InteractiveRebaseTodo, error) {
	if strings.TrimSpace(base) == "" {
		return nil, domain.NewProtocolError(errcodes.GitRefNoName, "base commit/ref cannot be empty")
	}
	res, err := c.RunRead(ctx, repoPath, "log", "--reverse", "--format=%H%x1f%s%x1e", base+"..HEAD")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("log", res, err)
	}
	todos := []InteractiveRebaseTodo{}
	for _, rec := range bytes.Split(res.Stdout, []byte{0x1e}) {
		rec = bytes.TrimLeft(rec, "\r\n")
		if len(rec) == 0 {
			continue
		}
		fields := strings.SplitN(string(rec), "\x1f", 2)
		if len(fields) < 2 {
			continue
		}
		todos = append(todos, InteractiveRebaseTodo{
			Action:  IRebasePick,
			SHA:     strings.TrimSpace(fields[0]),
			Summary: strings.TrimSpace(fields[1]),
		})
	}
	return todos, nil
}

// ExecuteInteractiveRebase runs a non-PTY `git rebase -i --no-autosquash <base>` using helperExe
// (defaults to os.Executable()) as GIT_SEQUENCE_EDITOR / GIT_EDITOR.
// Returns (paused=true, nil) if paused on `edit` or conflicts.
func (c *GitClient) ExecuteInteractiveRebase(
	ctx context.Context,
	repoPath, base string,
	todos []InteractiveRebaseTodo,
	helperExe string,
) (bool, error) {
	if len(todos) == 0 {
		return false, nil
	}
	if todos[0].Action == IRebaseSquash || todos[0].Action == IRebaseFixup {
		return false, domain.NewProtocolError(
			errcodes.GitSquashFirstCommit,
			"cannot squash or fixup the first commit in the todo list",
		)
	}
	if c.IsMergeInProgress(ctx, repoPath) || c.IsRebaseInProgress(ctx, repoPath) {
		return false, domain.NewProtocolError(
			errcodes.GitIRebaseBlocked,
			"Finish the current Git operation before rebasing.",
		)
	}

	if helperExe == "" {
		exe, err := os.Executable()
		if err != nil {
			return false, err
		}
		helperExe = exe
	}

	tmpDir, err := os.MkdirTemp("", "gitwave-irebase-*")
	if err != nil {
		return false, err
	}
	defer func() { _ = os.RemoveAll(tmpDir) }()

	var todoBuf strings.Builder
	var msgQueue []*string
	for _, td := range todos {
		act := td.Action
		if act == "" {
			act = IRebasePick
		}
		fmt.Fprintf(&todoBuf, "%s %s %s\n", act, td.SHA, td.Summary)
		switch act {
		case IRebaseReword:
			if td.NewMessage != nil {
				msg := *td.NewMessage
				msgQueue = append(msgQueue, &msg)
			} else {
				msgQueue = append(msgQueue, nil)
			}
		case IRebaseSquash:
			if td.NewMessage != nil {
				msg := *td.NewMessage
				msgQueue = append(msgQueue, &msg)
			} else {
				msgQueue = append(msgQueue, nil)
			}
		}
	}

	todoPath := filepath.Join(tmpDir, "todo.txt")
	if err := os.WriteFile(todoPath, []byte(todoBuf.String()), 0o644); err != nil {
		return false, err
	}
	msgsPath := filepath.Join(tmpDir, "msgs.json")
	msgsRaw, err := json.Marshal(msgQueue)
	if err != nil {
		return false, err
	}
	if err := os.WriteFile(msgsPath, msgsRaw, 0o644); err != nil {
		return false, err
	}

	seqEditorCmd := formatShellHelperCmd(helperExe, "--internal-seq-editor")
	commitEditorCmd := formatShellHelperCmd(helperExe, "--internal-commit-editor")

	key := c.lockKey(ctx, repoPath)
	var (
		res    oscommands.Result
		runErr error
	)
	err = c.locker.WithWriteLock(ctx, key, func() error {
		return RetryIndexLock(ctx, func() error {
			spec := c.builder.Build(repoPath, false, false, "rebase", "-i", "--no-autosquash", base)
			spec.Env = oscommands.MergeEnv(
				spec.Env,
				"GIT_SEQUENCE_EDITOR="+seqEditorCmd,
				"GIT_EDITOR="+commitEditorCmd,
				"GITWAVE_REBASE_TODO_SRC="+todoPath,
				"GITWAVE_REBASE_MSGS="+msgsPath,
			)
			applyUndoAction(ctx, &spec)
			res, runErr = c.runner.Run(ctx, spec)
			if runErr == nil && res.ExitCode != 0 && IsIndexLockError(string(res.Stderr)) {
				return domain.NewProtocolError(errcodes.GitIndexLocked, strings.TrimSpace(string(res.Stderr)))
			}
			return runErr
		})
	})
	if err != nil {
		return false, ClassifyGitError("rebase", res, err)
	}
	if res.ExitCode != 0 {
		if err := c.rollbackSigningFailure(ctx, repoPath, "rebase", res); err != nil {
			return false, err
		}
		if c.IsRebaseInProgress(ctx, repoPath) {
			return true, nil
		}
		return false, ClassifyGitError("rebase", res, nil)
	}
	return false, nil
}

// PushedOIDsInTodos returns the ordered slice of todo commit SHAs already reachable from any remote ref.
func (c *GitClient) PushedOIDsInTodos(ctx context.Context, repoPath, base string, todos []InteractiveRebaseTodo) ([]string, error) {
	if len(todos) == 0 || strings.TrimSpace(base) == "" {
		return nil, nil
	}
	res, err := c.RunRead(ctx, repoPath, "rev-list", base+"..HEAD", "--not", "--remotes")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("rev-list", res, err)
	}
	unpushed := make(map[string]struct{})
	for _, line := range strings.Split(strings.ReplaceAll(string(res.Stdout), "\r\n", "\n"), "\n") {
		if oid := strings.TrimSpace(line); oid != "" {
			unpushed[oid] = struct{}{}
		}
	}
	var pushed []string
	for _, td := range todos {
		if _, ok := unpushed[td.SHA]; !ok {
			pushed = append(pushed, td.SHA)
		}
	}
	return pushed, nil
}

func formatShellHelperCmd(exePath, flag string) string {
	if runtime.GOOS == "windows" {
		slashed := filepath.ToSlash(exePath)
		escaped := strings.ReplaceAll(slashed, `"`, `\"`)
		return `"` + escaped + `" ` + flag
	}
	escaped := strings.ReplaceAll(exePath, `'`, `'\''`)
	return `'` + escaped + `' ` + flag
}
