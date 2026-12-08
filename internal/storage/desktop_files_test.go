package storage

import (
	"os"
	"path/filepath"
	"testing"
)

func TestExportRechecksNewAndReviewedDestinations(t *testing.T) {
	dir := t.TempDir()
	file := filepath.Join(dir, "workspace.json")

	vacant, err := PrepareWorkspaceExport(file, nil)
	if err != nil {
		t.Fatalf("PrepareWorkspaceExport vacant: %v", err)
	}
	if vacant.ReplacesFile() {
		t.Fatal("expected vacant export not to replace file")
	}
	if err := os.WriteFile(file, []byte("created after inspection"), 0o644); err != nil {
		t.Fatalf("write: %v", err)
	}
	if err := vacant.Publish("transfer"); err == nil {
		t.Fatal("expected vacant publish to fail when file appeared concurrently")
	}
	content, _ := os.ReadFile(file)
	if string(content) != "created after inspection" {
		t.Fatalf("unexpected content: %q", string(content))
	}

	existing, err := PrepareWorkspaceExport(file, nil)
	if err != nil {
		t.Fatalf("PrepareWorkspaceExport existing: %v", err)
	}
	if !existing.ReplacesFile() {
		t.Fatal("expected existing export to report ReplacesFile=true")
	}
	if err := os.WriteFile(file, []byte("edited later"), 0o644); err != nil {
		t.Fatalf("write 2: %v", err)
	}
	if err := existing.Publish("transfer"); err == nil {
		t.Fatal("expected existing publish to fail after concurrent edit")
	}
	content, _ = os.ReadFile(file)
	if string(content) != "edited later" {
		t.Fatalf("unexpected content: %q", string(content))
	}

	reviewed, err := PrepareWorkspaceExport(file, nil)
	if err != nil {
		t.Fatalf("PrepareWorkspaceExport reviewed: %v", err)
	}
	if err := reviewed.Publish("reviewed transfer"); err != nil {
		t.Fatalf("Publish reviewed: %v", err)
	}
	content, _ = os.ReadFile(file)
	if string(content) != "reviewed transfer" {
		t.Fatalf("got %q, want %q", string(content), "reviewed transfer")
	}
}

func TestWorkspaceTransferFilenameSanitizesReservedAndIllegalNames(t *testing.T) {
	if got := WorkspaceTransferFilename(`CON`); got != `_CON.gitwave-workspace.json` {
		t.Fatalf("got %q", got)
	}
	if got := WorkspaceTransferFilename(`a/b:c*`); got != `a_b_c_.gitwave-workspace.json` {
		t.Fatalf("got %q", got)
	}
	if got := WorkspaceTransferFilename(`... `); got != `workspace.gitwave-workspace.json` {
		t.Fatalf("got %q", got)
	}
}
