package state

import (
	"slices"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

func equalPtr[T comparable](a, b *T) bool {
	if a == nil || b == nil {
		return a == b
	}
	return *a == *b
}

func sameFileChange(a, b domain.FileChange) bool {
	return a.Path == b.Path &&
		a.Kind == b.Kind &&
		a.Staged == b.Staged &&
		a.Additions == b.Additions &&
		a.Deletions == b.Deletions &&
		equalPtr(a.OldPath, b.OldPath)
}

func sameWorkingCopy(a, b domain.WorkingCopy) bool {
	return a.RepoID == b.RepoID &&
		a.Branch == b.Branch &&
		a.SHA == b.SHA &&
		a.Ahead == b.Ahead &&
		a.Behind == b.Behind &&
		equalPtr(a.Upstream, b.Upstream) &&
		equalPtr(a.HeadMessage, b.HeadMessage) &&
		slices.EqualFunc(a.Files, b.Files, sameFileChange)
}

func sameDiffLine(a, b domain.DiffLine) bool {
	return a.Kind == b.Kind &&
		a.Content == b.Content &&
		equalPtr(a.OldLineNo, b.OldLineNo) &&
		equalPtr(a.NewLineNo, b.NewLineNo)
}

func sameDiffHunk(a, b domain.DiffHunk) bool {
	return a.OldStart == b.OldStart &&
		a.OldLines == b.OldLines &&
		a.NewStart == b.NewStart &&
		a.NewLines == b.NewLines &&
		slices.EqualFunc(a.Lines, b.Lines, sameDiffLine)
}

func sameFileDiff(a, b domain.FileDiff) bool {
	return a.Path == b.Path &&
		a.Additions == b.Additions &&
		a.Deletions == b.Deletions &&
		equalPtr(a.OldSHA, b.OldSHA) &&
		equalPtr(a.NewSHA, b.NewSHA) &&
		equalPtr(a.Staged, b.Staged) &&
		equalPtr(a.Untracked, b.Untracked) &&
		slices.EqualFunc(a.Hunks, b.Hunks, sameDiffHunk)
}

// SameDiffSummary returns whether two DiffSummary snapshots have identical content.
func SameDiffSummary(a, b gitcli.DiffSummary) bool {
	return a.TotalAdditions == b.TotalAdditions &&
		a.TotalDeletions == b.TotalDeletions &&
		slices.EqualFunc(a.Files, b.Files, sameFileDiff)
}

func sameDiffPreview(a, b *gitcli.DiffPreview) bool {
	if a == b {
		return true
	}
	if a == nil || b == nil {
		return false
	}
	return a.DiscardToken == b.DiscardToken && a.Truncated == b.Truncated &&
		a.TooLarge == b.TooLarge &&
		a.SelectedWorktreeDeleted == b.SelectedWorktreeDeleted &&
		a.SelectedWorktreeSize == b.SelectedWorktreeSize &&
		a.SelectedWorktreeModTime.Equal(b.SelectedWorktreeModTime) &&
		equalPtr(a.SelectedLineCounts, b.SelectedLineCounts) &&
		SameDiffSummary(a.Diff, b.Diff)
}

func sameBranchInfo(a, b domain.BranchInfo) bool {
	return a.Name == b.Name &&
		a.Kind == b.Kind &&
		a.IsCurrent == b.IsCurrent &&
		a.Ahead == b.Ahead &&
		a.Behind == b.Behind &&
		a.LastCommitSHA == b.LastCommitSHA &&
		a.LastCommitTime == b.LastCommitTime &&
		equalPtr(a.Upstream, b.Upstream)
}

func sameWorktreeInfo(a, b domain.WorktreeInfo) bool {
	return a.Name == b.Name &&
		a.Path == b.Path &&
		a.IsMain == b.IsMain &&
		a.IsLocked == b.IsLocked &&
		equalPtr(a.Branch, b.Branch)
}

func sameCommitSummary(a, b domain.CommitSummary) bool {
	return a.SHA == b.SHA &&
		a.Author == b.Author &&
		a.AuthorEmail == b.AuthorEmail &&
		a.Time == b.Time &&
		a.MessageSummary == b.MessageSummary &&
		a.Lane == b.Lane &&
		slices.Equal(a.Parents, b.Parents) &&
		slices.Equal(a.Refs, b.Refs)
}
