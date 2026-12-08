package storage

import (
	"context"
	"testing"
)

func memoryAppSettingsRepo(t *testing.T) *SQLiteAppSettingsRepo {
	t.Helper()
	repo, err := OpenAppSettingsInMemory()
	if err != nil {
		t.Fatalf("OpenAppSettingsInMemory: %v", err)
	}
	t.Cleanup(func() { _ = repo.Close() })
	return repo
}

func TestMissingKeyIsNone(t *testing.T) {
	repo := memoryAppSettingsRepo(t)
	_, ok, err := repo.Get(context.Background(), "proxy")
	if err != nil {
		t.Fatalf("Get: %v", err)
	}
	if ok {
		t.Fatal("expected missing key to return ok=false")
	}
}

func TestSetThenGetRoundtripsAndOverwrites(t *testing.T) {
	repo := memoryAppSettingsRepo(t)
	ctx := context.Background()

	if err := repo.Set(ctx, "proxy", `{"mode":"manual"}`); err != nil {
		t.Fatalf("Set 1: %v", err)
	}
	if err := repo.Set(ctx, "proxy", `{"mode":"off"}`); err != nil {
		t.Fatalf("Set 2: %v", err)
	}
	val, ok, err := repo.Get(ctx, "proxy")
	if err != nil {
		t.Fatalf("Get: %v", err)
	}
	if !ok || val != `{"mode":"off"}` {
		t.Fatalf("got (%q, %v), want (%q, true)", val, ok, `{"mode":"off"}`)
	}
}

func TestCompareAndSetBehavior(t *testing.T) {
	repo := memoryAppSettingsRepo(t)
	ctx := context.Background()
	key := "gitwave.ai.providers"

	// Absent -> insert when expected is nil.
	updated, err := repo.CompareAndSet(ctx, key, nil, `{"v":1}`)
	if err != nil {
		t.Fatalf("CAS insert: %v", err)
	}
	if !updated {
		t.Fatal("expected CAS insert to succeed")
	}

	// Absent expectation fails once row exists.
	updated, err = repo.CompareAndSet(ctx, key, nil, `{"v":99}`)
	if err != nil {
		t.Fatalf("CAS duplicate insert: %v", err)
	}
	if updated {
		t.Fatal("expected CAS with nil expected to fail when key exists")
	}

	// Matching expected updates row.
	v1 := `{"v":1}`
	updated, err = repo.CompareAndSet(ctx, key, &v1, `{"v":2}`)
	if err != nil {
		t.Fatalf("CAS update: %v", err)
	}
	if !updated {
		t.Fatal("expected CAS update to succeed")
	}

	// Stale expected does not mutate row.
	updated, err = repo.CompareAndSet(ctx, key, &v1, `{"v":3}`)
	if err != nil {
		t.Fatalf("CAS stale: %v", err)
	}
	if updated {
		t.Fatal("expected stale CAS to return false")
	}

	got, ok, err := repo.Get(ctx, key)
	if err != nil || !ok || got != `{"v":2}` {
		t.Fatalf("got (%q, %v, %v), want v2", got, ok, err)
	}

	if err := repo.Delete(ctx, key); err != nil {
		t.Fatalf("Delete: %v", err)
	}
	_, ok, err = repo.Get(ctx, key)
	if err != nil || ok {
		t.Fatalf("expected deleted key absent, got (%v, %v)", ok, err)
	}
}
