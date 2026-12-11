package internal_test

import (
	"go/ast"
	"go/parser"
	"go/token"
	"testing"
)

// Bound the branching in the orchestration of two whole-repository scans.
// Count decisions using McCabe's definition, including short-circuit operators.
func TestRepositoryScanComplexity(t *testing.T) {
	for _, tc := range []struct {
		file, method string
		budget       int
	}{
		{"gitcli/history.go", "CommitLogPage", 12},
		{"gitcli/health.go", "CollectHealth", 21},
	} {
		t.Run(tc.method, func(t *testing.T) {
			f, e := parser.ParseFile(token.NewFileSet(), tc.file, nil, 0)
			if e != nil {
				t.Fatal(e)
			}
			for _, decl := range f.Decls {
				fn, ok := decl.(*ast.FuncDecl)
				if !ok || fn.Name.Name != tc.method {
					continue
				}
				decisions := 1
				ast.Inspect(fn.Body, func(node ast.Node) bool {
					switch v := node.(type) {
					case *ast.IfStmt, *ast.ForStmt, *ast.RangeStmt:
						decisions++
					case *ast.CaseClause:
						if v.List != nil {
							decisions++
						}
					case *ast.CommClause:
						if v.Comm != nil {
							decisions++
						}
					case *ast.BinaryExpr:
						if v.Op == token.LAND || v.Op == token.LOR {
							decisions++
						}
					}
					return true
				})
				if decisions > tc.budget {
					t.Errorf("complexity %d exceeds budget %d", decisions, tc.budget)
				}
				return
			}
			t.Fatalf("missing reviewed hotspot %s", tc.method)
		})
	}
}
