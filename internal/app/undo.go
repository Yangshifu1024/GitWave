package app

import (
	"context"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"os"
	"path/filepath"
	"strings"
	"time"
)

// RefChange stores only the identity of the affected local ref and its endpoints.
type RefChange struct {
	Operation, Ref, Before, After string
	At                            time.Time
	Checkout                      bool
	BranchOnly                    bool
}

type undoJournal struct {
	Changes []RefChange
	Cursor  int
	// Audit includes the inverse transactions as well as the original operations.
	Audit []RefChange
}

const undoLimit = 50

func (a *AppContext) journalKey(ctx context.Context, path string) (string, error) {
	dir, err := a.Git.CommonGitDir(ctx, path)
	if err != nil {
		return "", err
	}
	return fmt.Sprintf("undo.%x", sha256.Sum256([]byte(filepath.Clean(dir)))), nil
}

func (a *AppContext) readJournal(ctx context.Context, key string) (undoJournal, *string, error) {
	var journal undoJournal
	if a.Settings == nil {
		return journal, nil, fmt.Errorf("operation journal unavailable")
	}
	raw, ok, err := a.Settings.Get(ctx, key)
	if err != nil || !ok {
		return journal, nil, err
	}
	if err = json.Unmarshal([]byte(raw), &journal); err != nil {
		return journal, nil, err
	}
	if journal.Cursor < 0 || journal.Cursor > len(journal.Changes) {
		return journal, nil, fmt.Errorf("invalid undo journal cursor")
	}
	return journal, &raw, nil
}

func (a *AppContext) saveJournal(ctx context.Context, key string, previous *string, journal undoJournal) error {
	encoded, err := json.Marshal(journal)
	if err != nil {
		return err
	}
	saved, err := a.Settings.CompareAndSet(ctx, key, previous, string(encoded))
	if err != nil {
		return err
	}
	if !saved {
		return fmt.Errorf("undo journal changed in another window")
	}
	return nil
}

func boundedChanges(changes []RefChange, change RefChange) []RefChange {
	changes = append(changes, change)
	if len(changes) > undoLimit {
		return changes[len(changes)-undoLimit:]
	}
	return changes
}

// recordMutation snapshots the named branch, including the original branch of a paused rebase.
func (a *AppContext) recordMutation(ctx context.Context, path, op, ref string, checkout bool, fn func(context.Context) error) error {
	releaseUndo, err := a.beginUndoMutation()
	if err != nil {
		return err
	}
	defer releaseUndo()
	ctx = gitcli.WithUndoAction(ctx, op)
	run := func() error { return a.runWithWatcherSuppressed(func() error { return fn(ctx) }) }

	if a.Settings == nil {
		return run()
	}
	key, err := a.journalKey(ctx, path)
	if err != nil {
		return err
	}
	return a.undoLocks.WithWriteLock(ctx, key, func() error {
		branchOnly := ref != ""
		if ref == "" {
			ref, err = a.Git.LocalBranch(ctx, path)
			if err != nil {
				return err
			}
			if ref == "" && op == "rebase" {
				dir, err := a.Git.GitDir(ctx, path)
				if err != nil {
					return err
				}
				for _, backend := range []string{"rebase-merge", "rebase-apply"} {
					raw, err := os.ReadFile(filepath.Join(dir, backend, "head-name"))
					if err == nil {
						ref = strings.TrimSpace(string(raw))
						break
					}
					if !os.IsNotExist(err) {
						return err
					}
				}
			}
		}
		if !strings.HasPrefix(ref, "refs/heads/") {
			return run()
		}
		before, err := a.Git.LocalBranchOID(ctx, path, ref)
		if err != nil {
			return err
		}
		if err = run(); err != nil {
			return err
		}
		finish := context.WithoutCancel(ctx)
		after, err := a.Git.LocalBranchOID(finish, path, ref)
		if err != nil {
			return fmt.Errorf("%s completed, could not read undo target: %w", op, err)
		}
		if before == after {
			return nil
		}
		single, err := a.Git.SingleRefMove(finish, path, ref, before, after)
		if err != nil {
			return fmt.Errorf("%s completed, could not verify its undo record: %w", op, err)
		}
		if !single {
			a.Logger.Warn("Undo record omitted because the ref update could not be attributed to this operation", "operation", op)
			return nil
		}
		change := RefChange{Operation: op, Ref: ref, Before: before, After: after, At: time.Now().UTC(), Checkout: checkout && before != "" && after != "", BranchOnly: branchOnly}
		journal, raw, err := a.readJournal(finish, key)
		if err == nil {
			journal.Changes = boundedChanges(journal.Changes[:journal.Cursor], change)
			journal.Cursor = len(journal.Changes)
			journal.Audit = boundedChanges(journal.Audit, change)
			err = a.saveJournal(finish, key, raw, journal)
		}
		if err != nil {
			return fmt.Errorf("%s completed, could not save undo record: %w", op, err)
		}
		a.undoObserverMu.RLock()
		notify := a.undoObserver
		a.undoObserverMu.RUnlock()
		if notify != nil {
			notify(path, change)
		}
		return nil
	})
}

type UndoPreview struct {
	Change          RefChange
	Redo, Published bool
}

func (journal undoJournal) candidate(redo bool) (RefChange, error) {
	i := journal.Cursor - 1
	if redo {
		i = journal.Cursor
	}
	if i < 0 || i >= len(journal.Changes) {
		return RefChange{}, fmt.Errorf("no recorded operation available")
	}
	change := journal.Changes[i]
	if !redo {
		change.Before, change.After = change.After, change.Before
	}
	return change, nil
}

func (a *AppContext) PreviewUndo(ctx context.Context, workspaceID, repoID string, redo bool) (UndoPreview, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return UndoPreview{}, err
	}
	if err := a.Git.CheckUndoState(ctx, repoPath); err != nil {
		return UndoPreview{}, err
	}
	key, err := a.journalKey(ctx, repoPath)
	if err != nil {
		return UndoPreview{}, err
	}
	journal, _, err := a.readJournal(ctx, key)
	if err != nil {
		return UndoPreview{}, err
	}
	change, err := journal.candidate(redo)
	if err != nil {
		return UndoPreview{}, err
	}
	current, err := a.Git.LocalBranchOID(ctx, repoPath, change.Ref)
	if err != nil {
		return UndoPreview{}, err
	}
	if current != change.Before {
		return UndoPreview{}, fmt.Errorf("%s changed since the recorded operation", change.Ref)
	}
	published, err := a.Git.UndoPublished(ctx, repoPath, change.Before, change.After)
	return UndoPreview{Change: change, Redo: redo, Published: published}, err
}

func (a *AppContext) ApplyUndo(ctx context.Context, workspaceID, repoID string, preview UndoPreview) error {
	releaseUndo, err := a.beginUndoMutation()
	if err != nil {
		return err
	}
	defer releaseUndo()

	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	key, err := a.journalKey(ctx, repoPath)
	if err != nil {
		return err
	}
	return a.undoLocks.WithWriteLock(ctx, key, func() error {
		journal, raw, err := a.readJournal(ctx, key)
		if err != nil {
			return err
		}
		change, err := journal.candidate(preview.Redo)
		if err != nil {
			return err
		}
		if change != preview.Change {
			return fmt.Errorf("undo preview expired")
		}
		published, err := a.Git.UndoPublished(ctx, repoPath, change.Before, change.After)
		if err != nil {
			return err
		}
		if published && !preview.Published {
			return fmt.Errorf("remote tracking branches changed; review undo again")
		}
		err = a.Git.MoveForUndo(ctx, repoPath, change.Ref, change.Before, change.After, change.Operation, change.Checkout, change.BranchOnly)
		if err != nil {
			return err
		}
		if preview.Redo {
			journal.Cursor++
			change.Operation = "redo " + change.Operation
		} else {
			journal.Cursor--
			change.Operation = "undo " + change.Operation
		}
		change.At = time.Now().UTC()
		journal.Audit = boundedChanges(journal.Audit, change)
		if err = a.saveJournal(context.WithoutCancel(ctx), key, raw, journal); err != nil {
			return fmt.Errorf("branch moved, could not update journal: %w", err)
		}
		return nil
	})
}

func (a *AppContext) SetUndoObserver(fn func(string, RefChange)) {
	a.undoObserverMu.Lock()
	defer a.undoObserverMu.Unlock()
	a.undoObserver = fn
}
