package workbench

import (
	"fmt"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func strPtr(s string) *string { return &s }

func makeTestRepos(prefix string, count int) []domain.RepoRef {
	repos := make([]domain.RepoRef, 0, count)
	for i := 1; i <= count; i++ {
		name := fmt.Sprintf("%s-%02d", prefix, i)
		repos = append(repos, domain.RepoRef{
			ID:          fmt.Sprintf("repo-%02d", i),
			WorkspaceID: "ws-1",
			Path:        "/work/" + name,
			Status:      domain.RepoStatusActive,
		})
	}
	return repos
}

func assertCleanSignals(t *testing.T, tt *ui.Tester) {
	t.Helper()
	for _, loc := range tt.Untracked() {
		if !strings.Contains(loc, "github.com/egoist/mygo") {
			t.Errorf("untracked signal read in GitWave code: %s", loc)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestFilterWorkspaceRepos(t *testing.T) {
	repos := []domain.RepoRef{
		{ID: "1", Path: "/work/billing/core-api"},
		{ID: "2", Path: "/work/platform/billing-worker"},
		{ID: "3", Path: "/work/misc/service-x", Nickname: strPtr("Billing Console")},
		{ID: "4", Path: "/work/mobile/ios-app"},
	}

	if got := filterWorkspaceRepos(repos, "   "); len(got) != 4 {
		t.Fatalf("empty query len = %d, want 4", len(got))
	}

	// Name/nickname matches rank ahead of path-only matches, preserving workspace order within each tier.
	got := filterWorkspaceRepos(repos, "BILLING")
	wantIDs := []string{"2", "3", "1"}
	if len(got) != len(wantIDs) {
		t.Fatalf("query BILLING len = %d, want %d (%+v)", len(got), len(wantIDs), got)
	}
	for i, want := range wantIDs {
		if got[i].ID != want {
			t.Fatalf("query BILLING[%d] = %q, want %q", i, got[i].ID, want)
		}
	}

	// Multi-word AND matching across basename and nickname/path.
	got = filterWorkspaceRepos(repos, "billing service")
	if len(got) != 1 || got[0].ID != "3" {
		t.Fatalf("query 'billing service' = %+v, want [id=3]", got)
	}

	got = filterWorkspaceRepos(repos, "work core")
	if len(got) != 1 || got[0].ID != "1" {
		t.Fatalf("query 'work core' = %+v, want [id=1]", got)
	}

	if got := filterWorkspaceRepos(repos, "nonexistent"); len(got) != 0 {
		t.Fatalf("expected no matches, got %+v", got)
	}
}

func TestSidebarReposSplitLimits(t *testing.T) {
	for _, tc := range []struct {
		total     int
		hasSearch bool
		wantMin   float32
		wantMax   float32
	}{
		{total: 4, hasSearch: false, wantMin: 130, wantMax: 162},
		{total: 5, hasSearch: false, wantMin: 130, wantMax: 190},
		{total: 6, hasSearch: true, wantMin: 166, wantMax: 254},
		{total: 12, hasSearch: true, wantMin: 166, wantMax: 422},
		{total: 20, hasSearch: true, wantMin: 166, wantMax: 646},
	} {
		gotMin, gotMax := sidebarReposSplitLimits(tc.total, tc.hasSearch)
		if gotMin != tc.wantMin || gotMax != tc.wantMax {
			t.Errorf("sidebarReposSplitLimits(%d, %v) = (%v, %v), want (%v, %v)",
				tc.total, tc.hasSearch, gotMin, gotMax, tc.wantMin, tc.wantMax)
		}
	}
}

func TestNavigatorRepoListHeightAndFilterHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	smallWS := &domain.Workspace{
		ID:    "ws-small",
		Name:  "Small WS",
		Repos: makeTestRepos("small", 2),
	}
	st.Workspaces.Set([]domain.WorkspaceSummary{{ID: smallWS.ID, Name: smallWS.Name}})
	st.ActiveWorkspace.Set(smallWS)
	st.ActiveRepoID.Set(smallWS.Repos[0].ID)

	tt := ui.NewTester(View(st), 1200, 800)
	t.Cleanup(tt.Close)
	tt.Frame()

	// Small workspace (2 repos): badge shows 2, filter field hidden, History sits tightly below repos.
	if !tt.HasText("2") {
		t.Fatalf("expected repo count badge '2', texts=%q", tt.Texts())
	}
	if _, ok := tt.Find("Filter repositories"); ok {
		t.Fatalf("did not expect filter field for 2 repos, texts=%q", tt.Texts())
	}
	r2Rect, ok := tt.Find("small-02")
	if !ok {
		t.Fatalf("expected small-02 visible, texts=%q", tt.Texts())
	}
	histRect, ok := tt.Find("History")
	if !ok {
		t.Fatalf("expected History button visible, texts=%q", tt.Texts())
	}
	if gap := histRect.Y - (r2Rect.Y + r2Rect.H); gap > 40 {
		t.Fatalf("expected History tightly below 2 repos without dead space, gap=%.1f (repo=%+v hist=%+v)", gap, r2Rect, histRect)
	}

	// Empty workspace hides count badge and filter field.
	st.ActiveWorkspace.Set(&domain.Workspace{ID: "ws-empty", Name: "Empty WS"})
	st.ActiveRepoID.Set("")
	tt.Frame()
	if !tt.HasText("Add a repository to get started") {
		t.Fatalf("expected add-repository hint for empty workspace, texts=%q", tt.Texts())
	}
	if _, ok := tt.Find("Filter repositories"); ok {
		t.Fatalf("did not expect filter field for 0 repos, texts=%q", tt.Texts())
	}

	// 4 and 5 repos enable split layout without showing the filter or overwriting SidebarReposPct.
	st.Layout.SidebarReposPct.Set(65)
	ws5 := &domain.Workspace{ID: "ws-5", Name: "Five WS", Repos: makeTestRepos("five", 5)}
	st.ActiveWorkspace.Set(ws5)
	st.ActiveRepoID.Set(ws5.Repos[0].ID)
	tt.Frame()
	if _, ok := tt.Find("Filter repositories"); ok {
		t.Fatalf("did not expect filter field for 5 repos, texts=%q", tt.Texts())
	}
	if got := st.Layout.SidebarReposPct.Peek(); got != 65 {
		t.Fatalf("expected SidebarReposPct preserved when clamped for 5 repos, got %v", got)
	}
	st.Layout.SidebarReposPct.Set(38)

	// Switch to 6 repos: filter field appears automatically at threshold.
	ws6 := &domain.Workspace{ID: "ws-6", Name: "Six WS", Repos: makeTestRepos("six", 6)}
	st.ActiveWorkspace.Set(ws6)
	st.ActiveRepoID.Set(ws6.Repos[0].ID)
	tt.Frame()
	if _, ok := tt.Find("Filter repositories"); !ok {
		t.Fatalf("expected filter field for 6 repos, texts=%q", tt.Texts())
	}

	// Switch to large workspace (12 repos).
	largeRepos := makeTestRepos("service", 12)
	largeRepos[9].Nickname = strPtr("Payments Gateway")
	largeWS := &domain.Workspace{
		ID:    "ws-large",
		Name:  "Large WS",
		Repos: largeRepos,
	}
	st.ActiveWorkspace.Set(largeWS)
	st.ActiveRepoID.Set(largeRepos[0].ID)
	tt.Frame()

	if !tt.HasText("12") {
		t.Fatalf("expected repo count badge '12', texts=%q", tt.Texts())
	}
	if _, ok := tt.Find("Filter repositories"); !ok {
		t.Fatalf("expected filter field for 12 repos, texts=%q", tt.Texts())
	}

	visibleCount := 0
	for _, repo := range largeRepos {
		if tt.HasText(repoDisplayName(repo)) {
			visibleCount++
		}
	}
	if visibleCount < 7 {
		t.Fatalf("expected at least 7 repos visible by default in 800px window, got %d (texts=%q)", visibleCount, tt.Texts())
	}

	// Focus filter field, type query, verify live filtering, focus retention, and ActiveRepoID stability.
	if err := tt.Click("Filter repositories"); err != nil {
		t.Fatalf("click filter field: %v", err)
	}
	tt.Frame()
	if active, _ := tt.TextInputActive(); !active {
		t.Fatal("expected filter SearchField focused after click")
	}
	tt.Type("pay")
	tt.Frame()
	if got := st.SidebarRepoFilter.Peek(); got != "pay" {
		t.Fatalf("SidebarRepoFilter = %q, want %q", got, "pay")
	}
	if active, _ := tt.TextInputActive(); !active {
		t.Fatal("expected filter SearchField to retain focus while typing")
	}
	if !tt.HasText("1/12") || !tt.HasText("Payments Gateway") {
		t.Fatalf("expected badge 1/12 and Payments Gateway, texts=%q", tt.Texts())
	}
	if got := st.ActiveRepoID.Peek(); got != largeRepos[0].ID {
		t.Fatalf("filtering should not change ActiveRepoID before Enter/click, got %q", got)
	}

	// Enter selects the first matching repository.
	tt.Key(0, ui.KeyEnter)
	tt.Frame()
	if got := st.ActiveRepoID.Peek(); got != largeRepos[9].ID {
		t.Fatalf("Enter in filter should select first match %q, got %q", largeRepos[9].ID, got)
	}

	// Non-matching query displays dedicated empty state instead of "Add a repository to get started".
	tt.Type("zzz")
	tt.Frame()
	if !tt.HasText("0/12") || !tt.HasText("No matching repositories") || !tt.HasText("Clear filter") {
		t.Fatalf("expected no-match empty state, texts=%q", tt.Texts())
	}
	if tt.HasText("Add a repository to get started") {
		t.Fatal("must not show add-repository empty state while filter yields zero matches")
	}

	// Clicking Clear filter restores full list and reveals the previously selected off-screen repo.
	if err := tt.Click("Clear filter"); err != nil {
		t.Fatalf("click Clear filter: %v", err)
	}
	tt.Frame()
	tt.Frame()
	if got := st.SidebarRepoFilter.Peek(); got != "" {
		t.Fatalf("expected empty filter after Clear filter, got %q", got)
	}
	if !tt.HasText("12") || !tt.HasText("Payments Gateway") {
		t.Fatalf("expected count badge restored to '12' and Payments Gateway revealed, texts=%q", tt.Texts())
	}

	// Escape clears non-empty filter query and restores badge and active repo visibility.
	if err := tt.Click("Filter repositories"); err != nil {
		t.Fatalf("refocus filter field: %v", err)
	}
	tt.Type("service-02")
	tt.Frame()
	if !tt.HasText("1/12") {
		t.Fatalf("expected 1/12 before Escape, texts=%q", tt.Texts())
	}
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	tt.Frame()
	if got := st.SidebarRepoFilter.Peek(); got != "" {
		t.Fatalf("expected Escape to clear filter, got %q", got)
	}
	if !tt.HasText("12") || !tt.HasText("Payments Gateway") {
		t.Fatalf("expected badge '12' and Payments Gateway revealed after Escape, texts=%q", tt.Texts())
	}

	// Expanding SidebarReposPct shows >= 10 repos while keeping History and Changes visible.
	st.Layout.SidebarReposPct.Set(65)
	tt.Frame()
	expandedVisible := 0
	for _, repo := range largeRepos {
		if tt.HasText(repoDisplayName(repo)) {
			expandedVisible++
		}
	}
	if expandedVisible < 10 {
		t.Fatalf("expected at least 10 repos visible when SidebarReposPct=65, got %d (texts=%q)", expandedVisible, tt.Texts())
	}
	if !tt.HasText("History") || !tt.HasText("Changes") {
		t.Fatalf("expected History and Changes still visible after expanding repo list, texts=%q", tt.Texts())
	}

	assertCleanSignals(t, tt)
}

func TestCommandPaletteSwitchRepositoryHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	repos := makeTestRepos("app", 8)
	repos[5].Nickname = strPtr("Order Engine")
	repos[6].Path = "/clients/acme/billing-api"
	ws := &domain.Workspace{
		ID:    "ws-1",
		Name:  "Main WS",
		Repos: repos,
	}
	st.Workspaces.Set([]domain.WorkspaceSummary{{ID: ws.ID, Name: ws.Name}})
	st.ActiveWorkspace.Set(ws)
	st.ActiveRepoID.Set(repos[0].ID)

	tt := ui.NewTester(View(st), 1200, 800)
	t.Cleanup(tt.Close)
	tt.Frame()

	// Switch by nickname via Cmd+K + Enter.
	tt.Key(ui.Cmd, ui.KeyK)
	tt.Frame()
	if !st.CommandPalette.Peek() {
		t.Fatal("expected Command Palette open after Cmd+K")
	}
	tt.Type("Order Engine")
	tt.Frame()
	if !tt.HasText("Switch Repository: Order Engine") {
		t.Fatalf("expected Order Engine in palette results, texts=%q", tt.Texts())
	}
	tt.Key(0, ui.KeyEnter)
	tt.Frame()
	if got := st.ActiveRepoID.Peek(); got != repos[5].ID {
		t.Fatalf("ActiveRepoID after palette nickname switch = %q, want %q", got, repos[5].ID)
	}
	if st.CommandPalette.Peek() {
		t.Fatal("expected Command Palette closed after choosing repository")
	}

	// Switch by parent path segment via Cmd+K + Enter.
	tt.Key(ui.Cmd, ui.KeyK)
	tt.Frame()
	tt.Type("acme billing")
	tt.Frame()
	if !tt.HasText("Switch Repository: billing-api") {
		t.Fatalf("expected billing-api in palette results for path search, texts=%q", tt.Texts())
	}
	tt.Key(0, ui.KeyEnter)
	tt.Frame()
	if got := st.ActiveRepoID.Peek(); got != repos[6].ID {
		t.Fatalf("ActiveRepoID after palette path switch = %q, want %q", got, repos[6].ID)
	}

	// Unmatched natural-language queries still surface Ask AI as the fallback entry.
	tt.Key(ui.Cmd, ui.KeyK)
	tt.Frame()
	tt.Type("summarize recent changes")
	tt.Frame()
	if !tt.HasText("Ask AI") || !tt.HasText("AI Command Intent · summarize recent changes") {
		t.Fatalf("expected Ask AI fallback item with query detail for unmatched query, texts=%q", tt.Texts())
	}
	tt.Key(0, ui.KeyEscape)
	tt.Frame()

	assertCleanSignals(t, tt)
}
