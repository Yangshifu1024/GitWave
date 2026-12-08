package version

import "testing"

func TestVersionDisplayAndBuildMetadata(t *testing.T) {
	origVer, origCommit, origTime := Version, Commit, BuildTime
	t.Cleanup(func() {
		Version, Commit, BuildTime = origVer, origCommit, origTime
	})

	Version = "2.0.0"
	if got := Display(); got != "v2.0.0" {
		t.Fatalf("Display() = %q, want v2.0.0", got)
	}

	Commit = "1234567890abcdef"
	if got := CommitDisplay(); got != "1234567" {
		t.Fatalf("CommitDisplay() truncation = %q, want 1234567", got)
	}

	Commit = "abc1234"
	if got := CommitDisplay(); got != "abc1234" {
		t.Fatalf("CommitDisplay() short = %q, want abc1234", got)
	}

	Commit = ""
	if got := CommitDisplay(); got == "" {
		t.Fatal("CommitDisplay() fallback should not be empty")
	}

	BuildTime = "2026-12-09T00:45:00+08:00"
	if got := BuildTimeDisplay(); got != "2026-12-08 16:45:00 UTC" {
		t.Fatalf("BuildTimeDisplay() RFC3339 = %q, want 2026-12-08 16:45:00 UTC", got)
	}

	BuildTime = "custom-build-date"
	if got := BuildTimeDisplay(); got != "custom-build-date" {
		t.Fatalf("BuildTimeDisplay() raw = %q, want custom-build-date", got)
	}

	BuildTime = ""
	if got := BuildTimeDisplay(); got == "" {
		t.Fatal("BuildTimeDisplay() fallback should not be empty")
	}
}
