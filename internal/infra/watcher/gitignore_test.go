package watcher

import (
	"os"
	"path/filepath"
	"testing"
)

func TestParseGitConfigExcludesFile(t *testing.T) {
	home, err := os.UserHomeDir()
	if err != nil || home == "" {
		t.Skip("no user home dir available")
	}

	cases := []struct {
		name      string
		cfg       string
		wantPath  string
		wantFound bool
	}{
		{
			name:      "quoted tilde with inline comment",
			cfg:       "[user]\n\tname = Alice\n[Core]\n\texcludesFile = \"~/.gitignore_global\" # global ignore\n",
			wantPath:  filepath.Join(home, ".gitignore_global"),
			wantFound: true,
		},
		{
			name:      "semicolon comment and escaped quote inside path",
			cfg:       "[core]\n\texcludesfile = /tmp/git\\ignore ; inline\n",
			wantPath:  "/tmp/git\\ignore",
			wantFound: true,
		},
		{
			name:      "explicitly disabled empty excludesfile",
			cfg:       "[core]\n\texcludesfile = \"\"\n",
			wantPath:  "",
			wantFound: true,
		},
		{
			name:      "missing excludesfile key",
			cfg:       "[core]\n\tautocrlf = input\n[diff]\n\texternal = meld\n",
			wantPath:  "",
			wantFound: false,
		},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got, ok := parseGitConfigExcludesFile([]byte(tc.cfg))
			if ok != tc.wantFound || got != tc.wantPath {
				t.Fatalf("parseGitConfigExcludesFile() = (%q, %v), want (%q, %v)", got, ok, tc.wantPath, tc.wantFound)
			}
		})
	}
}

func TestResolveGlobalExcludesPaths(t *testing.T) {
	tmp := t.TempDir()
	xdgDir := filepath.Join(tmp, "xdg")
	t.Setenv("XDG_CONFIG_HOME", xdgDir)

	// Case 1: Global config specifies core.excludesfile.
	globalCfg := filepath.Join(tmp, "gitconfig")
	customIgnore := filepath.Join(tmp, "my_global_ignore")
	if err := os.WriteFile(globalCfg, []byte("[core]\n\texcludesfile = "+customIgnore+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("GIT_CONFIG_GLOBAL", globalCfg)
	got := resolveGlobalExcludesPaths()
	if len(got) != 1 || got[0] != customIgnore {
		t.Fatalf("explicit excludesfile = %v, want [%s]", got, customIgnore)
	}

	// Case 2: Global config omits excludesfile -> falls back to $XDG_CONFIG_HOME/git/ignore.
	if err := os.WriteFile(globalCfg, []byte("[user]\n\tname = Bob\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	got = resolveGlobalExcludesPaths()
	wantXDG := filepath.Join(xdgDir, "git", "ignore")
	if len(got) != 1 || got[0] != wantXDG {
		t.Fatalf("fallback XDG ignore = %v, want [%s]", got, wantXDG)
	}

	// Case 3: Empty excludesfile disables global ignore without falling back.
	if err := os.WriteFile(globalCfg, []byte("[core]\n\texcludesfile =\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	got = resolveGlobalExcludesPaths()
	if len(got) != 0 {
		t.Fatalf("disabled excludesfile = %v, want empty", got)
	}
}

func TestResolveGitDirWorktreeFile(t *testing.T) {
	tmp := t.TempDir()
	wt := filepath.Join(tmp, "wt")
	realGitDir := filepath.Join(tmp, "main-git", "worktrees", "wt")
	if err := os.MkdirAll(wt, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(realGitDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(wt, ".git"), []byte("gitdir: ../main-git/worktrees/wt\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	got := resolveGitDir(wt)
	if got != realGitDir {
		t.Fatalf("resolveGitDir() = %q, want %q", got, realGitDir)
	}
}

func TestIgnoreMatcherGitignoreSyntaxAndPrecedence(t *testing.T) {
	tmp := t.TempDir()
	repo := filepath.Join(tmp, "repo")
	if err := os.MkdirAll(filepath.Join(repo, ".git", "info"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(repo, "sub"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(repo, "pkg"), 0o755); err != nil {
		t.Fatal(err)
	}

	// Global excludes (lowest priority)
	globalIgnore := filepath.Join(tmp, "global_ignore")
	globalCfg := filepath.Join(tmp, "gitconfig")
	if err := os.WriteFile(globalIgnore, []byte("*.global\n# comment\n\\#hashfile\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(globalCfg, []byte("[core]\n\texcludesfile = "+globalIgnore+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("GIT_CONFIG_GLOBAL", globalCfg)

	// .git/info/exclude (overrides global)
	if err := os.WriteFile(filepath.Join(repo, ".git", "info", "exclude"), []byte("*.localexc\n!keep.global\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	// Root .gitignore
	rootGI := stringsJoinLines(
		"# ignore logs except important.log",
		"*.log   ",
		"!important.log",
		"trailing\\ ",
		"/root_only",
		"build/",
		"!build/keep.txt",
		"reopen/",
		"!reopen/",
		"reopen/*",
		"!reopen/keep.txt",
		"**/nested_secret.txt",
		"a/**/b.dat",
		"cache/**",
		"*.?ab",
	)
	if err := os.WriteFile(filepath.Join(repo, ".gitignore"), []byte(rootGI), 0o644); err != nil {
		t.Fatal(err)
	}

	// Subdirectory .gitignore (overrides root)
	if err := os.WriteFile(filepath.Join(repo, "sub", ".gitignore"), []byte("*.sub\n!important.log\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(repo, "pkg", ".gitignore"), []byte("!force.log\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	m := loadIgnoreMatcher(repo)

	checks := []struct {
		path  string
		isDir bool
		want  bool
	}{
		{"a.global", false, true},
		{"keep.global", false, false}, // negated by .git/info/exclude
		{"#hashfile", false, true},    // escaped literal #
		{"b.localexc", false, true},
		{"app.log", false, true},
		{"sub/app.log", false, true},
		{"important.log", false, false},
		{"trailing ", false, true},        // escaped trailing space
		{"trailing", false, false},        // trimmed spaces don't match without space
		{"root_only", false, true},        // anchored at root
		{"sub/root_only", false, false},   // should not match in subdir
		{"build", true, true},             // dirOnly matches dir
		{"build", false, false},           // dirOnly does not match regular file
		{"sub/build", true, true},         // unanchored dir pattern matches nested dirs too
		{"build/keep.txt", false, true},   // parent dir ignored -> child negation cannot rescue
		{"reopen/drop.txt", false, true},  // dir un-ignored, children ignored
		{"reopen/keep.txt", false, false}, // child rescued because parent dir was un-ignored
		{"x/y/nested_secret.txt", false, true},
		{"nested_secret.txt", false, true},
		{"a/b.dat", false, true},
		{"a/x/y/b.dat", false, true},
		{"cache", true, false},            // cache/** does not ignore cache directory itself
		{"cache/item.bin", false, true},   // cache/** ignores descendants
		{"cache/x/item.bin", false, true}, // cache/** ignores nested descendants
		{"foo.xab", false, true},          // single-char wildcard
		{"sub/a.sub", false, true},        // subdir gitignore
		{"pkg/a.sub", false, false},       // subdir gitignore scoped to sub/
		{"pkg/force.log", false, false},   // subdir negation overrides root *.log
		{".git/index", false, false},      // .git internals never ignored by gitignore rules
		{"src/main.go", false, false},
	}

	for _, c := range checks {
		if got := m.Match(c.path, c.isDir); got != c.want {
			t.Errorf("Match(%q, isDir=%v) = %v, want %v", c.path, c.isDir, got, c.want)
		}
	}
}

func stringsJoinLines(lines ...string) string {
	var out string
	for _, l := range lines {
		out += l + "\n"
	}
	return out
}
