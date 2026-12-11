// Package lintguards supplies intentionally invalid examples for the CI analyzer check.
package lintguards

import (
	"context"
	"io/fs"
)

func process(ctx context.Context) error          { return ctx.Err() }
func dropCancellation(ctx context.Context) error { return process(context.Background()) }
func directError(err error) bool                 { _, ok := err.(*fs.PathError); return ok }
