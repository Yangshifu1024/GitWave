package version

import (
	"runtime/debug"
	"strings"
	"time"
)

// Version is the semantic application version, overridable via -ldflags -X at build time.
var Version = "2.2.1"

// Commit is the Git commit hash injected via -ldflags -X at build time.
var Commit = ""

// BuildTime is the UTC build timestamp injected via -ldflags -X at build time.
var BuildTime = ""

// Display formats Version with a leading "v" prefix for UI presentation.
func Display() string {
	return "v" + Version
}

// CommitDisplay returns the short build commit hash, falling back to Go build info or "dev".
func CommitDisplay() string {
	rev := strings.TrimSpace(Commit)
	if rev == "" {
		rev = readVCSSetting("vcs.revision")
	}
	if rev == "" {
		return "dev"
	}
	if len(rev) > 7 {
		return rev[:7]
	}
	return rev
}

// BuildTimeDisplay returns the formatted UTC build timestamp, falling back to Go build info or "unknown".
func BuildTimeDisplay() string {
	raw := strings.TrimSpace(BuildTime)
	if raw == "" {
		raw = readVCSSetting("vcs.time")
	}
	if raw == "" {
		return "unknown"
	}
	if parsed, err := time.Parse(time.RFC3339, raw); err == nil {
		return parsed.UTC().Format("2006-01-02 15:04:05 UTC")
	}
	return raw
}

func readVCSSetting(key string) string {
	info, ok := debug.ReadBuildInfo()
	if !ok {
		return ""
	}
	for _, s := range info.Settings {
		if s.Key == key {
			return strings.TrimSpace(s.Value)
		}
	}
	return ""
}
