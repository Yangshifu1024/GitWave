package changes

import (
	"context"
	"fmt"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// View renders the 1:1 legacy Changes perspective:
// RepositoryContextBar -> Changes Toolbar -> Vertical Split [ (FileList | Diff/Conflict/Blame) / Full-Width CommitComposer ].
func View(st *state.AppState, renderBlame func(rs *state.RepoUIState)) {
	ui.Dynamic(func() {
		repo := st.ActiveRepoReactive()
		if repo == nil {
			kit.EmptyState(
				st.Locale.TR("app.emptyState.noRepoTitle"),
				st.Locale.TR("app.emptyState.noRepoDescription"),
			)
			return
		}
		rs := st.RepoState(repo.ID)

		rightPane := func() {
			ui.DynamicOn(func() state.DetailMode { return rs.DetailMode.Get() }, func(mode state.DetailMode) {
				switch mode {
				case state.DetailConflict:
					ConflictResolver(st, rs)
				case state.DetailBlame:
					if renderBlame != nil {
						renderBlame(rs)
						return
					}
					DiffPane(st, rs)
				default:
					DiffPane(st, rs)
				}
			})
		}

		ui.Column().Style(kit.FillAll).Children(func() {
			branches.RepositoryContextBar(st, rs)
			renderChangesToolbar(st, rs)

			topSplit := func() {
				ui.SplitPercent(st.Layout.ChangesFilesPct, func() {
					FileList(st, rs)
				}, rightPane).Reset(29.3).Limits(ui.SplitLimits{
					FirstMin:  220,
					SecondMin: 320,
				}).Style(kit.FillAll)
			}

			ui.Box().Style(s.Grow(1), s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
				ui.Show(st.Layout.Focused, func() {
					rightPane()
				}, func() {
					ui.SplitVerticalPercent(st.Layout.ChangesEditorPct, topSplit, func() {
						Composer(st, rs)
					}).Reset(81).Limits(ui.SplitLimits{
						FirstMin:  160,
						SecondMin: 116,
					}).Style(kit.FillAll)
				})
			})
		})
	})
}

func renderChangesToolbar(st *state.AppState, rs *state.RepoUIState) {
	ui.Row().Style(
		s.Height(46),
		s.Width(s.Fill),
		s.Padding(0, 12),
		s.Gap(8),
		s.Align(s.Center),
		kit.BorderBottom,
	).Children(func() {
		kit.ToolbarIconButton(icons.Sidebar, st.Locale.TR("app.workbench.toggleSidebar"), func() {
			st.Layout.NavigatorVisible.Update(func(v bool) bool { return !v })
		})
		ui.Text(st.Locale.TR("app.workbench.changes")).Style(s.FontSize(14), s.FontWeight(s.Semibold))
		ui.Badge(func() string { return fmt.Sprintf("%d", rs.ChangeCount()) })

		ui.Spacer()

		// Stage All & Unstage All
		ui.Button(st.Locale.TR("changes.action.stageAll")).Disabled(func() bool {
			for _, f := range rs.WorkingCopy.Get().Files {
				if !f.Staged {
					return false
				}
			}
			return true
		}).OnClick(func() {
			ws := st.ActiveWorkspace.Peek()
			if st.Ctx == nil || ws == nil {
				return
			}
			runRepoMutation(st, rs.RepoID, "stage-all", func(ctx context.Context) error {
				return st.Ctx.StageAll(ctx, ws.ID, rs.RepoID)
			})
		})

		ui.Button(st.Locale.TR("changes.action.unstageAll")).Disabled(func() bool {
			for _, f := range rs.WorkingCopy.Get().Files {
				if f.Staged {
					return false
				}
			}
			return true
		}).OnClick(func() {
			ws := st.ActiveWorkspace.Peek()
			if st.Ctx == nil || ws == nil {
				return
			}
			var paths []string
			for _, f := range rs.WorkingCopy.Peek().Files {
				if f.Staged {
					paths = append(paths, f.Path)
				}
			}
			runRepoMutation(st, rs.RepoID, "unstage-all", func(ctx context.Context) error {
				return st.Ctx.UnstageFiles(ctx, ws.ID, rs.RepoID, paths)
			})
		})

		ui.Dynamic(func() {
			ui.MenuButton(st.Locale.R("app.workbench.more"), func(m *ui.Menu) {
				ws := st.ActiveWorkspace.Peek()
				selPath := rs.SelectedFile.Peek()
				selStaged := rs.SelectedFileStaged.Peek()
				op := rs.RepoOpState.Peek()

				m.Item(st.Locale.T("changes.action.stage")).Disabled(selPath == "" || selStaged || ws == nil).OnClick(func() {
					runRepoMutation(st, rs.RepoID, "stage-one", func(ctx context.Context) error {
						return st.Ctx.StageFiles(ctx, ws.ID, rs.RepoID, []string{selPath})
					})
				})
				m.Item(st.Locale.T("changes.action.unstage")).Disabled(selPath == "" || !selStaged || ws == nil).OnClick(func() {
					runRepoMutation(st, rs.RepoID, "unstage-one", func(ctx context.Context) error {
						return st.Ctx.UnstageFiles(ctx, ws.ID, rs.RepoID, []string{selPath})
					})
				})
				m.Item(st.Locale.T("changes.discard.menu")).Danger().Disabled(selPath == "" || selStaged || ws == nil).OnClick(func() {
					st.OpenConfirm(
						st.Locale.T("changes.discard.singleTitle", i18n.P("path", selPath)),
						st.Locale.T("changes.discard.singleTrackedDescription", i18n.P("path", selPath)),
						st.Locale.T("changes.action.discard"),
						true,
						func() {
							runRepoMutation(st, rs.RepoID, "discard-one", func(ctx context.Context) error {
								return st.Ctx.DiscardChanges(ctx, ws.ID, rs.RepoID, []string{selPath})
							})
						},
					)
				})
				m.Separator()
				m.Item(st.Locale.T("changes.editGitignore") + "…").OnClick(func() {
					st.OpenDialog(state.DialogIgnoreRules)
				})
				if op == app.RepoStateMerging {
					m.Separator()
					m.Item(st.Locale.T("conflicts.abortMerge") + "…").Danger().OnClick(func() {
						st.OpenConfirm(
							st.Locale.T("conflicts.abortMerge"),
							st.Locale.T("conflicts.abortMergeConfirm"),
							st.Locale.T("conflicts.abortMerge"),
							true,
							func() {
								runRepoMutation(st, rs.RepoID, "abort-merge", func(ctx context.Context) error {
									return st.Ctx.AbortMerge(ctx, ws.ID, rs.RepoID)
								})
							},
						)
					})
				}
				if op == app.RepoStateRebasing {
					m.Separator()
					m.Item(st.Locale.T("branches.irebase.continue")).OnClick(func() {
						state.RunTask(st, "rebase-cont", func(ctx context.Context) (bool, error) {
							return st.Ctx.RebaseContinue(ctx, ws.ID, rs.RepoID)
						}, func(_ bool, err error) {
							if err != nil {
								st.ShowError(err)
							}
							st.RefreshActiveRepo()
						})
					})
				}
			})
		})

		ui.Button(func() string {
			if st.Layout.Focused.Get() {
				return st.Locale.R("app.workbench.restore")
			}
			return st.Locale.R("app.workbench.focus")
		}).OnClick(func() {
			st.Layout.Focused.Update(func(v bool) bool { return !v })
		})
	})
}
