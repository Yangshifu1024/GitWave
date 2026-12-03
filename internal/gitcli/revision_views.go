package gitcli

import (
	"context"
	"fmt"
	"strings"
)

func (r *Repository) CompareCommits(ctx context.Context, base, tip, path string, expanded bool) (DiffPreview, error) {
	if !validOID(base) || !validOID(tip) {
		return DiffPreview{}, fmt.Errorf("invalid Git commit ID")
	}
	return r.treeDiff(ctx, base, tip, path, expanded)
}

func (r *Repository) PathHistory(ctx context.Context, tip, path string) ([]Commit, error) {
	if !validOID(tip) || !validFilePath(path) {
		return nil, fmt.Errorf("invalid Git revision or path")
	}
	raw, err := r.readLimited(ctx, "", 32<<10, "log", "--follow", "-n", "100", "--format=%H", tip, "--", ":(literal)"+path)
	if err != nil {
		return nil, err
	}
	return r.Commits(ctx, strings.Fields(string(raw)))
}
