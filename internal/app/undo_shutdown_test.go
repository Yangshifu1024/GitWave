package app_test

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/storage"
)

type blockedJournalStore struct {
	storage.AppSettingsRepository
	entered chan struct{}
	resume  chan struct{}
	once    sync.Once
}

func (s *blockedJournalStore) CompareAndSet(ctx context.Context, key string, previous *string, value string) (bool, error) {
	if strings.HasPrefix(key, "undo.") {
		s.once.Do(func() { close(s.entered); <-s.resume })
	}
	return s.AppSettingsRepository.CompareAndSet(ctx, key, previous, value)
}

func TestShutdownDrainsUndoJournal(t *testing.T) {
	a := setupTestApp(t)
	ctx := t.Context()
	ws, err := a.CreateWorkspace(ctx, "undo")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	repo, err := a.InitRepo(ctx, ws.ID, dir)
	if err != nil {
		t.Fatal(err)
	}
	runGit(t, dir, "config", "user.name", "Test")
	runGit(t, dir, "config", "user.email", "test@example.invalid")
	if err := os.WriteFile(filepath.Join(dir, "file"), []byte("text"), 0600); err != nil {
		t.Fatal(err)
	}
	runGit(t, dir, "add", "file")
	store := &blockedJournalStore{AppSettingsRepository: a.Settings, entered: make(chan struct{}), resume: make(chan struct{})}
	a.Settings = store
	release := sync.OnceFunc(func() { close(store.resume) })
	defer release()
	commitDone := make(chan error, 1)
	go func() { _, err := a.Commit(ctx, ws.ID, repo.ID, "base"); commitDone <- err }()
	select {
	case <-store.entered:
	case err := <-commitDone:
		t.Fatalf("commit returned before journal write: %v", err)
	case <-time.After(10 * time.Second):
		t.Fatal("journal write did not start")
	}
	closeDone := make(chan error, 1)
	go func() { closeDone <- a.Close() }()
	deadline := time.Now().Add(5 * time.Second)
	for !a.UndoClosing() {
		if time.Now().After(deadline) {
			t.Fatal("shutdown did not start")
		}
		time.Sleep(time.Millisecond)
	}
	select {
	case err := <-closeDone:
		t.Fatalf("Close returned before journal persisted: %v", err)
	default:
	}
	if _, err := a.Commit(ctx, ws.ID, repo.ID, "late"); !errors.Is(err, context.Canceled) {
		t.Fatalf("new commit during shutdown: %v", err)
	}
	release()
	if err := <-commitDone; err != nil {
		t.Fatal(err)
	}
	if err := <-closeDone; err != nil {
		t.Fatal(err)
	}
	// Reopen against the same repositories as the next application instance.
	next, err := app.NewAppContext(app.Options{Workspaces: a.Workspaces, Settings: store.AppSettingsRepository})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if err := next.Close(); err != nil {
			t.Error(err)
		}
	})
	preview, err := next.PreviewUndo(ctx, ws.ID, repo.ID, false)
	if err != nil || preview.Change.Operation != "commit" {
		t.Fatalf("reopened undo journal: %+v, %v", preview, err)
	}
}
