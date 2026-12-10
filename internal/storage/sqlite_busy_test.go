package storage

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sync/atomic"
	"testing"
	"testing/synctest"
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

func TestIsSQLiteBusyMatchesSnapshotCode(t *testing.T) {
	busy := sqliteBusySnapshotError(t)
	var sqliteErr *sqlite.Error
	if !errors.As(busy, &sqliteErr) {
		t.Fatalf("snapshot error %T %v, want *sqlite.Error", busy, busy)
	}
	if sqliteErr.Code() != sqlite3.SQLITE_BUSY_SNAPSHOT {
		t.Fatalf("code %d (%v), want SQLITE_BUSY_SNAPSHOT (%d)", sqliteErr.Code(), busy, sqlite3.SQLITE_BUSY_SNAPSHOT)
	}
	if !isSQLiteBusy(fmt.Errorf("upgrade: %w", busy)) {
		t.Fatal("wrapped SQLITE_BUSY_SNAPSHOT was not detected")
	}
}

func TestRetrySQLiteBusyCancelDuringFirstWait(t *testing.T) {
	busy := sqliteBusyError(t)
	synctest.Test(t, func(t *testing.T) {
		ctx, cancel := context.WithCancel(t.Context())
		defer cancel()

		var calls atomic.Int32
		done := make(chan error, 1)
		go func() {
			done <- retrySQLiteBusy(ctx, func(context.Context) error {
				calls.Add(1)
				return busy
			})
		}()

		// The first durable block is the backoff timer. Do not advance the clock.
		synctest.Wait()
		if calls.Load() != 1 {
			t.Fatalf("calls = %d while blocked in the first wait, want 1", calls.Load())
		}
		cancel()
		synctest.Wait()
		select {
		case err := <-done:
			if !errors.Is(err, context.Canceled) {
				t.Fatalf("err = %v, want context.Canceled", err)
			}
		default:
			t.Fatal("retry still blocked after cancel")
		}
		if calls.Load() != 1 {
			t.Fatalf("calls = %d, want 1", calls.Load())
		}
	})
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

func TestWaitSQLiteRetryWithCancelledContextAndImmediateTimer(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		ctx, cancel := context.WithCancel(t.Context())
		cancel()
		for range 128 {
			if err := waitSQLiteRetry(ctx, 0); !errors.Is(err, context.Canceled) {
				t.Fatalf("wait err = %v, want context.Canceled", err)
			}
		}
	})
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

func TestConfigureConnCancelsWhileWaitingForConnection(t *testing.T) {
	db := openRawMemory(t)
	conn, err := db.Conn(t.Context())
	if err != nil {
		t.Fatalf("hold connection: %v", err)
	}
	defer func() { _ = conn.Close() }()

	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	done := make(chan error, 1)
	go func() { done <- configureConn(ctx, db, false) }()

	deadline := time.After(5 * time.Second)
	poll := time.NewTicker(time.Millisecond)
	defer poll.Stop()
	for db.Stats().WaitCount == 0 {
		select {
		case <-poll.C:
		case <-deadline:
			t.Fatal("configureConn did not wait for the held connection")
		}
	}
	cancel()
	select {
	case err := <-done:
		if !errors.Is(err, context.Canceled) {
			t.Fatalf("configureConn err = %v, want context.Canceled", err)
		}
	case <-deadline:
		t.Fatal("configureConn stayed blocked after cancellation")
	}
}

func TestSQLiteBusyHelpersAllowNilContext(t *testing.T) {
	var ctx context.Context
	db := openRawMemory(t)
	if err := configureConn(ctx, db, false); err != nil {
		t.Fatalf("configureConn: %v", err)
	}
	if err := retrySQLiteBusy(ctx, func(ctx context.Context) error {
		return ctx.Err()
	}); err != nil {
		t.Fatalf("retrySQLiteBusy: %v", err)
	}
}

func TestOpenAtContextDoesNotCreateDirectoryWhenCancelled(t *testing.T) {
	ctx, cancel := context.WithCancel(t.Context())
	cancel()
	dir := filepath.Join(t.TempDir(), "absent")
	db, err := OpenAtContext(ctx, filepath.Join(dir, "state.db"))
	if db != nil {
		_ = db.Close()
		t.Fatal("OpenAtContext returned a connection after cancellation")
	}
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("OpenAtContext err = %v, want context.Canceled", err)
	}
	if _, err := os.Stat(dir); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("directory should not be created, stat err = %v", err)
	}
}

func sqliteBusySnapshotError(t *testing.T) error {
	t.Helper()
	path := filepath.Join(t.TempDir(), "snapshot.db")

	reader, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatalf("open reader: %v", err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	reader.SetMaxOpenConns(1)
	if _, err := reader.Exec("PRAGMA busy_timeout = 0"); err != nil {
		t.Fatalf("reader busy_timeout: %v", err)
	}
	if _, err := reader.Exec("CREATE TABLE t (id INTEGER)"); err != nil {
		t.Fatalf("create: %v", err)
	}
	if _, err := reader.Exec("INSERT INTO t (id) VALUES (1)"); err != nil {
		t.Fatalf("seed: %v", err)
	}
	var mode string
	if err := reader.QueryRow("PRAGMA journal_mode = WAL").Scan(&mode); err != nil {
		t.Fatalf("journal_mode: %v", err)
	}
	if mode != "wal" {
		t.Fatalf("journal_mode = %q, want wal", mode)
	}

	writer, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatalf("open writer: %v", err)
	}
	t.Cleanup(func() { _ = writer.Close() })
	writer.SetMaxOpenConns(1)
	if _, err := writer.Exec("PRAGMA busy_timeout = 0"); err != nil {
		t.Fatalf("writer busy_timeout: %v", err)
	}

	// modernc.org/sqlite enables extended result codes on open. A deferred
	// read pins a WAL snapshot, and the other connection's commit makes the
	// reader's next write return SQLITE_BUSY_SNAPSHOT.
	tx, err := reader.Begin()
	if err != nil {
		t.Fatalf("begin reader: %v", err)
	}
	t.Cleanup(func() { _ = tx.Rollback() })
	var id int
	if err := tx.QueryRow("SELECT id FROM t").Scan(&id); err != nil {
		t.Fatalf("read snapshot: %v", err)
	}

	write, err := writer.Begin()
	if err != nil {
		t.Fatalf("begin writer: %v", err)
	}
	if _, err := write.Exec("INSERT INTO t (id) VALUES (2)"); err != nil {
		_ = write.Rollback()
		t.Fatalf("writer insert: %v", err)
	}
	if err := write.Commit(); err != nil {
		t.Fatalf("writer commit: %v", err)
	}

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	_, err = tx.ExecContext(ctx, "INSERT INTO t (id) VALUES (3)")
	if err == nil {
		t.Fatal("expected SQLITE_BUSY_SNAPSHOT from the stale reader")
	}
	if errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("stale reader blocked until the deadline: %v", err)
	}
	return err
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
