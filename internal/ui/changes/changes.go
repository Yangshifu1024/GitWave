package changes

import (
	"context"
	"fmt"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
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
				ui.SplitVerticalPercent(st.Layout.ChangesEditorPct, topSplit, func() {
					Composer(st, rs)
				}).Reset(81).Limits(ui.SplitLimits{
					FirstMin:  160,
					SecondMin: 116,
				}).Style(kit.FillAll)
			})
		})
	})
}

func hasDiscardableUnstagedFiles(files []domain.FileChange) bool {
	for _, f := range files {
		if !f.Staged && f.Kind != domain.FileStatusKindRenamed {
			return true
		}
	}
	return false
}

func discardableUnstagedFiles(files []domain.FileChange) []domain.FileChange {
	var out []domain.FileChange
	for _, f := range files {
		if !f.Staged && f.Kind != domain.FileStatusKindRenamed {
			out = append(out, f)
		}
	}
	return out
}

func findFileChange(files []domain.FileChange, path string, staged bool) (domain.FileChange, bool) {
	if path == "" {
		return domain.FileChange{}, false
	}
	for _, f := range files {
		if f.Path == path && f.Staged == staged {
			return f, true
		}
	}
	return domain.FileChange{}, false
}

// stagedPaths includes the index deletion belonging to a staged rename.
func stagedPaths(files []domain.FileChange) []string {
	var paths []string
	seen := make(map[string]bool)
	add := func(path string) {
		if !seen[path] {
			paths = append(paths, path)
			seen[path] = true
		}
	}
	for _, file := range files {
		if !file.Staged {
			continue
		}
		add(file.Path)
		if file.Kind == domain.FileStatusKindRenamed && file.OldPath != nil {
			add(*file.OldPath)
		}
	}
	return paths
}

func confirmDiscardFiles(st *state.AppState, rs *state.RepoUIState, files []domain.FileChange) {
	files = discardableUnstagedFiles(files)
	if len(files) == 0 || st.ActiveWorkspace.Peek() == nil {
		return
	}
	paths := make([]string, 0, len(files))
	hasUntracked := false
	for _, f := range files {
		paths = append(paths, f.Path)
		if f.Kind == domain.FileStatusKindUntracked {
			hasUntracked = true
		}
	}

	var title, desc, confirmBtn string
	if len(files) == 1 {
		f := files[0]
		title = st.Locale.T("changes.discard.singleTitle", i18n.P("path", f.Path))
		if f.Kind == domain.FileStatusKindUntracked {
			desc = st.Locale.T("changes.discard.singleUntrackedDescription", i18n.P("path", f.Path))
			confirmBtn = st.Locale.T("changes.discard.deleteFile")
		} else {
			desc = st.Locale.T("changes.discard.singleTrackedDescription", i18n.P("path", f.Path))
			confirmBtn = st.Locale.T("changes.action.discard")
		}
	} else {
		count := len(files)
		title = st.Locale.T("changes.discard.multiTitle", i18n.P("files", count))
		if hasUntracked {
			desc = st.Locale.T("changes.discard.multiUntrackedDescription", i18n.P("files", count))
		} else {
			desc = st.Locale.T("changes.discard.multiTrackedDescription", i18n.P("files", count))
		}
		confirmBtn = st.Locale.T("changes.discard.multiConfirm", i18n.P("files", count))
	}

	st.OpenConfirm(title, desc, confirmBtn, true, func() {
		ws := st.ActiveWorkspace.Peek()
		if st.Ctx == nil || ws == nil {
			return
		}
		runRepoMutation(st, rs.RepoID, "discard", func(ctx context.Context) error {
			return st.Ctx.DiscardChanges(ctx, ws.ID, rs.RepoID, paths)
		})
	})
}

func renderChangesToolbar(st *state.AppState, rs *state.RepoUIState) {
	toolbarDivider := func() {
		ui.Box().Style(
			s.Width(1),
			s.Height(16),
			s.Background(s.Palette.Border),
			s.Margin(0, 2),
			s.NoShrink(true),
		)
	}
	dangerStyle := func(disabled func() bool) s.Attr {
		return s.When(func() bool { return !disabled() }, s.Of(
			s.TextColor(s.Palette.Danger),
			s.BorderColor(s.Palette.Danger.Alpha(0.45)),
		))
	}

	ui.Row().Style(
		s.MinHeight(46),
		s.Width(s.Fill),
		s.Padding(6, 12),
		s.Gap(8),
		s.Align(s.Center),
		s.Justify(s.SpaceBetween),
		s.Wrap(true),
		kit.BorderBottom,
	).Children(func() {
		ui.Row().Style(s.Gap(8), s.Align(s.Center), s.NoShrink(true)).Children(func() {
			ui.Text(st.Locale.TR("app.workbench.changes")).Style(s.FontSize(14), s.FontWeight(s.Semibold))
			ui.Badge(func() string { return fmt.Sprintf("%d", rs.ChangeCount()) })
		})

		ui.Row().Style(s.Gap(6), s.Align(s.Center), s.Wrap(true)).Children(func() {
			// Group 1: Bulk working copy actions
			ui.Button(st.Locale.TR("changes.action.stageAll")).Disabled(func() bool {
				ws := st.ActiveWorkspace.Get()
				files := rs.WorkingCopy.Get().Files
				if ws == nil {
					return true
				}
				for _, f := range files {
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
				ws := st.ActiveWorkspace.Get()
				files := rs.WorkingCopy.Get().Files
				if ws == nil {
					return true
				}
				for _, f := range files {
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
				paths := stagedPaths(rs.WorkingCopy.Peek().Files)
				runRepoMutation(st, rs.RepoID, "unstage-all", func(ctx context.Context) error {
					return st.Ctx.UnstageFiles(ctx, ws.ID, rs.RepoID, paths)
				})
			})

			discardAllDisabled := func() bool {
				ws := st.ActiveWorkspace.Get()
				files := rs.WorkingCopy.Get().Files
				return ws == nil || !hasDiscardableUnstagedFiles(files)
			}
			ui.Button(st.Locale.TR("changes.action.discardAll")).
				Style(dangerStyle(discardAllDisabled)).
				Disabled(discardAllDisabled).
				OnClick(func() {
					confirmDiscardFiles(st, rs, discardableUnstagedFiles(rs.WorkingCopy.Peek().Files))
				})

			toolbarDivider()

			// Group 2: Selected file actions
			ui.Button(st.Locale.TR("changes.action.stage")).Disabled(func() bool {
				ws := st.ActiveWorkspace.Get()
				files := rs.WorkingCopy.Get().Files
				selPath := rs.SelectedFile.Get()
				selStaged := rs.SelectedFileStaged.Get()
				if ws == nil || selStaged {
					return true
				}
				_, ok := findFileChange(files, selPath, false)
				return !ok
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				selPath := rs.SelectedFile.Peek()
				selStaged := rs.SelectedFileStaged.Peek()
				if st.Ctx == nil || ws == nil || selPath == "" || selStaged {
					return
				}
				runRepoMutation(st, rs.RepoID, "stage-one", func(ctx context.Context) error {
					return st.Ctx.StageFiles(ctx, ws.ID, rs.RepoID, []string{selPath})
				})
			})

			ui.Button(st.Locale.TR("changes.action.unstage")).Disabled(func() bool {
				ws := st.ActiveWorkspace.Get()
				files := rs.WorkingCopy.Get().Files
				selPath := rs.SelectedFile.Get()
				selStaged := rs.SelectedFileStaged.Get()
				if ws == nil || !selStaged {
					return true
				}
				_, ok := findFileChange(files, selPath, true)
				return !ok
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				selPath := rs.SelectedFile.Peek()
				selStaged := rs.SelectedFileStaged.Peek()
				if st.Ctx == nil || ws == nil || selPath == "" || !selStaged {
					return
				}
				file, found := findFileChange(rs.WorkingCopy.Peek().Files, selPath, true)
				if !found {
					return
				}
				paths := stagedPaths([]domain.FileChange{file})
				runRepoMutation(st, rs.RepoID, "unstage-one", func(ctx context.Context) error {
					return st.Ctx.UnstageFiles(ctx, ws.ID, rs.RepoID, paths)
				})
			})

			discardOneDisabled := func() bool {
				ws := st.ActiveWorkspace.Get()
				files := rs.WorkingCopy.Get().Files
				selPath := rs.SelectedFile.Get()
				selStaged := rs.SelectedFileStaged.Get()
				if ws == nil || selStaged {
					return true
				}
				f, ok := findFileChange(files, selPath, false)
				return !ok || f.Kind == domain.FileStatusKindRenamed
			}
			ui.Button(st.Locale.TR("changes.discard.menu")).
				Style(dangerStyle(discardOneDisabled)).
				Disabled(discardOneDisabled).
				OnClick(func() {
					if st.ActiveWorkspace.Peek() == nil || rs.SelectedFileStaged.Peek() {
						return
					}
					f, ok := findFileChange(rs.WorkingCopy.Peek().Files, rs.SelectedFile.Peek(), false)
					if !ok || f.Kind == domain.FileStatusKindRenamed {
						return
					}
					confirmDiscardFiles(st, rs, []domain.FileChange{f})
				})

			toolbarDivider()

			// Group 3: Repository & in-progress Git flow actions
			ui.Button(func() string { return st.Locale.R("changes.editGitignore") + "…" }).
				Disabled(func() bool { return st.ActiveWorkspace.Get() == nil }).
				OnClick(func() {
					st.OpenDialog(state.DialogIgnoreRules)
				})

			ui.Show(func() bool { return rs.RepoOpState.Get() == app.RepoStateMerging }, func() {
				toolbarDivider()
				abortDisabled := func() bool { return st.ActiveWorkspace.Get() == nil }
				ui.Button(func() string { return st.Locale.R("conflicts.abortMerge") + "…" }).
					Style(dangerStyle(abortDisabled)).
					Disabled(abortDisabled).
					OnClick(func() {
						ws := st.ActiveWorkspace.Peek()
						if ws == nil {
							return
						}
						st.OpenConfirm(
							st.Locale.T("conflicts.abortMerge"),
							st.Locale.T("conflicts.abortMergeConfirm"),
							st.Locale.T("conflicts.abortMerge"),
							true,
							func() {
								curWS := st.ActiveWorkspace.Peek()
								if st.Ctx == nil || curWS == nil {
									return
								}
								runRepoMutation(st, rs.RepoID, "abort-merge", func(ctx context.Context) error {
									return st.Ctx.AbortMerge(ctx, curWS.ID, rs.RepoID)
								})
							},
						)
					})
			})

			ui.Show(func() bool { return rs.RepoOpState.Get() == app.RepoStateRebasing }, func() {
				toolbarDivider()
				ui.Button(st.Locale.TR("branches.irebase.continue")).
					Disabled(func() bool { return st.ActiveWorkspace.Get() == nil }).
					OnClick(func() {
						ws := st.ActiveWorkspace.Peek()
						if st.Ctx == nil || ws == nil {
							return
						}
						state.RunTask(st, "rebase-cont", func(ctx context.Context) (bool, error) {
							return st.Ctx.RebaseContinue(ctx, ws.ID, rs.RepoID)
						}, func(_ bool, err error) {
							if err != nil {
								st.ShowError(err)
							}
							st.RefreshActiveRepo()
						})
					})
			})
		})
	})
}
