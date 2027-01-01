package branches

import (
	"context"
	"fmt"
	"path/filepath"
	"strings"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// WorktreesDialog lists, creates, opens, and removes Git worktrees.
func WorktreesDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	wtPath := ui.NewSignal("")
	wtBranch := ui.NewSignal("")
	createBranch := ui.NewSignal(true)

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogWorktrees }, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(640), s.MaxHeight(540), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("repo.worktrees.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))

		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.TextInput(wtPath).Placeholder(st.Locale.TR("repo.worktrees.pathPlaceholder")).Style(s.Grow(1))
			ui.Button(st.Locale.TR("common.browse")).OnClick(func() {
				paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
					Title:             st.Locale.T("repo.worktrees.chooseParent"),
					Directory:         true,
					CreateDirectories: true,
				})
				if err == nil && len(paths) > 0 {
					wtPath.Set(paths[0])
				}
			})
			ui.TextInput(wtBranch).Placeholder(st.Locale.TR("commits.worktree.branchNamePlaceholder")).Style(s.Width(140))
			ui.Dynamic(func() {
				ui.Checkbox(createBranch, st.Locale.R("repo.worktrees.newBranch"))
			})
			ui.PrimaryButton(st.Locale.TR("common.add")).Disabled(func() bool {
				return strings.TrimSpace(wtPath.Get()) == ""
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				if st.Ctx == nil || ws == nil || repo == nil {
					return
				}
				p := strings.TrimSpace(wtPath.Peek())
				b := strings.TrimSpace(wtBranch.Peek())
				cb := createBranch.Peek()
				state.RunMutation(st, repo.ID, func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.AddWorktree(ctx, ws.ID, repo.ID, p, b, cb)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					wtPath.Set("")
					wtBranch.Set("")
					st.RefreshActiveRepo()
				})
			})
		})

		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return
			}
			rs := st.RepoState(repo.ID)
			ui.List(rs.Worktrees, func(wt domain.WorktreeInfo) string { return wt.Path }, func(wt domain.WorktreeInfo, r ui.ListRow) {
				ui.Row().Style(s.Padding(6, 8), s.Gap(8), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
					ui.Column().Style(s.Grow(1), s.Gap(2)).Children(func() {
						ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
							ui.Text(wt.Name).Style(s.FontSize(12), s.FontWeight(s.Semibold))
							if wt.IsMain {
								ui.Badge(st.Locale.TR("repo.worktrees.main"))
							}
							if wt.IsLocked {
								ui.Badge(st.Locale.TR("repo.worktrees.locked"))
							}
							if wt.Branch != nil {
								ui.Badge(*wt.Branch)
							}
						})
						ui.Text(wt.Path).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.SingleLine(true))
					})
					ui.Button(st.Locale.TR("common.open")).OnClick(func() { openWorktreeRepo(st, wt) })
					if !wt.IsMain {
						ui.Button(st.Locale.TR("common.remove")).OnClick(func() { confirmRemoveWorktree(st, repo.ID, wt) })
					}
				})
			}).RowHeight(46).Style(s.Height(280), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
		})

		ui.Row().Style(s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogWorktrees {
			st.CloseDialog()
		}
	})
}

// WorktreesSidebarSection renders the inline collapsible Worktrees list in Sidebar.
func WorktreesSidebarSection(st *state.AppState, rs *state.RepoUIState) {
	open := rs.WorktreesSectionOpen
	if open == nil {
		open = ui.NewSignal(false)
	}
	kit.DisclosureHeader(st.Locale.TR("repo.worktrees.title"), open, func() int { return len(rs.Worktrees.Get()) }, func() {
		kit.ToolbarIconButton(icons.Plus, st.Locale.TR("commits.worktree.createTitle"), func() {
			st.OpenDialog(state.DialogWorktrees)
		})
	})
	ui.Show(open, func() {
		ui.Show(func() bool { return len(rs.Worktrees.Get()) == 0 }, func() {
			ui.Text(st.Locale.TR("repo.worktrees.empty")).Style(kit.MutedSmall, s.Padding(2, 16))
		})
		ui.For(rs.Worktrees, func(wt domain.WorktreeInfo) string { return wt.Path }, func(wt domain.WorktreeInfo) {
			label := wt.Name
			if wt.Branch != nil && *wt.Branch != "" {
				label = fmt.Sprintf("%s · %s", wt.Name, *wt.Branch)
			}
			row := ui.Row().Style(
				s.Padding(4, 8),
				s.Gap(4),
				s.Align(s.Center),
				s.Radius(6),
				s.Hover(s.Background(s.Palette.SurfaceHover)),
			).Children(func() {
				ui.Icon(icons.Layers).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.TextMuted))
				ui.Text(label).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1)).Tooltip(wt.Path)
				if wt.IsMain {
					ui.Badge(st.Locale.TR("repo.worktrees.main"))
				}
				kit.ToolbarIconButton(icons.FolderOpen, st.Locale.TR("repo.worktrees.switchTitle"), func() {
					openWorktreeRepo(st, wt)
				})
				if !wt.IsMain {
					kit.ToolbarIconButton(icons.Trash, st.Locale.TR("repo.worktrees.removeTitle"), func() {
						confirmRemoveWorktree(st, rs.RepoID, wt)
					})
				}
			})
			row.ContextMenu(func(m *ui.Menu) {
				m.Item(st.Locale.T("repo.worktrees.switch")).OnClick(func() { openWorktreeRepo(st, wt) })
				if !wt.IsMain {
					m.Separator()
					m.Item(st.Locale.T("repo.worktrees.removeTitle") + "…").Danger().OnClick(func() {
						confirmRemoveWorktree(st, rs.RepoID, wt)
					})
				}
			})
		})
	})
}

func openWorktreeRepo(st *state.AppState, wt domain.WorktreeInfo) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	cleanTarget := filepath.Clean(wt.Path)
	for _, r := range ws.Repos {
		if filepath.Clean(r.Path) == cleanTarget {
			st.CloseDialog()
			st.SelectRepo(r.ID)
			return
		}
	}
	state.RunTask(st, "wt-open", func(ctx context.Context) ([]domain.RepoRef, error) {
		return st.Ctx.AddLocalRepos(ctx, ws.ID, []string{wt.Path})
	}, func(added []domain.RepoRef, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		st.CloseDialog()
		if len(added) > 0 {
			if cur := st.ActiveWorkspace.Peek(); cur != nil && cur.ID == ws.ID {
				st.SidebarRepoFilter.Set("")
				st.SelectWorkspaceRepo(ws.ID, added[0].ID)
			}
		}
	})
}

func confirmRemoveWorktree(st *state.AppState, repoID string, wt domain.WorktreeInfo) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	st.OpenConfirm(
		st.Locale.T("repo.worktrees.removeTitle"),
		st.Locale.T("repo.worktrees.removeConfirm", i18n.P("path", wt.Path)),
		st.Locale.T("common.remove"),
		true,
		func() {
			state.RunMutation(st, repoID, func(ctx context.Context) (struct{}, error) {
				return struct{}{}, st.Ctx.RemoveWorktree(ctx, ws.ID, repoID, wt.Path, false)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
}
