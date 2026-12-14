package changes

import (
	"context"
	"fmt"
	"strconv"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/egoist/mygo/ui/markdown"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/imagediff"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

type imageCompareKey struct {
	path    string
	staged  bool
	oldPath string
	kind    domain.FileStatusKind
	deleted bool
	modUnix int64
	size    int64
	oldSHA  string
	newSHA  string
}

// DiffPane renders the right-hand diff viewer with Unified/Split mode, hunk + line-level staging,
// inline AI explanations, (+a -d) diff summary stats, and automatic image comparison.
func DiffPane(st *state.AppState, rs *state.RepoUIState) {
	layoutMode := ui.NewSignal(0) // 0=Unified, 1=Split
	if rs.SplitDiff.Peek() {
		layoutMode.Set(1)
	}
	ui.Watch(func() int { return layoutMode.Get() }, func(m, _ int) {
		rs.SplitDiff.Set(m == 1)
	})

	imgView := imagediff.NewViewState("", nil, nil)
	imgTaskKey := "imgdiff:" + rs.RepoID
	imgOwnerKey := "imgdiff-view:" + rs.RepoID
	imgOwner := st.NextGeneration(imgOwnerKey)
	ui.OnCleanup(func() {
		if st.IsCurrentGeneration(imgOwnerKey, imgOwner) {
			st.CancelTask(imgTaskKey)
		}
	})
	ui.Watch(func() imageCompareKey {
		filePath := rs.SelectedFile.Get()
		if filePath == "" || !imagediff.IsImagePath(filePath) {
			return imageCompareKey{}
		}
		staged := rs.SelectedFileStaged.Get()
		key := imageCompareKey{
			path:    filePath,
			staged:  staged,
			oldPath: filePath,
		}
		for _, f := range rs.WorkingCopy.Get().Files {
			if f.Path == filePath && f.Staged == staged {
				key.kind = f.Kind
				if f.OldPath != nil && *f.OldPath != "" {
					key.oldPath = *f.OldPath
				}
				break
			}
		}
		if prev := rs.DiffPreview.Get(); prev != nil {
			if !staged {
				key.deleted = prev.SelectedWorktreeDeleted
				key.modUnix = prev.SelectedWorktreeModTime.UnixNano()
				key.size = prev.SelectedWorktreeSize
			}
			if len(prev.Diff.Files) > 0 && prev.Diff.Files[0].Path == filePath {
				if prev.Diff.Files[0].OldSHA != nil {
					key.oldSHA = *prev.Diff.Files[0].OldSHA
				}
				if prev.Diff.Files[0].NewSHA != nil {
					key.newSHA = *prev.Diff.Files[0].NewSHA
				}
			}
		}
		return key
	}, func(cur, prev imageCompareKey) {
		if cur.path == "" {
			st.CancelTask(imgTaskKey)
			if prev.path != "" || imgView.Loading.Peek() {
				imgView.Loading.Set(false)
				imgView.OldMeta.Set(imagediff.ImageMeta{})
				imgView.NewMeta.Set(imagediff.ImageMeta{})
			}
			return
		}
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil {
			return
		}
		sameSelection := cur.path == prev.path && cur.staged == prev.staged
		imgView.Path.Set(cur.path)
		if !sameSelection {
			imgView.OldMeta.Set(imagediff.ImageMeta{})
			imgView.NewMeta.Set(imagediff.ImageMeta{})
			imgView.Loading.Set(true)
		}
		oldRev, newRev := ":0", "WORKDIR"
		if cur.staged {
			oldRev, newRev = "HEAD", ":0"
		}
		wsID, repoID := ws.ID, rs.RepoID
		state.RunTask(st, imgTaskKey, func(ctx context.Context) ([2]imagediff.ImageMeta, error) {
			oldB, oldErr := st.ReadWorktreeOrBlob(ctx, wsID, repoID, oldRev, cur.oldPath, imagediff.MaxImageDiffBytes)
			newB, newErr := st.ReadWorktreeOrBlob(ctx, wsID, repoID, newRev, cur.path, imagediff.MaxImageDiffBytes)
			return [2]imagediff.ImageMeta{
				imagediff.MetaFromLoad(oldB, len(oldB) > 0, oldErr, state.IsFileTooLarge(oldErr)),
				imagediff.MetaFromLoad(newB, len(newB) > 0, newErr, state.IsFileTooLarge(newErr)),
			}, nil
		}, func(res [2]imagediff.ImageMeta, _ error) {
			imgView.OldMeta.Set(res[0])
			imgView.NewMeta.Set(res[1])
			imgView.Loading.Set(false)
		})
	})

	isImage := func() bool {
		return imagediff.IsImagePath(rs.SelectedFile.Get())
	}

	ui.Column().Style(kit.FillAll, s.MinWidth(0), s.MinHeight(0), s.Overflow(s.Clip)).Children(func() {
		// Toolbar header
		ui.Row().Style(
			s.Padding(6, 10),
			s.Gap(8),
			s.Align(s.Center),
			kit.BorderBottom,
		).Children(func() {
			ui.Text(func() string {
				if p := rs.SelectedFile.Get(); p != "" {
					if rs.SelectedFileStaged.Get() {
						return p + " (" + st.Locale.R("diff.chip.staged") + ")"
					}
					return p
				}
				return st.Locale.R("app.workbench.displayDiff")
			}).Tooltip(func() string { return rs.SelectedFile.Get() }).
				Style(s.FontSize(12), s.FontWeight(s.Semibold), s.SingleLine(true), s.Grow(1), s.MinWidth(0))

			// Diff line stat capsule (+a -d)
			ui.Dynamic(func() {
				if isImage() {
					return
				}
				prev := rs.DiffPreview.Get()
				if prev == nil || len(prev.Diff.Files) == 0 {
					return
				}
				fd := prev.Diff.Files[0]
				kit.DiffStatPill(fd.Additions, fd.Deletions)
			})

			// Contextual Stage / Unstage Selected Lines button
			ui.Show(func() bool {
				start := rs.SelectedLineStart.Get()
				end := rs.SelectedLineEnd.Get()
				file := rs.SelectedFile.Get()
				return start >= 0 && end >= start && file != "" && !imagediff.IsImagePath(file)
			}, func() {
				ui.PrimaryButton(func() string {
					if rs.SelectedFileStaged.Get() {
						return st.Locale.R("changes.partial.unstage")
					}
					return st.Locale.R("changes.partial.stage")
				}).OnClick(func() {
					ws := st.ActiveWorkspace.Peek()
					filePath := rs.SelectedFile.Peek()
					if st.Ctx == nil || ws == nil || filePath == "" {
						return
					}
					staged := rs.SelectedFileStaged.Peek()
					side := editor.DiffSide(rs.SelectedLineSide.Peek())
					start := rs.SelectedLineStart.Peek()
					end := rs.SelectedLineEnd.Peek()
					applySelectedLinesPartial(st, ws.ID, rs.RepoID, filePath, staged, side, start, end)
				})
			})

			ui.Show(func() bool { return !isImage() }, func() {
				ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
					ui.Button("").Disabled(func() bool { return rs.DiffPreview.Get() == nil }).OnClick(func() {
						prev := rs.DiffPreview.Peek()
						ws := st.ActiveWorkspace.Peek()
						if prev == nil || ws == nil || st.Ctx == nil || len(prev.Diff.Files) == 0 {
							return
						}
						raw := FormatFileDiffText(prev.Diff.Files[0])
						ai.OpenPreview(st, "diff_explain", func(ctx context.Context) (app.AIPreviewPayload, error) {
							return st.Ctx.BuildDiffExplainPreview(ctx, ws.ID, rs.RepoID, raw)
						}, st.Locale.T("changes.diff.pinBelowHeader"), func(resp string) {
							rs.InlineExplanation.Set(resp)
						})
					}).Children(func() {
						icons.Render(icons.Sparkles, 13)
						ui.Text(st.Locale.TR("conflicts.explain")).Style(s.FontSize(12))
					})

					ui.Button(st.Locale.TR("diff.file.blame")).Disabled(func() bool { return rs.SelectedFile.Get() == "" }).OnClick(func() {
						ws := st.ActiveWorkspace.Peek()
						filePath := rs.SelectedFile.Peek()
						if ws != nil && filePath != "" {
							st.LoadBlame(ws.ID, rs.RepoID, filePath)
						}
					})

					ui.Dynamic(func() {
						ui.Segmented(layoutMode, st.Locale.R("app.workbench.unified"), st.Locale.R("app.workbench.sideBySide"))
					})
				})
			})
		})

		// Render inline AI explanation card when populated
		ui.Show(func() bool { return !isImage() && strings.TrimSpace(rs.InlineExplanation.Get()) != "" }, func() {
			ui.Column().Style(
				s.Margin(8, 10, 0, 10),
				s.Padding(10, 12),
				s.Gap(6),
				s.Radius(8),
				s.Background(s.Palette.Surface),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Focus),
				s.MaxHeight(180),
			).Children(func() {
				ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween), s.Width(s.Fill)).Children(func() {
					ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
						ui.Icon(icons.Sparkles).Style(s.Width(13), s.Height(13), s.TextColor(s.Palette.Accent))
						ui.Text(st.Locale.TR("conflicts.explainHeading")).Style(s.FontSize(12), s.FontWeight(s.Semibold))
					})
					kit.ToolbarIconButton(icons.Close, st.Locale.TR("changes.diff.dismissExplanation"), func() {
						rs.InlineExplanation.Set("")
					})
				})
				ui.ScrollView().Style(s.Grow(1), s.Width(s.Fill)).Children(func() {
					ui.Dynamic(func() {
						markdown.View(rs.InlineExplanation.Get(), nil)
					})
				})
			})
		})

		// Body
		ui.Dynamic(func() {
			filePath := rs.SelectedFile.Get()
			if filePath == "" {
				kit.EmptyState(
					st.Locale.TR("app.workbench.files"),
					st.Locale.TR("app.emptyState.noCommitDescription"),
				)
				return
			}

			if imagediff.IsImagePath(filePath) {
				imagediff.RenderWithOptions(imgView, st.Locale, imagediff.RenderOptions{HidePath: true})
				return
			}

			prev := rs.DiffPreview.Get()
			if prev == nil {
				kit.EmptyState(func() string { return st.Locale.R("diff.preview.loading") }, func() string { return filePath })
				return
			}
			if prev.TooLarge {
				kit.EmptyState(
					func() string { return st.Locale.R("diff.preview.tooLarge") },
					func() string { return filePath },
				)
				return
			}
			if len(prev.Diff.Files) == 0 {
				kit.EmptyState(func() string { return st.Locale.R("diff.empty.noAvailable") }, func() string { return filePath })
				return
			}

			fDiff := prev.Diff.Files[0]
			staged := rs.SelectedFileStaged.Get()
			var partialFn func(hunkIdx int, selectedLines []int)
			ws := st.ActiveWorkspace.Peek()
			if ws != nil && st.Ctx != nil {
				partialFn = func(hunkIdx int, selectedLines []int) {
					applyPartialHunkOrLines(st, ws.ID, rs.RepoID, filePath, staged, hunkIdx, selectedLines)
				}
			}

			renderDomainFileDiff(st, rs, fDiff, staged, partialFn, prev.DiscardToken)
		})
	})
}

type diffMountKey struct {
	split bool
	mode  theme.Mode
}

// RenderDomainFileDiff builds and mounts an editor.DiffView for a single domain.FileDiff,
// reusable across Changes, History, and Stash Detail views.
func RenderDomainFileDiff(
	st *state.AppState,
	rs *state.RepoUIState,
	fDiff domain.FileDiff,
	staged bool,
	onPartial func(hunkIdx int, selectedLines []int),
) {
	renderDomainFileDiff(st, rs, fDiff, staged, onPartial, "")
}

func renderDomainFileDiff(st *state.AppState, rs *state.RepoUIState, fDiff domain.FileDiff, staged bool, onPartial func(int, []int), discardToken string) {
	fp := toEditorFilePatch(fDiff)

	// Re-mount DiffView cleanly whenever layout or theme mode changes so colors & separators stay in sync.
	ui.DynamicOn(func() diffMountKey {
		mode := theme.ModeSystem
		if st != nil && st.Theme != nil {
			mode = st.Theme.Mode.Get()
		}
		return diffMountKey{split: rs.SplitDiff.Get(), mode: mode}
	}, func(mk diffMountKey) {
		layout := editor.DiffUnified
		if mk.split {
			layout = editor.DiffSplit
		}
		ds := &editor.DiffState{
			Layout:        layout,
			LineSelection: true,
			HunkActions:   onPartial != nil,
		}
		if st != nil && st.Theme != nil {
			if mono := st.Theme.Palette.Peek().FontMono; mono != "" {
				ds.Font = editor.Font{Family: mono, Size: st.Theme.MonoSize.Peek()}
			}
		}
		ds.RenderSeparator = func(sep ui.Element, info *editor.DiffSeparator) {
			if info.Lines == 0 {
				sep.Style(s.Padding(4))
				ui.Row().Style(
					s.Grow(1),
					s.Height(s.Fill),
					s.Align(s.Center),
					s.Gap(4),
					s.Padding(0, 12),
					s.Radius(6),
					s.Background(s.Palette.Surface),
				).Children(func() {
					ui.Text(info.Header).Style(
						s.Font(info.Font().Family),
						s.FontSize(info.Font().Size-1),
						s.TextColor(s.Palette.TextMuted),
						s.SingleLine(true),
					)
				})
				return
			}
			editor.DefaultSeparator(sep, info)
		}
		ds.SetPatch(fp)
		if onPartial != nil {
			canDiscardHunk := discardToken != "" && !staged && (fDiff.Untracked == nil || !*fDiff.Untracked)
			ds.RenderHunkActions = func(bar ui.Element, a *editor.DiffHunkActions) {
				hunkIdx := a.Index
				bar.Style(s.Direction(s.Horizontal), s.Gap(4)).Children(func() {
					ui.PrimaryButton(func() string {
						if staged {
							return st.Locale.R("changes.partial.unstageHunk")
						}
						return st.Locale.R("changes.partial.hunk")
					}).Style(s.Padding(2, 8), s.FontSize(11)).OnClick(func() {
						onPartial(hunkIdx, nil)
					})
					if canDiscardHunk {
						ui.Button(st.Locale.TR("changes.partial.discardHunk")).Style(
							s.Padding(2, 8),
							s.FontSize(11),
							s.TextColor(s.Palette.Danger),
							s.BorderColor(s.Palette.Danger.Alpha(0.45)),
						).OnClick(func() {
							ws := st.ActiveWorkspace.Peek()
							if ws == nil || st.Ctx == nil {
								return
							}
							st.OpenConfirm(
								st.Locale.T("changes.partial.discardHunk"),
								st.Locale.T("changes.partial.discardHunkConfirm"),
								st.Locale.T("changes.action.discard"),
								true,
								func() {
									discardPartialHunk(st, ws.ID, rs.RepoID, fDiff.Path, patch.Selection{Token: discardToken, Hunk: hunkIdx})
								},
							)
						})
					}
				})
			}
			ds.OnLineSelection = func(r editor.DiffLineRange) {
				rs.SelectedLineSide.Set(int(r.Side))
				rs.SelectedLineStart.Set(r.Start)
				rs.SelectedLineEnd.Set(r.End)
			}
			ds.OnGutterButton = func(r editor.DiffLineRange) {
				rs.InlineExplainLine.Set(r.End)
				if ws := st.ActiveWorkspace.Peek(); ws != nil {
					applySelectedLinesPartial(st, ws.ID, rs.RepoID, fDiff.Path, staged, r.Side, r.Start, r.End)
				}
			}
		}

		editor.DiffView(ds).Style(s.Grow(1), s.Width(s.Fill), s.Height(s.Fill))
	})
}

type patchLinePos struct {
	index   int
	oldSide bool
	row     int
}

func parseHunkHeaderStart(rangeTok string) (int, bool) {
	if len(rangeTok) < 2 {
		return 0, false
	}
	parts := strings.SplitN(rangeTok[1:], ",", 2)
	v, err := strconv.Atoi(parts[0])
	if err != nil {
		return 0, false
	}
	if v > 0 {
		return v - 1, true
	}
	return 0, true
}

func extractPatchLinePositions(hunk []string) ([]patchLinePos, bool) {
	if len(hunk) == 0 {
		return nil, false
	}
	fields := strings.Fields(hunk[0])
	if len(fields) < 3 {
		return nil, false
	}
	oldRow, ok1 := parseHunkHeaderStart(fields[1])
	newRow, ok2 := parseHunkHeaderStart(fields[2])
	if !ok1 || !ok2 {
		return nil, false
	}
	out := make([]patchLinePos, 0, len(hunk))
	for idx := 1; idx < len(hunk); idx++ {
		line := hunk[idx]
		if len(line) == 0 {
			return nil, false
		}
		switch line[0] {
		case '-':
			out = append(out, patchLinePos{index: idx, oldSide: true, row: oldRow})
			oldRow++
		case '+':
			out = append(out, patchLinePos{index: idx, oldSide: false, row: newRow})
			newRow++
		case ' ':
			oldRow++
			newRow++
		default:
			if strings.HasPrefix(line, "\\") {
				continue
			}
			return nil, false
		}
	}
	return out, true
}

// SelectPatchLines maps 0-based DiffLineRange coordinates onto a single hunk's 1-based line indices.
// Matches crates/gitwave-ui/src/changes.rs:select_patch_lines 1:1.
func SelectPatchLines(prev *patch.Preview, staged bool, side editor.DiffSide, start, end int) (int, []int, bool) {
	if prev == nil || start < 0 || end < start {
		return 0, nil, false
	}
	wantOld := (side == editor.DiffOld) != staged
	found := false
	var chosenHunk int
	var chosenLines []int

	for hunkIdx, rawHunk := range prev.Hunks {
		positions, ok := extractPatchLinePositions(rawHunk)
		if !ok {
			return 0, nil, false
		}
		var matched []int
		for _, pos := range positions {
			if pos.oldSide == wantOld && pos.row >= start && pos.row <= end {
				matched = append(matched, pos.index)
			}
		}
		if len(matched) > 0 {
			if found {
				// Selection spans multiple hunks — reject cleanly rather than guessing.
				return 0, nil, false
			}
			found = true
			chosenHunk = hunkIdx
			chosenLines = matched
		}
	}
	return chosenHunk, chosenLines, found
}

func applySelectedLinesPartial(st *state.AppState, wsID, repoID, relPath string, staged bool, side editor.DiffSide, start, end int) {
	state.RunMutation(st, repoID, func(ctx context.Context) (struct{}, error) {
		prev, err := st.Ctx.PreviewPartial(ctx, wsID, repoID, relPath, staged)
		if err != nil {
			return struct{}{}, err
		}
		hunkIdx, lines, ok := SelectPatchLines(prev, staged, side, start, end)
		if !ok {
			return struct{}{}, fmt.Errorf("%s", st.Locale.T("changes.partial.singleHunkError"))
		}
		return struct{}{}, st.Ctx.ApplyPartial(ctx, wsID, repoID, relPath, staged, patch.Selection{
			Token: prev.Token,
			Hunk:  hunkIdx,
			Lines: lines,
		})
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		rs := st.RepoState(repoID)
		rs.SelectedLineStart.Set(-1)
		rs.SelectedLineEnd.Set(-1)
		st.RefreshActiveRepo()
	})
}

func applyPartialHunkOrLines(st *state.AppState, wsID, repoID, relPath string, staged bool, hunkIdx int, lines []int) {
	state.RunMutation(st, repoID, func(ctx context.Context) (struct{}, error) {
		prev, err := st.Ctx.PreviewPartial(ctx, wsID, repoID, relPath, staged)
		if err != nil {
			return struct{}{}, err
		}
		if hunkIdx < 0 || hunkIdx >= len(prev.Hunks) {
			return struct{}{}, fmt.Errorf("hunk index %d out of range", hunkIdx)
		}
		if len(lines) == 0 {
			lines = patch.AllHunkLineIndices(prev.Hunks[hunkIdx])
		}
		return struct{}{}, st.Ctx.ApplyPartial(ctx, wsID, repoID, relPath, staged, patch.Selection{
			Token: prev.Token,
			Hunk:  hunkIdx,
			Lines: lines,
		})
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		st.RefreshActiveRepo()
	})
}

func discardPartialHunk(st *state.AppState, wsID, repoID, relPath string, selection patch.Selection) {
	state.RunMutation(st, repoID, func(ctx context.Context) (struct{}, error) {
		return struct{}{}, st.Ctx.DiscardPartial(ctx, wsID, repoID, relPath, selection)
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		rs := st.RepoState(repoID)
		rs.SelectedLineStart.Set(-1)
		rs.SelectedLineEnd.Set(-1)
		st.RefreshActiveRepo()
	})
}

func toEditorFilePatch(fd domain.FileDiff) editor.FilePatch {
	fp := editor.FilePatch{
		OldName: fd.Path,
		NewName: fd.Path,
		Hunks:   make([]editor.PatchHunk, 0, len(fd.Hunks)),
	}
	for _, h := range fd.Hunks {
		lines := make([]string, 0, len(h.Lines))
		for _, ln := range h.Lines {
			prefix := " "
			switch ln.Kind {
			case domain.DiffLineAdded:
				prefix = "+"
			case domain.DiffLineRemoved:
				prefix = "-"
			}
			lines = append(lines, prefix+ln.Content)
		}
		fp.Hunks = append(fp.Hunks, editor.PatchHunk{
			OldStart: int(h.OldStart),
			OldLines: int(h.OldLines),
			NewStart: int(h.NewStart),
			NewLines: int(h.NewLines),
			Lines:    lines,
		})
	}
	return fp
}

// FormatFileDiffText renders a domain.FileDiff as plain unified diff text for AI prompts.
func FormatFileDiffText(fd domain.FileDiff) string {
	var b strings.Builder
	fmt.Fprintf(&b, "diff --git a/%s b/%s\n", fd.Path, fd.Path)
	for _, h := range fd.Hunks {
		fmt.Fprintf(&b, "@@ -%d,%d +%d,%d @@\n", h.OldStart, h.OldLines, h.NewStart, h.NewLines)
		for _, ln := range h.Lines {
			var p byte = ' '
			switch ln.Kind {
			case domain.DiffLineAdded:
				p = '+'
			case domain.DiffLineRemoved:
				p = '-'
			}
			b.WriteByte(p)
			b.WriteString(ln.Content)
			b.WriteByte('\n')
		}
	}
	return b.String()
}
