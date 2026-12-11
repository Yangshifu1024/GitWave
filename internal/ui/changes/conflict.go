package changes

import (
	"context"
	"errors"
	"os"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// ConflictResolution identifies how a conflict block was resolved.
type ConflictChoice int

const (
	ResolveOurs ConflictChoice = iota + 1
	ResolveTheirs
	ResolveBoth
)

// ConflictBlock represents one parsed `<<<<<<<` ... `>>>>>>>` section in a conflicted worktree file.
type ConflictBlock struct {
	Index      int
	StartLine  int
	EndLine    int
	OursLabel  string
	TheirLabel string
	Ours       string
	Base       string
	Theirs     string
}

// ParseConflictBlocks parses Git conflict markers (standard and diff3 `|||||||`) from file text.
func ParseConflictBlocks(content string) []ConflictBlock {
	lines := strings.Split(strings.ReplaceAll(content, "\r\n", "\n"), "\n")
	var blocks []ConflictBlock
	idx := 0
	for i := 0; i < len(lines); i++ {
		if !strings.HasPrefix(lines[i], "<<<<<<<") {
			continue
		}
		startLine := i
		oursLabel := strings.TrimSpace(strings.TrimPrefix(lines[i], "<<<<<<<"))
		var ours, base, theirs []string
		section := "ours"
		theirLabel := ""
		endLine := -1
		for j := i + 1; j < len(lines); j++ {
			ln := lines[j]
			if strings.HasPrefix(ln, "|||||||") {
				section = "base"
				continue
			}
			if ln == "=======" || strings.HasPrefix(ln, "=======") && len(strings.TrimSpace(ln)) == 7 {
				section = "theirs"
				continue
			}
			if strings.HasPrefix(ln, ">>>>>>>") {
				theirLabel = strings.TrimSpace(strings.TrimPrefix(ln, ">>>>>>>"))
				endLine = j
				break
			}
			switch section {
			case "ours":
				ours = append(ours, ln)
			case "base":
				base = append(base, ln)
			case "theirs":
				theirs = append(theirs, ln)
			}
		}
		if endLine >= 0 {
			blocks = append(blocks, ConflictBlock{
				Index:      idx,
				StartLine:  startLine,
				EndLine:    endLine,
				OursLabel:  oursLabel,
				TheirLabel: theirLabel,
				Ours:       strings.Join(ours, "\n"),
				Base:       strings.Join(base, "\n"),
				Theirs:     strings.Join(theirs, "\n"),
			})
			idx++
			i = endLine
		}
	}
	return blocks
}

// ResolveBlockInContent replaces the blockIdx-th conflict block in content using choice.
func ResolveBlockInContent(content string, blockIdx int, choice ConflictChoice) string {
	blocks := ParseConflictBlocks(content)
	if blockIdx < 0 || blockIdx >= len(blocks) {
		return content
	}
	b := blocks[blockIdx]
	lines := strings.Split(strings.ReplaceAll(content, "\r\n", "\n"), "\n")

	var replacement string
	switch choice {
	case ResolveOurs:
		replacement = b.Ours
	case ResolveTheirs:
		replacement = b.Theirs
	case ResolveBoth:
		switch {
		case b.Ours == "":
			replacement = b.Theirs
		case b.Theirs == "":
			replacement = b.Ours
		default:
			replacement = b.Ours + "\n" + b.Theirs
		}
	}

	var out []string
	out = append(out, lines[:b.StartLine]...)
	if replacement != "" {
		out = append(out, strings.Split(replacement, "\n")...)
	}
	out = append(out, lines[b.EndLine+1:]...)
	return strings.Join(out, "\n")
}

// ConflictResolver renders the interactive 3-way conflict resolution pane (Quick Hunks + 3-Way Editor).
func ConflictResolver(st *state.AppState, rs *state.RepoUIState) {
	mode := ui.NewSignal(0) // 0=Quick Hunks, 1=3-Way Editor
	mergedText := ui.NewSignal("")
	activeBlock := ui.NewSignal(0)
	loadedPath := ui.NewSignal("")
	readFailed := ui.NewSignal(false)
	missingPath := ui.NewSignal("")

	// Load initial worktree conflicted file content via app layer whenever ConflictPath changes.
	load := func(relPath string) {
		loadedPath.Set("")
		mergedText.Set("")
		activeBlock.Set(0)
		readFailed.Set(false)
		missingPath.Set("")
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil || relPath == "" {
			return
		}
		state.RunTask(st, "conflict-read:"+rs.RepoID, func(ctx context.Context) (string, error) {
			return st.Ctx.ReadWorktreeTextFile(ctx, ws.ID, rs.RepoID, relPath)
		}, func(raw string, err error) {
			if rs.ConflictPath.Peek() != relPath {
				return
			}
			if err != nil {
				readFailed.Set(true)
				if errors.Is(err, os.ErrNotExist) {
					missingPath.Set(relPath)
				}
				st.ShowError(err)
				return
			}
			mergedText.Set(raw)
			loadedPath.Set(relPath)
		})
	}
	ui.Watch(func() string { return rs.ConflictPath.Get() }, func(path, _ string) { load(path) })

	blocks := ui.NewMemoFunc(func() []ConflictBlock {
		return ParseConflictBlocks(mergedText.Get())
	}, nil)

	ui.Watch(func() int { return len(blocks.Get()) }, func(count, _ int) {
		if count <= 0 {
			activeBlock.Set(0)
			return
		}
		if cur := activeBlock.Peek(); cur >= count {
			activeBlock.Set(count - 1)
		}
	})

	stepBlock := func(delta int) {
		list := blocks.Peek()
		if len(list) == 0 {
			return
		}
		cur := activeBlock.Peek()
		next := (cur + delta + len(list)) % len(list)
		activeBlock.Set(next)
	}

	ui.Column().Style(kit.FillAll).Children(func() {
		// Top conflict bar
		ui.Row().Style(
			s.Padding(8, 12),
			s.Gap(8),
			s.Align(s.Center),
			s.BorderWidth(0, 0, 1, 0),
			s.BorderColor(s.Palette.Border),
		).Children(func() {
			kit.GhostButton(icons.Undo, st.Locale.TR("diff.preview.back"), func() { rs.DetailMode.Set(state.DetailDiff) })
			ui.Text(rs.ConflictPath).Style(s.FontSize(12), s.FontWeight(s.Semibold), s.SingleLine(true), s.Grow(1))
			ui.Text(func() string {
				if readFailed.Get() {
					return st.Locale.R("common.error")
				}
				if loadedPath.Get() != rs.ConflictPath.Get() {
					return st.Locale.R("common.loading")
				}
				n := len(blocks.Get())
				if n == 0 {
					return st.Locale.R("conflicts.noConflicts")
				}
				if n == 1 {
					return st.Locale.R("conflicts.conflictCount_one", i18n.P("count", n))
				}
				return st.Locale.R("conflicts.conflictCount_other", i18n.P("count", n))
			}).Style(kit.BadgePill, s.TextColor(s.Palette.Warning))

			kit.ToolbarIconButton(icons.ArrowUp, st.Locale.TR("conflicts.prev"), func() {
				stepBlock(-1)
			}).Disabled(func() bool { return len(blocks.Get()) == 0 })
			kit.ToolbarIconButton(icons.ArrowDown, st.Locale.TR("conflicts.next"), func() {
				stepBlock(1)
			}).Disabled(func() bool { return len(blocks.Get()) == 0 })

			ui.Dynamic(func() {
				ui.Segmented(mode, st.Locale.R("conflicts.mode.quickHunks"), st.Locale.R("conflicts.mode.threeWay"))
			})

			ui.Button(st.Locale.TR("palette.askAi")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				relPath := rs.ConflictPath.Peek()
				if st.Ctx == nil || ws == nil || relPath == "" {
					return
				}
				ai.OpenPreview(st, "conflict", func(ctx context.Context) (app.AIPreviewPayload, error) {
					return st.Ctx.BuildConflictExplainPreview(ctx, ws.ID, rs.RepoID, relPath)
				}, st.Locale.T("commits.action.copy"), nil)
			})

			finish := func(keepDeletion bool) {
				ws := st.ActiveWorkspace.Peek()
				path := rs.ConflictPath.Peek()
				if st.Ctx == nil || ws == nil || path == "" {
					return
				}
				if keepDeletion {
					if missingPath.Peek() != path {
						return
					}
				} else if !conflictReady(path, loadedPath.Peek(), len(blocks.Peek())) {
					return
				}
				content := mergedText.Peek()
				state.RunTask(st, "resolve-conflict:"+rs.RepoID+":"+path, func(ctx context.Context) (struct{}, error) {
					if keepDeletion {
						return struct{}{}, st.Ctx.KeepConflictDeletion(ctx, ws.ID, rs.RepoID, path)
					}
					return struct{}{}, st.Ctx.ResolveConflict(ctx, ws.ID, rs.RepoID, path, content)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					if rs.ConflictPath.Peek() == path {
						rs.DetailMode.Set(state.DetailDiff)
					}
					ui.Current().Toast(st.Locale.T("conflicts.marked", i18n.P("path", path)))
					st.RefreshActiveRepo()
				})
			}
			ui.Show(func() bool { return readFailed.Get() }, func() {
				ui.Button(st.Locale.TR("common.retry")).OnClick(func() { load(rs.ConflictPath.Peek()) })
			})
			ui.Show(func() bool { return missingPath.Get() != "" && rs.ConflictPath.Get() == missingPath.Get() }, func() {
				ui.Button(st.Locale.TR("conflicts.keepDeletion")).OnClick(func() { finish(true) })
			})
			ui.PrimaryButton(st.Locale.TR("conflicts.markResolved")).Disabled(func() bool {
				return !conflictReady(rs.ConflictPath.Get(), loadedPath.Get(), len(blocks.Get()))
			}).OnClick(func() { finish(false) })
		})

		ui.Dynamic(func() {
			path := loadedPath.Get()
			if path == "" || path != rs.ConflictPath.Get() {
				return
			}
			m := mode.Get()
			if m == 1 {
				renderThreeWayEditor(st, rs, mergedText)
				return
			}
			renderQuickHunkBlocks(st, blocks, mergedText, activeBlock)
		})
	})
}

func conflictReady(selectedPath, loadedPath string, blockCount int) bool {
	return selectedPath != "" && selectedPath == loadedPath && blockCount == 0
}

func renderQuickHunkBlocks(st *state.AppState, blocks *ui.Memo[[]ConflictBlock], mergedText *ui.Signal[string], activeBlock *ui.Signal[int]) {
	ui.ScrollView().Style(kit.FillAll, s.Padding(12), s.Gap(12)).Children(func() {
		ui.Show(func() bool { return len(blocks.Get()) == 0 }, func() {
			kit.EmptyState(
				st.Locale.TR("conflicts.noConflicts"),
				st.Locale.TR("conflicts.emptyList"),
			)
		}, func() {
			ui.For(blocks, func(b ConflictBlock) int { return b.Index }, func(b ConflictBlock) {
				idx := b.Index
				ui.Column().Style(kit.Card, s.Width(s.Fill), s.Dynamic(func() s.Attr {
					if activeBlock.Get() == idx {
						return s.BorderColor(s.Palette.Accent)
					}
					return s.BorderColor(s.Palette.Border)
				})).Children(func() {
					ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
						ui.Text(st.Locale.TR("conflicts.blockTitle",
							i18n.P("num", b.Index+1),
							i18n.P("start", b.StartLine+1),
							i18n.P("end", b.EndLine+1),
						)).Style(s.FontSize(12), s.FontWeight(s.Semibold))
						ui.Row().Style(s.Gap(6)).Children(func() {
							ui.Button(st.Locale.TR("conflicts.useOurs")).OnClick(func() {
								mergedText.Update(func(c string) string { return ResolveBlockInContent(c, b.Index, ResolveOurs) })
							})
							ui.Button(st.Locale.TR("conflicts.useTheirs")).OnClick(func() {
								mergedText.Update(func(c string) string { return ResolveBlockInContent(c, b.Index, ResolveTheirs) })
							})
							ui.PrimaryButton(st.Locale.TR("conflicts.acceptBoth")).OnClick(func() {
								mergedText.Update(func(c string) string { return ResolveBlockInContent(c, b.Index, ResolveBoth) })
							})
						})
					})
					ui.Row().Style(s.Gap(8), s.Width(s.Fill)).Children(func() {
						conflictSideBox(func() string { return st.Locale.R("conflicts.sides.ours") + " (" + b.OursLabel + ")" }, b.Ours)
						conflictSideBox(func() string { return st.Locale.R("conflicts.sides.theirs") + " (" + b.TheirLabel + ")" }, b.Theirs)
					})
				})
			})
		})
	})
}

func conflictSideBox(title func() string, body string) {
	ui.Column().Style(s.Grow(1), s.Padding(8), s.Radius(6), s.Background(s.Palette.Background), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Gap(4)).Children(func() {
		ui.Text(title).Style(kit.MutedSmall, s.FontWeight(s.Semibold))
		ui.Text(body).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(11))
	})
}

func renderThreeWayEditor(st *state.AppState, rs *state.RepoUIState, mergedText *ui.Signal[string]) {
	buf := editor.NewBuffer(mergedText.Peek())
	if lang := editor.LanguageFor(rs.ConflictPath.Peek()); lang != nil {
		buf.SetLanguage(lang)
	}
	edState := &editor.State{
		Buffer: buf,
		Font:   editor.Font{Family: theme.DefaultMonoFamily, Size: st.Theme.MonoSize.Peek()},
	}
	ui.Column().Style(kit.FillAll, s.Padding(8), s.Gap(8)).Children(func() {
		ui.Dynamic(func() {
			sides := rs.ConflictSide.Get()
			if sides == nil {
				return
			}
			val := func(p *string) string {
				if p == nil {
					return st.Locale.R("conflicts.sides.missing")
				}
				return *p
			}
			ui.Row().Style(s.Height(160), s.Gap(8), s.Width(s.Fill)).Children(func() {
				sidePreviewCard(func() string { return st.Locale.R("conflicts.sides.base") + " (:1:)" }, val(sides.Base))
				sidePreviewCard(func() string { return st.Locale.R("conflicts.sides.ours") + " (:2:)" }, val(sides.Ours))
				sidePreviewCard(func() string { return st.Locale.R("conflicts.sides.theirs") + " (:3:)" }, val(sides.Theirs))
			})
		})
		ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("conflicts.editorAria")).Style(kit.MutedSmall)
			ui.Button(st.Locale.TR("conflicts.syncBuffer")).OnClick(func() {
				mergedText.Set(buf.String())
			})
		})
		editor.View(edState).Style(s.Grow(1), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
	})
}

func sidePreviewCard(title func() string, content string) {
	ui.Column().Style(s.Grow(1), s.Height(s.Fill), s.Padding(6), s.Radius(6), s.Background(s.Palette.Surface), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Gap(4)).Children(func() {
		ui.Text(title).Style(kit.MutedSmall, s.FontWeight(s.Semibold))
		ui.ScrollView().Style(s.Grow(1), s.Width(s.Fill)).Children(func() {
			ui.Text(content).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(11))
		})
	})
}
