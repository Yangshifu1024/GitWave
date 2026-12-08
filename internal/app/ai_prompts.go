package app

import (
	"fmt"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
)

func formatFileDiffsForPrompt(files []domain.FileDiff, maxChars int) string {
	var b strings.Builder
	for _, f := range files {
		fmt.Fprintf(&b, "diff --git a/%s b/%s\n", f.Path, f.Path)
		for _, h := range f.Hunks {
			fmt.Fprintf(&b, "@@ -%d,%d +%d,%d @@\n", h.OldStart, h.OldLines, h.NewStart, h.NewLines)
			for _, l := range h.Lines {
				var prefix byte = ' '
				switch l.Kind {
				case domain.DiffLineAdded:
					prefix = '+'
				case domain.DiffLineRemoved:
					prefix = '-'
				}
				b.WriteByte(prefix)
				b.WriteString(l.Content)
				b.WriteByte('\n')
				if maxChars > 0 && b.Len() >= maxChars {
					b.WriteString("\n...[truncated]...\n")
					return b.String()
				}
			}
		}
	}
	return b.String()
}

func assembleSystemPrompt(base, repoRules string, templateOverride *string, replyLang *string) string {
	sys := base
	if templateOverride != nil && strings.TrimSpace(*templateOverride) != "" {
		sys = strings.TrimSpace(*templateOverride)
	}
	if strings.TrimSpace(repoRules) != "" {
		sys += "\n\nRepository AI Rules:\n" + repoRules
	}
	return ai.AppendLanguageDirective(sys, replyLang)
}

func formatPRCommitsForPrompt(commits []domain.PrCommit) string {
	var b strings.Builder
	for _, c := range commits {
		short := c.SHA
		if len(short) > 7 {
			short = short[:7]
		}
		fmt.Fprintf(&b, "- %s: %s\n", short, c.MessageFull)
	}
	return b.String()
}

func formatHealthReportForPrompt(report gitcli.HealthReport) string {
	return fmt.Sprintf(
		"Loose objects: %d\nPack count: %d\nRepository size (bytes): %d\nStale branches (%d): %s\nLarge files count: %d\n",
		report.LooseObjects,
		report.PackCount,
		report.RepoSizeBytes,
		len(report.StaleBranches),
		strings.Join(report.StaleBranches, ", "),
		len(report.LargeFiles),
	)
}
