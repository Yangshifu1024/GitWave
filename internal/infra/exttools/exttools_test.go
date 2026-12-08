package exttools

import "testing"

func TestDetectTerminalsAndEditorsMetadata(t *testing.T) {
	reg := NewRegistry()
	terms := reg.DetectTerminals()
	eds := reg.DetectEditors()

	if len(terms) == 0 || len(eds) == 0 {
		t.Fatalf("expected non-empty candidates, got terms=%d eds=%d", len(terms), len(eds))
	}

	seenTerm := make(map[string]bool, len(terms))
	for _, info := range terms {
		if info.ID == "" || info.Name == "" {
			t.Fatalf("terminal candidate missing ID or Name: %+v", info)
		}
		if seenTerm[info.ID] {
			t.Fatalf("duplicate terminal candidate ID %q", info.ID)
		}
		seenTerm[info.ID] = true
	}

	for _, required := range []string{"git-bash", "cmd", "wt", "pwsh"} {
		if !seenTerm[required] {
			t.Errorf("expected Windows/cross-platform terminal candidate %q in DetectTerminals()", required)
		}
	}

	seenEd := make(map[string]bool, len(eds))
	for _, info := range eds {
		if info.ID == "" || info.Name == "" {
			t.Fatalf("editor candidate missing ID or Name: %+v", info)
		}
		if seenEd[info.ID] {
			t.Fatalf("duplicate editor candidate ID %q", info.ID)
		}
		seenEd[info.ID] = true
	}
}
