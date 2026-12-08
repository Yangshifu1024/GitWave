package internal_test

import (
	"go/parser"
	"go/token"
	"io/fs"
	"path/filepath"
	"strings"
	"testing"
)

const moduleInternalPrefix = "github.com/Yangshifu1024/GitWave/internal/"

func TestArchitectureLayerBoundaries(t *testing.T) {
	fset := token.NewFileSet()

	err := filepath.WalkDir(".", func(path string, d fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if d.IsDir() || !strings.HasSuffix(d.Name(), ".go") || strings.HasSuffix(d.Name(), "_test.go") {
			return nil
		}

		slashed := filepath.ToSlash(path)
		file, parseErr := parser.ParseFile(fset, path, nil, parser.ImportsOnly)
		if parseErr != nil {
			t.Errorf("parse imports in %s: %v", slashed, parseErr)
			return nil
		}

		for _, spec := range file.Imports {
			imp := strings.Trim(spec.Path.Value, `"`)
			checkImportRule(t, slashed, imp)
		}
		return nil
	})
	if err != nil {
		t.Fatalf("WalkDir: %v", err)
	}
}

func checkImportRule(t *testing.T, relFile, imp string) {
	t.Helper()

	topPkg, _, _ := strings.Cut(relFile, "/")
	switch topPkg {
	case "domain":
		if strings.Contains(firstSegment(imp), ".") && !matchesPrefixOrExact(imp, moduleInternalPrefix+"domain") {
			t.Errorf("%s: domain must stay dependency-free, forbidden import %q", relFile, imp)
		}
	case "oscommands":
		if strings.HasPrefix(imp, moduleInternalPrefix) && !matchesPrefixOrExact(imp, moduleInternalPrefix+"oscommands") {
			t.Errorf("%s: oscommands must not depend on other internal packages, forbidden import %q", relFile, imp)
		}
	case "infra":
		for _, banned := range []string{"gitcli", "storage", "app", "ui"} {
			if matchesPrefixOrExact(imp, moduleInternalPrefix+banned) {
				t.Errorf("%s: infra must not import %s (%q)", relFile, banned, imp)
			}
		}
	case "gitcli":
		for _, banned := range []string{"storage", "app", "ui"} {
			if matchesPrefixOrExact(imp, moduleInternalPrefix+banned) {
				t.Errorf("%s: gitcli must not import %s (%q)", relFile, banned, imp)
			}
		}
	case "storage":
		for _, banned := range []string{"gitcli", "app", "ui"} {
			if matchesPrefixOrExact(imp, moduleInternalPrefix+banned) {
				t.Errorf("%s: storage must not import %s (%q)", relFile, banned, imp)
			}
		}
	case "ui":
		if matchesPrefixOrExact(imp, moduleInternalPrefix+"storage") || imp == "os/exec" || imp == "database/sql" {
			t.Errorf("%s: ui must not import %q", relFile, imp)
		}
	}
}

func firstSegment(imp string) string {
	seg, _, _ := strings.Cut(imp, "/")
	return seg
}

func matchesPrefixOrExact(imp, prefix string) bool {
	return imp == prefix || strings.HasPrefix(imp, prefix+"/")
}
