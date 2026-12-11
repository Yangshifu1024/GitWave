package changes

import (
	"context"
	"path/filepath"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

type changeGroups struct {
	unstaged, staged []*domain.FileChange
}

// groupChanges shares the immutable snapshot's file metadata with virtual rows.
func groupChanges(files []domain.FileChange) changeGroups {
	stagedCount := 0
	for i := range files {
		if files[i].Staged {
			stagedCount++
		}
	}
	rows := make([]*domain.FileChange, len(files))
	split := len(files) - stagedCount
	groups := changeGroups{unstaged: rows[:0:split], staged: rows[split:split]}
	for i := range files {
		f := &files[i]
		if f.Staged {
			groups.staged = append(groups.staged, f)
		} else {
			groups.unstaged = append(groups.unstaged, f)
		}
	}
	return groups
}

// FileList renders conflict, unstaged and staged rows for the active working copy.
func FileList(st *state.AppState, rs *state.RepoUIState) {
	groups := ui.NewMemoFunc(func() changeGroups { return groupChanges(rs.WorkingCopy.Get().Files) }, nil)
	unstagedItems := ui.NewMemoFunc(func() []*domain.FileChange { return groups.Get().unstaged }, nil)
	stagedItems := ui.NewMemoFunc(func() []*domain.FileChange { return groups.Get().staged }, nil)
	selectedKey := ui.NewSignal("")
	ui.Watch(func() [2]any {
		return [2]any{rs.SelectedFile.Get(), rs.SelectedFileStaged.Get()}
	}, func(v, _ [2]any) {
		p := v[0].(string)
		staged := v[1].(bool)
		if p == "" {
			selectedKey.Set("")
			return
		}
		if staged {
			selectedKey.Set("staged:" + p)
		} else {
			selectedKey.Set("unstaged:" + p)
		}
	})

	ui.Column().Style(kit.FillAll).Children(func() {
		// 1. Unmerged conflicts section when present
		ui.Show(func() bool { return len(rs.Conflicts.Get()) > 0 }, func() {
			ui.Row().Style(s.Padding(6, 10), s.Align(s.Center), s.Justify(s.SpaceBetween), s.Background(s.Palette.Danger.Alpha(0.10))).Children(func() {
				ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
					ui.Icon(icons.AlertTriangle).Style(s.Width(13), s.Height(13), s.TextColor(s.Palette.Danger))
					ui.Text(func() string {
						return st.Locale.R("app.workbench.conflicts", i18n.P("count", len(rs.Conflicts.Get())))
					}).Style(s.FontSize(11), s.FontWeight(s.Semibold), s.TextColor(s.Palette.Danger))
				})
			})
			ui.For(rs.Conflicts, func(cf gitcli.ConflictFile) string { return "conflict:" + cf.Path }, func(cf gitcli.ConflictFile) {
				ui.Row().Style(
					s.Padding(5, 10),
					s.Gap(6),
					s.Align(s.Center),
					s.Hover(s.Background(s.Palette.SurfaceHover)),
				).Children(func() {
					ui.Icon(icons.AlertTriangle).Style(s.Width(13), s.Height(13), s.TextColor(s.Palette.Danger))
					ui.Text(cf.Path).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
					ui.Button(st.Locale.TR("conflicts.banner.resolve")).OnClick(func() {
						if ws := st.ActiveWorkspace.Peek(); ws != nil {
							st.LoadConflictSides(ws.ID, rs.RepoID, cf.Path)
						}
					})
				}).OnClick(func() {
					if ws := st.ActiveWorkspace.Peek(); ws != nil {
						st.LoadConflictSides(ws.ID, rs.RepoID, cf.Path)
					}
				})
			})
		})

		// 2. Unstaged section (top, collapsible)
		kit.DisclosureHeader(
			st.Locale.TR("changes.section.unstaged"),
			rs.UnstagedExpanded,
			func() int { return len(unstagedItems.Get()) },
			func() {
				ui.Button(st.Locale.TR("changes.action.stageAll")).Disabled(func() bool { return len(unstagedItems.Get()) == 0 }).OnClick(func() {
					ws := st.ActiveWorkspace.Peek()
					if st.Ctx == nil || ws == nil {
						return
					}
					runRepoMutation(st, rs.RepoID, "stage-all", func(ctx context.Context) error {
						return st.Ctx.StageAll(ctx, ws.ID, rs.RepoID)
					})
				})
			},
		)

		ui.Show(rs.UnstagedExpanded, func() {
			ui.List(unstagedItems, func(f *domain.FileChange) string { return f.Path }, func(f *domain.FileChange, r ui.ListRow) {
				renderFileRow(st, rs, selectedKey, *f)
			}).RowHeight(28).Style(s.Grow(1), s.Width(s.Fill), s.MinHeight(60))
		})

		// 3. Staged section (bottom, collapsible)
		kit.DisclosureHeader(
			st.Locale.TR("changes.section.staged"),
			rs.StagedExpanded,
			func() int { return len(stagedItems.Get()) },
			func() {
				ui.Button(st.Locale.TR("changes.action.unstageAll")).Disabled(func() bool { return len(stagedItems.Get()) == 0 }).OnClick(func() {
					ws := st.ActiveWorkspace.Peek()
					if st.Ctx == nil || ws == nil {
						return
					}
					paths := stagedPaths(rs.WorkingCopy.Peek().Files)
					runRepoMutation(st, rs.RepoID, "unstage-all", func(ctx context.Context) error {
						return st.Ctx.UnstageFiles(ctx, ws.ID, rs.RepoID, paths)
					})
				})
			},
		)

		ui.Show(rs.StagedExpanded, func() {
			ui.List(stagedItems, func(f *domain.FileChange) string { return f.Path }, func(f *domain.FileChange, r ui.ListRow) {
				renderFileRow(st, rs, selectedKey, *f)
			}).RowHeight(28).Style(s.Height(150), s.Width(s.Fill))
		})
	})
}

func renderFileRow(st *state.AppState, rs *state.RepoUIState, selectedKey *ui.Signal[string], f domain.FileChange) {
	key := "unstaged:" + f.Path
	if f.Staged {
		key = "staged:" + f.Path
	}
	base := filepath.Base(f.Path)
	dir := filepath.Dir(f.Path)
	if dir == "." {
		dir = ""
	}

	checked := ui.NewSignal(f.Staged)
	ui.Watch(func() bool { return checked.Get() }, func(val, prev bool) {
		if val == f.Staged {
			return
		}
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil {
			return
		}
		runRepoMutation(st, rs.RepoID, "toggle-stage", func(ctx context.Context) error {
			if f.Staged {
				return st.Ctx.UnstageFiles(ctx, ws.ID, rs.RepoID, stagedPaths([]domain.FileChange{f}))
			}
			return st.Ctx.StageFiles(ctx, ws.ID, rs.RepoID, []string{f.Path})
		})
	})

	ui.Row().Style(
		s.Padding(3, 8),
		s.Gap(6),
		s.Align(s.Center),
		s.Width(s.Fill),
		s.When(func() bool { return selectedKey.Get() == key }, s.Background(s.Palette.Selection)),
		s.Hover(s.Background(s.Palette.SurfaceHover)),
	).Children(func() {
		ui.Checkbox(checked, "")
		kit.FileStatusIcon(string(f.Kind))
		ui.Text(base).Style(s.FontSize(12), s.SingleLine(true))
		if dir != "" {
			ui.Text(dir).Style(kit.MutedSmall, s.SingleLine(true), s.Grow(1))
		} else {
			ui.Spacer()
		}
		ui.Dynamic(func() {
			counts := rs.LineCounts.Get()[gitcli.LineCountKey{Path: f.Path, Staged: f.Staged}]
			kit.DiffStatPill(counts[0], counts[1])
		})
	}).OnClick(func() {
		rs.SelectedFile.Set(f.Path)
		rs.SelectedFileStaged.Set(f.Staged)
		rs.SelectedLineStart.Set(-1)
		rs.SelectedLineEnd.Set(-1)
		rs.DetailMode.Set(state.DetailDiff)
		if ws := st.ActiveWorkspace.Peek(); ws != nil {
			st.LoadWorkdirFileDiff(ws.ID, rs.RepoID, f.Path, f.Staged, false)
		}
	}).ContextMenu(func(m *ui.Menu) {
		m.Item(st.Locale.T("commits.inspect.fileHistory")).OnClick(func() { rs.OpenFileHistory(f.Path) })
		ws := st.ActiveWorkspace.Peek()
		if ws == nil || st.Ctx == nil {
			return
		}
		if f.Staged {
			m.Item(st.Locale.T("changes.action.unstage")).OnClick(func() {
				runRepoMutation(st, rs.RepoID, "unstage-one", func(ctx context.Context) error {
					return st.Ctx.UnstageFiles(ctx, ws.ID, rs.RepoID, stagedPaths([]domain.FileChange{f}))
				})
			})
		} else {
			m.Item(st.Locale.T("changes.action.stage")).OnClick(func() {
				runRepoMutation(st, rs.RepoID, "stage-one", func(ctx context.Context) error {
					return st.Ctx.StageFiles(ctx, ws.ID, rs.RepoID, []string{f.Path})
				})
			})
			m.Item(st.Locale.T("changes.discard.menu")).Danger().Disabled(f.Kind == domain.FileStatusKindRenamed).OnClick(func() {
				confirmDiscardFiles(st, rs, []domain.FileChange{f})
			})
		}
		m.Separator()
		m.Item(st.Locale.T("diff.file.blame")).OnClick(func() {
			st.LoadBlame(ws.ID, rs.RepoID, f.Path)
		})
		m.Item(st.Locale.T("changes.ignore.menu")).OnClick(func() {
			st.IgnoreFileTarget.Set(f.Path)
			st.OpenDialog(state.DialogIgnoreFile)
		})
		m.Item(st.Locale.T("changes.copyRelativePath")).OnClick(func() {
			ui.Current().WriteClipboard(f.Path)
		})
	})
}

func runRepoMutation(st *state.AppState, repoID, key string, fn func(context.Context) error) {
	state.RunTask(st, key+":"+repoID, func(ctx context.Context) (struct{}, error) {
		return struct{}{}, fn(ctx)
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
			if key == "discard" {
				st.RefreshActiveRepo()
			}
			return
		}
		st.RefreshActiveRepo()
	})
}
