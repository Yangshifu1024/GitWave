package githubpr_test

import (
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/infra/githubpr"
)

func TestParseRemoteURLAndCompareURL(t *testing.T) {
	cases := []struct {
		raw      string
		host     string
		owner    string
		repo     string
		expectOK bool
	}{
		{"git@github.com:Yangshifu1024/GitWave.git", "github.com", "Yangshifu1024", "GitWave", true},
		{"https://github.com/Yangshifu1024/GitWave.git", "github.com", "Yangshifu1024", "GitWave", true},
		{"ssh://git@git.corp.example.com/team/app.git", "git.corp.example.com", "team", "app", true},
		{"not-a-url", "", "", "", false},
	}
	for _, tc := range cases {
		h, o, r, ok := githubpr.ParseRemoteURL(tc.raw)
		if ok != tc.expectOK || h != tc.host || o != tc.owner || r != tc.repo {
			t.Fatalf("ParseRemoteURL(%q) = (%q,%q,%q,%v), want (%q,%q,%q,%v)", tc.raw, h, o, r, ok, tc.host, tc.owner, tc.repo, tc.expectOK)
		}
	}

	u := githubpr.CompareURL(githubpr.PRTarget{
		Host:       "github.com",
		Owner:      "Yangshifu1024",
		Repo:       "GitWave",
		BaseBranch: "main",
		HeadBranch: "v2-go",
	}, "feat: v2", "body text")
	if !strings.HasPrefix(u, "https://github.com/Yangshifu1024/GitWave/compare/main...v2-go?") || !strings.Contains(u, "title=feat") {
		t.Fatalf("unexpected CompareURL: %s", u)
	}
}
