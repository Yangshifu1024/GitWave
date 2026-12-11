package batch

import (
	"context"
	"errors"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestPoolDrainsOversizeAndEvictsOnlyIdleEntries(t *testing.T) {
	dir := t.TempDir()
	cmd := exec.Command("git", "init", "-q", dir)
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git init: %s %v", out, err)
	}
	write := exec.Command("git", "-C", dir, "hash-object", "-w", "--stdin")
	write.Stdin = strings.NewReader("payload")
	raw, err := write.Output()
	if err != nil {
		t.Fatal(err)
	}
	oid := strings.TrimSpace(string(raw))
	p := NewCatFilePool("git", time.Hour)
	t.Cleanup(func() {
		if err := p.Close(); err != nil {
			t.Error(err)
		}
	})
	_, hdr, err := p.Read(t.Context(), dir, oid, 2)
	if !errors.Is(err, ErrObjectTooLarge) || hdr.Size != 7 {
		t.Fatalf("oversize %v %v", hdr, err)
	}
	entry := p.repos[filepath.Clean(dir)]
	child := entry.readers[0].cmd
	if child == nil || entry.check.cmd != nil {
		t.Fatal("bounded read started check or discarded batch")
	}
	data, _, err := p.Read(t.Context(), dir, oid, 7)
	if err != nil || string(data) != "payload" || entry.readers[0].cmd != child {
		t.Fatal("reader not reused", err)
	}
	// Occupy the first pipe as a slow object read would; metadata and a second
	// bounded read must still complete without using that pipe.
	entry.readers[0].slot <- struct{}{}
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	_, err = p.Check(ctx, dir, oid)
	if err != nil {
		t.Fatal(err)
	}
	_, _, err = p.Read(ctx, dir, oid, 7)
	<-entry.readers[0].slot
	if err != nil || entry.readers[1].cmd == nil {
		t.Fatal("concurrent reader unavailable", err)
	}
	lease, err := p.entryFor(dir)
	if err != nil {
		t.Fatal(err)
	}
	later := time.Now().Add(2 * time.Hour)
	p.evictIdle(later)
	if len(p.repos) != 1 {
		t.Fatal("active lease evicted")
	}
	p.release(lease)
	p.evictIdle(later)
	if len(p.repos) != 0 || entry.readers[0].cmd != nil || entry.check.cmd != nil || entry.readers[1].cmd != nil {
		t.Fatal("idle pool retained entry or process")
	}
}
