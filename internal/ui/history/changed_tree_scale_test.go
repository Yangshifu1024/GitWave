package history

import (
	"fmt"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func TestLargeCommitTreeMountsOnlyViewportRows(t *testing.T) {
	for _, flat := range []bool{false, true} {
		t.Run(fmt.Sprintf("flat=%t", flat), func(t *testing.T) {
			st := state.NewAppState(nil, nil, nil)
			rs := st.RepoState("repo")
			files := make([]domain.FileSummary, 100_000)
			for i := range files {
				path := fmt.Sprintf("file%06d", i)
				if !flat {
					path = fmt.Sprintf("dir%03d/%s", i/1000, path)
				}
				files[i] = domain.FileSummary{Path: path, Kind: domain.FileStatusModified}
			}
			details := &domain.CommitDetails{Files: files}
			tt := ui.NewTester(func() { renderChangedFilesTree(st, rs, details) }, 960, 520)
			defer tt.Close()
			visibleFiles := func() []string {
				var names []string
				for _, label := range tt.Texts() {
					if strings.HasPrefix(label, "file0") {
						names = append(names, label)
					}
				}
				return names
			}
			assertBounded := func() {
				t.Helper()
				files := visibleFiles()
				if len(files) == 0 || len(files) > 100 {
					t.Fatalf("expected a viewport of files, mounted %d", len(files))
				}
			}
			assertBounded()
			if !flat {
				if err := tt.Click("Expand all folders"); err != nil {
					t.Fatal(err)
				}
				tt.Frame()
				assertBounded()
			}
			tt.Scroll(ui.Point{X: 200, Y: 250}, 0, 10_000)
			tt.Frame()
			assertBounded()
			if tt.HasExactText("file000000") {
				t.Fatal("first row remains mounted after scrolling")
			}
			if !flat {
				if err := tt.Click("Collapse all folders"); err != nil {
					t.Fatal(err)
				}
				tt.Frame()
				if got := visibleFiles(); len(got) != 0 {
					t.Fatalf("collapsed tree contains %d file rows", len(got))
				}
			}
		})
	}
}
