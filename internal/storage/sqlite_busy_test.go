package storage

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"path/filepath"
	"testing"
	"time"

	"modernc.org/sqlite"
	sqlite3 "modernc.org/sqlite/lib"
)

func TestIsSQLiteBusyUsesResultCode(t *testing.T) {
	busy := sqliteBusyError(t)
	var sqliteErr *sqlite.Error
	if !errors.As(busy, &sqliteErr) {
		t.Fatalf("busy error %T %v, want *sqlite.Error", busy, busy)
	}
	if sqliteErr.Code()&0xff != sqlite3.SQLITE_BUSY {
		t.Fatalf("code %d (%v), want SQLITE_BUSY", sqliteErr.Code(), busy)
	}
	if !isSQLiteBusy(busy) {
		t.Fatalf("isSQLiteBusy(%v) = false", busy)
	}
	if !isSQLiteBusy(fmt.Errorf("journal_mode: %w", busy)) {
		t.Fatal("wrapped SQLITE_BUSY was not detected")
	}

	for _, err := range []error{
		nil,
		errors.New("SQLITE_BUSY"),
		errors.New("database is locked"),
		errors.New("The database file is locked (SQLITE_BUSY)"),
	} {
		if isSQLiteBusy(err) {
			t.Fatalf("isSQLiteBusy(%v) = true, want false", err)
		}
	}

	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatalf("open: %v", err)
	}
	t.Cleanup(func() { _ = db.Close() })
	_, err = db.Exec("THIS IS NOT SQL")
	if err == nil {
		t.Fatal("expected a sqlite syntax error")
	}
	if isSQLiteBusy(err) {
		t.Fatalf("syntax error treated as busy: %v", err)
	}
}

func TestRetrySQLiteBusyStopsWhenContextEnds(t *testing.T) {
	busy := sqliteBusyError(t)

	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	calls := 0
	err := retrySQLiteBusy(ctx, func(context.Context) error {
		calls++
		return nil
	})
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("err = %v, want context.Canceled", err)
	}
	if calls != 0 {
		t.Fatalf("op calls = %d, want 0 when the context is already cancelled", calls)
	}

	start := time.Now()
	err = waitSQLiteRetry(ctx, 5*time.Second)
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("wait err = %v, want context.Canceled", err)
	}
	if elapsed := time.Since(start); elapsed > 200*time.Millisecond {
		t.Fatalf("cancelled wait took %s", elapsed)
	}

	deadline, stop := context.WithTimeout(context.Background(), 40*time.Millisecond)
	defer stop()
	calls = 0
	start = time.Now()
	err = retrySQLiteBusy(deadline, func(context.Context) error {
		calls++
		return busy
	})
	elapsed := time.Since(start)
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("err = %v, want context.DeadlineExceeded", err)
	}
	if calls < 1 || calls >= 20 {
		t.Fatalf("op calls = %d, want the retry to start and then stop", calls)
	}
	if elapsed > time.Second {
		t.Fatalf("retry took %s after the deadline", elapsed)
	}
}

func TestRetrySQLiteBusyIgnoresBusyText(t *testing.T) {
	calls := 0
	err := retrySQLiteBusy(context.Background(), func(context.Context) error {
		calls++
		return errors.New("SQLITE_BUSY: database is locked")
	})
	if calls != 1 {
		t.Fatalf("op calls = %d, want 1", calls)
	}
	if err == nil || isSQLiteBusy(err) {
		t.Fatalf("err = %v, want the original non-busy error", err)
	}
}

func TestRetrySQLiteBusySucceedsAfterBusy(t *testing.T) {
	busy := sqliteBusyError(t)
	calls := 0
	err := retrySQLiteBusy(context.Background(), func(context.Context) error {
		calls++
		if calls == 1 {
			return busy
		}
		return nil
	})
	if err != nil {
		t.Fatalf("retry: %v", err)
	}
	if calls != 2 {
		t.Fatalf("op calls = %d, want 2", calls)
	}
}

func TestConfigureConnReturnsCancelledContext(t *testing.T) {
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatalf("open: %v", err)
	}
	t.Cleanup(func() { _ = db.Close() })
	db.SetMaxOpenConns(1)

	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	err = configureConn(ctx, db, true)
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("configureConn err = %v, want context.Canceled", err)
	}
}

func sqliteBusyError(t *testing.T) error {
	t.Helper()
	dir := t.TempDir()
	path := filepath.Join(dir, "busy.db")

	hold, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatalf("open holder: %v", err)
	}
	t.Cleanup(func() { _ = hold.Close() })
	hold.SetMaxOpenConns(1)
	if _, err := hold.Exec("CREATE TABLE t (id INTEGER)"); err != nil {
		t.Fatalf("create: %v", err)
	}
	if _, err := hold.Exec("PRAGMA busy_timeout = 0"); err != nil {
		t.Fatalf("holder busy_timeout: %v", err)
	}
	if _, err := hold.Exec("BEGIN EXCLUSIVE"); err != nil {
		t.Fatalf("begin exclusive: %v", err)
	}
	t.Cleanup(func() { _, _ = hold.Exec("ROLLBACK") })
	if _, err := hold.Exec("INSERT INTO t (id) VALUES (1)"); err != nil {
		t.Fatalf("insert holder: %v", err)
	}

	other, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatalf("open other: %v", err)
	}
	t.Cleanup(func() { _ = other.Close() })
	other.SetMaxOpenConns(1)
	if _, err := other.Exec("PRAGMA busy_timeout = 0"); err != nil {
		t.Fatalf("other busy_timeout: %v", err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	_, err = other.ExecContext(ctx, "INSERT INTO t (id) VALUES (2)")
	if err == nil {
		t.Fatal("expected SQLITE_BUSY from the second writer")
	}
	if errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("second writer blocked until the deadline: %v", err)
	}
	return err
}
