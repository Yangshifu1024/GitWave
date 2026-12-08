package gitcli

import (
	"bytes"
	"context"
	"sort"
	"strconv"
	"strings"
	"time"
)

// LargeFile describes a large blob discovered in repository history.
type LargeFile struct {
	Path string `json:"path"`
	OID  string `json:"oid"`
	Size int64  `json:"size"`
}

// HealthReport summarizes repository storage health, stale branches, and top large blobs.
type HealthReport struct {
	LooseObjects  int64       `json:"loose_objects"`
	PackCount     int64       `json:"pack_count"`
	RepoSizeBytes int64       `json:"repo_size_bytes"`
	StaleBranches []string    `json:"stale_branches"`
	LargeFiles    []LargeFile `json:"large_files"`
}

// CollectHealth inspects object counts, stale local branches (older than staleDays), and largest blobs.
func (c *GitClient) CollectHealth(ctx context.Context, repoPath string, staleDays int) (HealthReport, error) {
	if staleDays <= 0 {
		staleDays = 90
	}
	report := HealthReport{
		StaleBranches: []string{},
		LargeFiles:    []LargeFile{},
	}

	// 1. Object storage metrics via `git count-objects -v`
	coRes, err := c.RunRead(ctx, repoPath, "count-objects", "-v")
	if err != nil || coRes.ExitCode != 0 {
		return report, ClassifyGitError("count-objects", coRes, err)
	}
	var sizeKiB, sizePackKiB int64
	for _, line := range strings.Split(strings.ReplaceAll(string(coRes.Stdout), "\r\n", "\n"), "\n") {
		k, v, ok := strings.Cut(line, ":")
		if !ok {
			continue
		}
		val, pErr := strconv.ParseInt(strings.TrimSpace(v), 10, 64)
		if pErr != nil {
			continue
		}
		switch strings.TrimSpace(k) {
		case "count":
			report.LooseObjects = val
		case "packs":
			report.PackCount = val
		case "size":
			sizeKiB = val
		case "size-pack":
			sizePackKiB = val
		}
	}
	report.RepoSizeBytes = (sizeKiB + sizePackKiB) * 1024

	// 2. Stale local branches
	cutoff := time.Now().Add(-time.Duration(staleDays) * 24 * time.Hour).Unix()
	branches, bErr := c.ListBranches(ctx, repoPath)
	if bErr == nil {
		for _, b := range branches {
			if b.Kind == "local" && !b.IsCurrent && b.LastCommitTime > 0 && b.LastCommitTime < cutoff {
				report.StaleBranches = append(report.StaleBranches, b.Name)
			}
		}
	}

	// 3. Top large blobs across reachable objects
	revRes, revErr := c.RunRead(ctx, repoPath, "rev-list", "--objects", "--all")
	if revErr == nil && revRes.ExitCode == 0 {
		pathByOID := make(map[string]string)
		var specs []string
		for _, line := range strings.Split(strings.ReplaceAll(string(revRes.Stdout), "\r\n", "\n"), "\n") {
			fields := strings.SplitN(line, " ", 2)
			if len(fields) != 2 {
				continue
			}
			oid := strings.TrimSpace(fields[0])
			p := strings.TrimSpace(fields[1])
			if oid == "" || p == "" {
				continue
			}
			if _, seen := pathByOID[oid]; !seen {
				pathByOID[oid] = p
				specs = append(specs, oid)
			}
		}

		if len(specs) > 0 {
			specInput := strings.Join(specs, "\n") + "\n"
			key := c.lockKey(ctx, repoPath)
			_ = c.locker.WithReadLock(ctx, key, func() error {
				spec := c.builder.Build(repoPath, true, false, "cat-file", "--batch-check=%(objectname) %(objecttype) %(objectsize)")
				spec.Stdin = bytes.NewBufferString(specInput)
				batchRes, bRunErr := c.runner.Run(ctx, spec)
				if bRunErr != nil || batchRes.ExitCode != 0 {
					return nil
				}
				for _, line := range strings.Split(strings.ReplaceAll(string(batchRes.Stdout), "\r\n", "\n"), "\n") {
					fields := strings.Fields(line)
					if len(fields) != 3 || fields[1] != "blob" {
						continue
					}
					sz, pErr := strconv.ParseInt(fields[2], 10, 64)
					if pErr != nil {
						continue
					}
					report.LargeFiles = append(report.LargeFiles, LargeFile{
						OID:  fields[0],
						Path: pathByOID[fields[0]],
						Size: sz,
					})
				}
				return nil
			})

			sort.Slice(report.LargeFiles, func(i, j int) bool {
				return report.LargeFiles[i].Size > report.LargeFiles[j].Size
			})
			const topN = 10
			if len(report.LargeFiles) > topN {
				report.LargeFiles = report.LargeFiles[:topN]
			}
		}
	}

	return report, nil
}
