package workbench

import (
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

const (
	repoRowHeight         float32 = 28
	repoListVerticalPad   float32 = 8
	repoHeaderHeight      float32 = 38
	repoSearchBarHeight   float32 = 36
	repoSplitThreshold            = 4
	sidebarLowerMinHeight float32 = 180
)

func defaultSidebarReposPct() float32 {
	_, initial, _ := domain.DividerSidebarRepos.Limits()
	return initial * 100
}

func repoDisplayName(repo domain.RepoRef) string {
	if repo.Nickname != nil && *repo.Nickname != "" {
		return *repo.Nickname
	}
	return filepath.Base(repo.Path)
}

func matchesAllTerms(haystack string, terms []string) bool {
	for _, term := range terms {
		if !strings.Contains(haystack, term) {
			return false
		}
	}
	return true
}

// filterWorkspaceRepos filters workspace repositories by case-insensitive multi-word AND matching
// across display name, folder basename, and full path. Name matches are ranked ahead of path-only
// matches while preserving workspace order within each tier.
func filterWorkspaceRepos(repos []domain.RepoRef, query string) []domain.RepoRef {
	terms := strings.Fields(strings.ToLower(query))
	if len(terms) == 0 {
		return repos
	}

	var nameMatches []domain.RepoRef
	var pathMatches []domain.RepoRef
	for _, repo := range repos {
		display := repoDisplayName(repo)
		base := filepath.Base(repo.Path)
		nameText := display
		if base != display {
			nameText += " " + base
		}
		nameHaystack := strings.ToLower(nameText)
		pathHaystack := strings.ToLower(repo.Path)
		combined := nameHaystack + " " + pathHaystack
		if !matchesAllTerms(combined, terms) {
			continue
		}
		if matchesAllTerms(nameHaystack, terms) {
			nameMatches = append(nameMatches, repo)
		} else {
			pathMatches = append(pathMatches, repo)
		}
	}
	return append(nameMatches, pathMatches...)
}

// sidebarReposSplitLimits computes (FirstMin, FirstMax) heights in DIPs for the vertical split
// between the Repositories pane and the lower sidebar pane based on the total workspace repo count.
func sidebarReposSplitLimits(totalRepos int, hasSearch bool) (firstMin, firstMax float32) {
	chromeH := repoHeaderHeight
	if hasSearch {
		chromeH += repoSearchBarHeight
	}
	minRows := min(totalRepos, 3)
	if totalRepos > 0 && minRows < 1 {
		minRows = 1
	}
	firstMin = chromeH + float32(minRows)*repoRowHeight + repoListVerticalPad
	naturalH := chromeH + float32(totalRepos)*repoRowHeight + repoListVerticalPad + 4
	firstMax = max(naturalH, firstMin)
	return firstMin, firstMax
}
