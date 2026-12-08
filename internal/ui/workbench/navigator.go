package workbench

import (
	"context"
	"fmt"
	"path/filepath"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// Navigator renders the 1:1 legacy left sidebar using MyGo native styling:
// 1. Workspace Switcher + 2. Draggable Repositories List (max 4 rows high) +
// 3. History / Changes navigation buttons + 4. 6 inline collapsible Git resource sections +
// 5. Resource Monitor footer.
func Navigator(st *state.AppState) {
	newBranchOpen := ui.NewSignal(false)
	newBranchFromSHA := ui.NewSignal("")
	branches.NewBranchDialog(st, newBranchOpen, newBranchFromSHA)

	sidebar := ui.Column().Style(
		kit.FillAll,
		s.Dynamic(func() s.Attr {
			if st.Theme.Palette.Get().Style.IsLiquid() {
				return s.BorderWidth(0)
			}
			return kit.BorderRight
		}),
	)
	kit.ApplyGlassChrome(sidebar, st.Theme, "sidebar", 0.35)

	sidebar.Children(func() {
		// 1. Top Workspace Selector + Menu
		ui.Row().Style(
			s.Padding(8, 10),
			s.Gap(6),
			s.Align(s.Center),
			s.Justify(s.SpaceBetween),
			kit.BorderBottom,
		).Children(func() {
			ui.Dynamic(func() {
				_ = st.Locale.Locale.Get()
				ws := st.ActiveWorkspace.Get()
				title := st.Locale.R("app.emptyState.noWorkspaceTitle")
				tip := ""
				if ws != nil {
					title = ws.Name
					if len(ws.Repos) == 1 {
						tip = fmt.Sprintf("%s · %s", ws.Name, st.Locale.R("app.sidebar.oneRepository"))
					} else {
						tip = fmt.Sprintf("%s · %s", ws.Name, st.Locale.R("app.sidebar.repositoryCount", i18n.P("count", len(ws.Repos))))
					}
				}
				ui.Row().Style(s.Grow(1), s.Gap(6), s.Align(s.Center)).Tooltip(tip).Children(func() {
					icons.Render(icons.Workspaces, 14)
					ui.MenuButton(title, func(m *ui.Menu) {
						for _, item := range st.Workspaces.Get() {
							id := item.ID
							checked := st.ActiveWorkspace.Peek() != nil && st.ActiveWorkspace.Peek().ID == id
							m.Item(item.Name).Checked(checked).OnClick(func() {
								st.SelectWorkspace(id)
							})
						}
						m.Separator()
						m.Item(st.Locale.T("commits.workspace.createTitle") + "…").OnClick(func() { st.OpenDialog(state.DialogCreateWorkspace) })
						m.Item(st.Locale.T("menu.workspace.rename.text") + "…").Disabled(ws == nil).OnClick(func() { st.OpenDialog(state.DialogRenameWorkspace) })
						m.Item(st.Locale.T("workspace.transfer.title") + "…").OnClick(func() { st.OpenDialog(state.DialogWorkspaceTransfer) })
						m.Separator()
						m.Item(st.Locale.T("menu.workspace.delete.text") + "…").Danger().Disabled(ws == nil).OnClick(func() { st.OpenDialog(state.DialogDeleteWorkspace) })
					})
				})
			})
		})

		// 2. Repositories Section (max ~4 rows tall, draggable reorder)
		ui.Row().Style(s.Padding(8, 10, 4, 10), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("app.sidebar.repositories")).Style(s.FontSize(11), s.FontWeight(s.Semibold), s.TextColor(s.Palette.TextMuted))
			ui.MenuButton("+", func(m *ui.Menu) {
				m.Item(st.Locale.T("commits.repo.addLocalTitle") + "…").Disabled(st.ActiveWorkspace.Peek() == nil).OnClick(func() { st.OpenDialog(state.DialogAddRepo) })
				m.Item(st.Locale.T("commits.repo.initTitle") + "…").Disabled(st.ActiveWorkspace.Peek() == nil).OnClick(func() { st.OpenDialog(state.DialogInitRepo) })
				m.Item(st.Locale.T("commits.repo.cloneTitle") + "…").Disabled(st.ActiveWorkspace.Peek() == nil).OnClick(func() { st.OpenDialog(state.DialogCloneRepo) })
			})
		})

		ui.Dynamic(func() {
			ws := st.ActiveWorkspace.Get()
			if ws == nil || len(ws.Repos) == 0 {
				ui.Text(st.Locale.TR("app.sidebar.addToStart")).Style(kit.MutedSmall, s.Padding(6, 12))
				return
			}
			reposSig := ui.NewSignalFunc(ws.Repos, nil)
			listH := float32(len(ws.Repos)*34 + 4)
			if listH > 140 {
				listH = 140
			}

			ui.List(reposSig, func(r domain.RepoRef) string { return r.ID }, func(repo domain.RepoRef, lr ui.ListRow) {
				label := filepath.Base(repo.Path)
				if repo.Nickname != nil && *repo.Nickname != "" {
					label = *repo.Nickname
				}
				row := ui.Row().Style(
					s.Padding(5, 8),
					s.Gap(6),
					s.Radius(6),
					s.Width(s.Fill),
					s.Align(s.Center),
					s.Dynamic(func() s.Attr {
						if st.ActiveRepoID.Get() == repo.ID {
							return s.Background(s.Palette.Selection)
						}
						return s.Attr{}
					}),
					s.Hover(s.Background(s.Palette.SurfaceHover)),
				).Children(func() {
					icons.Render(icons.Folder, 13)
					ui.Show(func() bool { return st.DirtyRepoIDs.Get()[repo.ID] }, func() {
						ui.Box().Style(s.Width(6), s.Height(6), s.Radius(3), s.Background(s.Palette.Warning))
					})
					ui.Text(label).Style(
						s.FontSize(12),
						s.SingleLine(true),
						s.Grow(1),
						s.Dynamic(func() s.Attr {
							if st.ActiveRepoID.Get() == repo.ID {
								return s.FontWeight(s.Semibold)
							}
							return s.Attr{}
						}),
					).Tooltip(repo.Path)
					if repo.Status == domain.RepoStatusMissing {
						ui.Badge(st.Locale.TR("workspace.tabs.missing"))
					}
				}).OnClick(func() {
					st.SelectRepo(repo.ID)
				})

				row.ContextMenu(func(m *ui.Menu) {
					idx := -1
					for i, item := range ws.Repos {
						if item.ID == repo.ID {
							idx = i
							break
						}
					}
					if idx > 0 {
						m.Item(st.Locale.T("app.sidebar.moveUp")).OnClick(func() {
							moveRepo(st, ws, idx, idx-1)
						})
					}
					if idx >= 0 && idx < len(ws.Repos)-1 {
						m.Item(st.Locale.T("app.sidebar.moveDown")).OnClick(func() {
							moveRepo(st, ws, idx, idx+1)
						})
					}
					m.Separator()
					m.Item(st.Locale.T("common.refresh")).OnClick(func() { st.SelectRepo(repo.ID) })
					m.Item(st.Locale.T("menu.repository.openFolder")).Disabled(st.Ctx == nil || repo.Status != domain.RepoStatusActive).OnClick(func() {
						if st.Ctx != nil && st.Ctx.ExtTools != nil {
							_ = st.Ctx.ExtTools.OpenInFileManager(repo.Path)
						}
					})
					m.Item(st.Locale.T("menu.repository.openEditor")).Disabled(st.Ctx == nil || repo.Status != domain.RepoStatusActive).OnClick(func() {
						if st.Ctx != nil && st.Ctx.ExtTools != nil {
							tool := st.PreferredEditor.Peek()
							if tool == "" {
								tool = "vscode"
							}
							_ = st.Ctx.ExtTools.OpenInEditor(tool, repo.Path)
						}
					})
					m.Item(st.Locale.T("menu.repository.openTerminal")).Disabled(st.Ctx == nil || repo.Status != domain.RepoStatusActive).OnClick(func() {
						if st.Ctx != nil && st.Ctx.ExtTools != nil {
							tool := st.PreferredTerminal.Peek()
							if tool == "" {
								tool = "terminal"
							}
							_ = st.Ctx.ExtTools.OpenInTerminal(tool, repo.Path)
						}
					})
					m.Separator()
					m.Item(st.Locale.T("app.sidebar.editRepository") + "…").OnClick(func() {
						rCopy := repo
						st.EditRepoTarget.Set(&rCopy)
						st.OpenDialog(state.DialogEditRepo)
					})
					m.Item(st.Locale.T("workspace.menu.relink")).OnClick(func() {
						rCopy := repo
						st.RelinkTarget.Set(&rCopy)
						st.OpenDialog(state.DialogRelinkRepo)
					})
					m.Separator()
					m.Item(st.Locale.T("app.sidebar.removeFromWorkspace")).Danger().OnClick(func() {
						st.OpenConfirm(
							st.Locale.T("workspace.remove.title", i18n.P("name", label)),
							st.Locale.T("workspace.remove.refNote")+" "+st.Locale.T("workspace.remove.localNote"),
							st.Locale.T("common.remove"),
							true,
							func() {
								state.RunTask(st, "repo-remove", func(ctx context.Context) (struct{}, error) {
									return struct{}{}, st.Ctx.RemoveRepo(ctx, ws.ID, repo.ID)
								}, func(_ struct{}, err error) {
									if err != nil {
										st.ShowError(err)
										return
									}
									st.SelectWorkspace(ws.ID)
								})
							},
						)
					})
				})
			}).Reorder(func(rows []int, to int) {
				next := ui.MoveItems(reposSig.Peek(), rows, to)
				reposSig.Set(next)
				orderedIDs := make([]string, len(next))
				for i, r := range next {
					orderedIDs[i] = r.ID
				}
				if st.Ctx != nil {
					state.RunTask(st, "repo-reorder", func(ctx context.Context) (struct{}, error) {
						return struct{}{}, st.Ctx.ReorderRepos(ctx, ws.ID, orderedIDs)
					}, func(_ struct{}, err error) {
						if err != nil {
							st.ShowError(err)
							return
						}
						st.SelectWorkspace(ws.ID)
					})
				}
			}).RowHeight(34).Style(s.Height(listH), s.Width(s.Fill), s.Padding(0, 4))
		})

		// 3. History / Changes View Navigation Buttons
		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			if repo == nil || repo.Status != domain.RepoStatusActive {
				return
			}
			rs := st.RepoState(repo.ID)

			renderNavBtn := func(svg *ui.SVG, label func() string, tab state.WorkbenchTab, countFn func() int) {
				active := rs.ActiveTab.Get() == tab
				ui.Row().Style(
					s.Width(s.Fill),
					s.Height(30),
					s.Padding(0, 8),
					s.Gap(8),
					s.Radius(6),
					s.Align(s.Center),
					s.When(active, s.Background(s.Palette.Selection), s.BorderWidth(1), s.BorderColor(s.Palette.Focus)),
					s.Hover(s.Background(s.Palette.SurfaceHover)),
				).Children(func() {
					icons.Render(svg, 14)
					ui.Text(label).Style(s.FontSize(13), s.Grow(1), s.When(active, s.FontWeight(s.Semibold)))
					if countFn != nil {
						ui.Show(func() bool { return countFn() > 0 }, func() {
							ui.Badge(func() string { return fmt.Sprintf("%d", countFn()) })
						})
					}
				}).OnClick(func() {
					rs.ActiveTab.Set(tab)
				})
			}

			ui.Column().Style(s.Padding(6, 8), s.Gap(4), kit.BorderTop, kit.BorderBottom).Children(func() {
				renderNavBtn(icons.History, st.Locale.TR("app.workbench.history"), state.TabHistory, nil)
				renderNavBtn(icons.Changes, st.Locale.TR("app.workbench.changes"), state.TabChanges, rs.ChangeCount)
			})
		})

		// 4. Lower Scrollable Area: 6 Inline Collapsible Git Resource Sections
		ui.ScrollView().Style(s.Grow(1), s.Width(s.Fill), s.Padding(4, 6)).Children(func() {
			ui.Dynamic(func() {
				repo := st.ActiveRepoReactive()
				if repo == nil || repo.Status != domain.RepoStatusActive {
					return
				}
				rs := st.RepoState(repo.ID)
				branchesOpen := ui.NewSignal(true)

				kit.DisclosureHeader(st.Locale.TR("branches.title"), branchesOpen, func() int { return len(rs.Branches.Get()) }, func() {
					kit.ToolbarIconButton(icons.Plus, st.Locale.TR("branches.menu.new"), func() {
						newBranchFromSHA.Set("")
						newBranchOpen.Set(true)
					})
				})
				ui.Show(branchesOpen, func() {
					branches.SidebarList(st, rs, newBranchOpen, newBranchFromSHA)
				})

				branches.TagsSidebarSection(st, rs)
				branches.StashesSidebarSection(st, rs)
				branches.WorktreesSidebarSection(st, rs)
				branches.SubmodulesSidebarSection(st, rs)
				branches.RemotesSidebarSection(st, rs)
			})
		})

		// 5. Resource Monitor Footer (when enabled in General Settings)
		ui.Show(func() bool { return st.ShowResources.Get() }, func() {
			snap := func() string {
				res := st.ResourceUsage.Get()
				memMB := float64(res.MemoryBytes) / (1024 * 1024)
				return st.Locale.R("app.sidebar.resourceUsageSummary",
					i18n.P("cpu", fmt.Sprintf("%.1f%%", res.CPUPercent)),
					i18n.P("memory", fmt.Sprintf("%.0f MiB", memMB)),
				)
			}
			tip := func() string {
				res := st.ResourceUsage.Get()
				memMB := float64(res.MemoryBytes) / (1024 * 1024)
				return st.Locale.R("app.sidebar.resourceUsageMain",
					i18n.P("cpu", fmt.Sprintf("%.1f%%", res.CPUPercent)),
					i18n.P("memory", fmt.Sprintf("%.0f MiB", memMB)),
				)
			}
			ui.Row().Style(
				s.Padding(6, 10),
				s.Gap(6),
				s.Align(s.Center),
				kit.BorderTop,
			).Tooltip(tip).Children(func() {
				ui.Icon(icons.Monitor).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.TextMuted))
				ui.Text(snap).Style(kit.MutedSmall, s.SingleLine(true))
			})
		})
	})
}

func moveRepo(st *state.AppState, ws *domain.Workspace, fromIdx, toIdx int) {
	if st.Ctx == nil || ws == nil || fromIdx < 0 || toIdx < 0 || fromIdx >= len(ws.Repos) || toIdx >= len(ws.Repos) {
		return
	}
	reordered := ui.MoveItems(ws.Repos, []int{fromIdx}, toIdx)
	if toIdx > fromIdx {
		// MoveItems places before `to`; for moving down by 1, swap directly
		reordered = append([]domain.RepoRef(nil), ws.Repos...)
		reordered[fromIdx], reordered[toIdx] = reordered[toIdx], reordered[fromIdx]
	}
	ids := make([]string, len(reordered))
	for i, r := range reordered {
		ids[i] = r.ID
	}
	state.RunTask(st, "repo-move", func(ctx context.Context) (struct{}, error) {
		return struct{}{}, st.Ctx.ReorderRepos(ctx, ws.ID, ids)
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		st.SelectWorkspace(ws.ID)
	})
}
