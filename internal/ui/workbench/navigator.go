package workbench

import (
	"context"
	"fmt"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// Navigator renders the left sidebar using MyGo native styling:
// 1. Workspace Switcher + 2. Compact, resizable, filterable Repositories List +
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

		allReposMemo := ui.NewMemoFunc(func() []domain.RepoRef {
			ws := st.ActiveWorkspace.Get()
			if ws == nil {
				return nil
			}
			return ws.Repos
		}, nil)
		repoCountMemo := ui.NewMemo(func() int {
			return len(allReposMemo.Get())
		})
		showFilterMemo := ui.NewMemo(func() bool {
			return repoCountMemo.Get() >= state.SidebarRepoFilterThreshold
		})
		filterActiveMemo := ui.NewMemo(func() bool {
			return showFilterMemo.Get() && strings.TrimSpace(st.SidebarRepoFilter.Get()) != ""
		})
		filteredReposMemo := ui.NewMemoFunc(func() []domain.RepoRef {
			repos := allReposMemo.Get()
			if !showFilterMemo.Get() {
				return repos
			}
			return filterWorkspaceRepos(repos, st.SidebarRepoFilter.Get())
		}, nil)
		splitModeMemo := ui.NewMemo(func() bool {
			return repoCountMemo.Get() >= repoSplitThreshold
		})
		listModeMemo := ui.NewMemo(func() int {
			if repoCountMemo.Get() == 0 {
				return 0
			}
			if filterActiveMemo.Get() {
				if len(filteredReposMemo.Get()) == 0 {
					return 1
				}
				return 2
			}
			return 3
		})

		ui.Watch(showFilterMemo.Get, func(show, _ bool) {
			if !show && st.SidebarRepoFilter.Peek() != "" {
				st.SidebarRepoFilter.Set("")
			}
		})

		renderRepoRow := func(repo domain.RepoRef) {
			label := repoDisplayName(repo)
			row := ui.Row().Style(
				s.Padding(3, 8),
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
				ui.Show(func() bool { return st.RepoChanges.Get()[repo.ID] == app.ChangesPresent }, func() {
					ui.Box().Style(s.Width(6), s.Height(6), s.Radius(3), s.Background(s.Palette.Warning))
				})
				ui.Show(func() bool { v, ok := st.RepoChanges.Get()[repo.ID]; return ok && v == app.ChangesUnknown }, func() { ui.Badge("?").Tooltip(st.Locale.TR("quitGuard.statusUnknown")) })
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
				ws := st.ActiveWorkspace.Peek()
				addedMove := false
				if !filterActiveMemo.Peek() && ws != nil {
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
						addedMove = true
					}
					if idx >= 0 && idx < len(ws.Repos)-1 {
						m.Item(st.Locale.T("app.sidebar.moveDown")).OnClick(func() {
							moveRepo(st, ws, idx, idx+1)
						})
						addedMove = true
					}
					if addedMove {
						m.Separator()
					}
				}
				m.Item(st.Locale.T("common.refresh")).OnClick(func() { st.SelectRepo(repo.ID) })
				m.Item(st.Locale.T("menu.repository.openFolder")).Disabled(st.Ctx == nil || repo.Status != domain.RepoStatusActive).OnClick(func() {
					if st.Ctx != nil && st.Ctx.HasExternalTools() {
						_ = st.Ctx.OpenInFileManager(repo.Path)
					}
				})
				m.Item(st.Locale.T("menu.repository.openEditor")).Disabled(st.Ctx == nil || repo.Status != domain.RepoStatusActive).OnClick(func() {
					openPreferredExternalTool(st, repo.Path, false)
				})
				m.Item(st.Locale.T("menu.repository.openTerminal")).Disabled(st.Ctx == nil || repo.Status != domain.RepoStatusActive).OnClick(func() {
					openPreferredExternalTool(st, repo.Path, true)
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
				m.Item(st.Locale.T("app.sidebar.removeFromWorkspace")).Danger().Disabled(ws == nil || st.Ctx == nil).OnClick(func() {
					if ws == nil || st.Ctx == nil {
						return
					}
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
		}

		renderReposPane := func(inSplit bool) {
			paneStyle := s.Width(s.Fill)
			if inSplit {
				paneStyle = kit.FillAll
			}
			ui.Column().Style(paneStyle).Children(func() {
				// 2. Repositories Section Header (title + count badge + add menu)
				ui.Row().Style(s.Padding(8, 10, 4, 10), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
					ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
						ui.Text(st.Locale.TR("app.sidebar.repositories")).Style(s.FontSize(11), s.FontWeight(s.Semibold), s.TextColor(s.Palette.TextMuted))
						ui.Show(func() bool { return repoCountMemo.Get() > 0 }, func() {
							ui.Badge(func() string {
								total := repoCountMemo.Get()
								if filterActiveMemo.Get() {
									return fmt.Sprintf("%d/%d", len(filteredReposMemo.Get()), total)
								}
								return fmt.Sprintf("%d", total)
							})
						})
					})
					ui.MenuButton("+", func(m *ui.Menu) {
						m.Item(st.Locale.T("commits.repo.addLocalTitle") + "…").Disabled(st.ActiveWorkspace.Peek() == nil).OnClick(func() { st.OpenDialog(state.DialogAddRepo) })
						m.Item(st.Locale.T("commits.repo.initTitle") + "…").Disabled(st.ActiveWorkspace.Peek() == nil).OnClick(func() { st.OpenDialog(state.DialogInitRepo) })
						m.Item(st.Locale.T("commits.repo.cloneTitle") + "…").Disabled(st.ActiveWorkspace.Peek() == nil).OnClick(func() { st.OpenDialog(state.DialogCloneRepo) })
					})
				})

				// Keep SearchField outside list ui.Dynamic so typing never drops focus.
				ui.Show(showFilterMemo, func() {
					ui.Box().Style(s.Padding(0, 8, 6, 8), s.Width(s.Fill)).Children(func() {
						sf := ui.SearchField(st.SidebarRepoFilter).
							Placeholder(st.Locale.TR("app.sidebar.filterRepositoriesPlaceholder")).
							OnSubmit(func() {
								if strings.TrimSpace(st.SidebarRepoFilter.Peek()) == "" {
									return
								}
								if matches := filteredReposMemo.Peek(); len(matches) > 0 {
									st.SelectRepo(matches[0].ID)
								}
							}).
							Style(s.Width(s.Fill), s.FontSize(12), s.Padding(4, 26, 4, 28))
						sf.Label(st.Locale.TR("app.sidebar.filterRepositories"))
					})
				})

				listWrapStyle := s.Width(s.Fill)
				if inSplit {
					listWrapStyle = s.Of(s.Grow(1), s.Width(s.Fill), s.MinHeight(0))
				}
				ui.Box().Style(listWrapStyle).Children(func() {
					ui.Dynamic(func() {
						switch listModeMemo.Get() {
						case 0:
							ui.Text(st.Locale.TR("app.sidebar.addToStart")).Style(kit.MutedSmall, s.Padding(6, 12))
						case 1:
							ui.Column().Style(s.Padding(8, 12), s.Gap(6), s.Align(s.Start), s.Width(s.Fill)).Children(func() {
								ui.Text(st.Locale.TR("app.sidebar.noMatchingRepositories")).Style(kit.MutedSmall)
								ui.Button(st.Locale.TR("app.sidebar.clearFilter")).OnClick(func() {
									st.SidebarRepoFilter.Set("")
								})
							})
						case 2:
							ui.List(filteredReposMemo, func(r domain.RepoRef) string { return r.ID }, func(repo domain.RepoRef, _ ui.ListRow) {
								renderRepoRow(repo)
							}).RowHeight(repoRowHeight).Style(kit.FillAll, s.Padding(2, 4))
						default:
							list := ui.List(allReposMemo, func(r domain.RepoRef) string { return r.ID }, func(repo domain.RepoRef, _ ui.ListRow) {
								renderRepoRow(repo)
							}).Reorder(func(rows []int, to int) {
								if strings.TrimSpace(st.SidebarRepoFilter.Peek()) != "" {
									return
								}
								ws := st.ActiveWorkspace.Peek()
								if ws == nil {
									return
								}
								next := ui.MoveItems(ws.Repos, rows, to)
								wsCopy := *ws
								wsCopy.Repos = next
								st.ActiveWorkspace.Set(&wsCopy)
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
										}
										st.SelectWorkspace(ws.ID)
									})
								}
							}).RowHeight(repoRowHeight)
							if inSplit {
								list.Style(kit.FillAll, s.Padding(2, 4))
							} else {
								list.Style(s.Width(s.Fill), s.Padding(2, 4), s.Dynamic(func() s.Attr {
									return s.Height(float32(len(allReposMemo.Get()))*repoRowHeight + repoListVerticalPad)
								}))
							}
							scrollActiveIntoView := func() {
								activeID := st.ActiveRepoID.Peek()
								ws := st.ActiveWorkspace.Peek()
								if activeID == "" || ws == nil {
									return
								}
								for i, r := range ws.Repos {
									if r.ID == activeID {
										list.ScrollTo(i, 0)
										return
									}
								}
							}
							scrollActiveIntoView()
							ui.Watch(st.ActiveRepoID.Get, func(_, _ string) {
								scrollActiveIntoView()
							})
						}
					})
				})
			})
		}

		renderLowerPane := func(inSplit bool) {
			paneStyle := s.Of(s.Grow(1), s.Width(s.Fill), s.MinHeight(0))
			if inSplit {
				paneStyle = kit.FillAll
			}
			ui.Column().Style(paneStyle).Children(func() {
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

					navStyle := s.Of(s.Padding(6, 8), s.Gap(4), kit.BorderBottom)
					if !inSplit {
						navStyle = s.Of(navStyle, kit.BorderTop)
					}
					ui.Column().Style(navStyle).Children(func() {
						renderNavBtn(icons.History, st.Locale.TR("app.workbench.history"), state.TabHistory, nil)
						renderNavBtn(icons.Changes, st.Locale.TR("app.workbench.changes"), state.TabChanges, rs.ChangeCount)
					})
				})

				// 4. Lower Scrollable Area: 6 Inline Collapsible Git Resource Sections
				ui.ScrollView().Style(s.Grow(1), s.Width(s.Fill), s.MinHeight(0), s.Padding(4, 6)).Children(func() {
					ui.Dynamic(func() {
						repo := st.ActiveRepoReactive()
						if repo == nil || repo.Status != domain.RepoStatusActive {
							return
						}
						rs := st.RepoState(repo.ID)

						kit.DisclosureHeader(st.Locale.TR("branches.title"), rs.BranchesSectionOpen, func() int { return len(rs.Branches.Get()) }, func() {
							kit.ToolbarIconButton(icons.Plus, st.Locale.TR("branches.menu.new"), func() {
								newBranchFromSHA.Set("")
								newBranchOpen.Set(true)
							})
						})
						ui.Show(rs.BranchesSectionOpen, func() {
							branches.SidebarList(st, rs, newBranchOpen, newBranchFromSHA)
						})

						branches.TagsSidebarSection(st, rs)
						branches.StashesSidebarSection(st, rs)
						branches.WorktreesSidebarSection(st, rs)
						branches.SubmodulesSidebarSection(st, rs)
						branches.RemotesSidebarSection(st, rs)
					})
				})
			})
		}

		ui.Box().Style(s.Grow(1), s.Width(s.Fill), s.MinHeight(0)).Children(func() {
			ui.Show(splitModeMemo, func() {
				sp := ui.SplitVerticalPercent(st.Layout.SidebarReposPct, func() {
					renderReposPane(true)
				}, func() {
					renderLowerPane(true)
				}).Reset(defaultSidebarReposPct())
				sp.Style(kit.FillAll)
				initMin, initMax := sidebarReposSplitLimits(repoCountMemo.Peek(), showFilterMemo.Peek())
				sp.Limits(ui.SplitLimits{
					FirstMin:  initMin,
					FirstMax:  initMax,
					SecondMin: sidebarLowerMinHeight,
				})
				ui.Effect(func() {
					firstMin, firstMax := sidebarReposSplitLimits(repoCountMemo.Get(), showFilterMemo.Get())
					sp.Limits(ui.SplitLimits{
						FirstMin:  firstMin,
						FirstMax:  firstMax,
						SecondMin: sidebarLowerMinHeight,
					})
				})
			}, func() {
				ui.Column().Style(kit.FillAll).Children(func() {
					renderReposPane(false)
					renderLowerPane(false)
				})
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
