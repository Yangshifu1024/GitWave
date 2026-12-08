package branches

import (
	"context"
	"fmt"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// SubmodulesDialog manages repository submodules (init, update, add, deinit).
func SubmodulesDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	remoteURL := ui.NewSignal("")
	relPath := ui.NewSignal("")
	branch := ui.NewSignal("")
	recursive := ui.NewSignal(true)

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogSubmodules }, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(640), s.MaxHeight(540), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("submodules.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))

		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.TextInput(remoteURL).Placeholder(st.Locale.TR("submodules.add.urlPlaceholder")).Style(s.Grow(1))
			ui.TextInput(relPath).Placeholder(st.Locale.TR("submodules.add.pathPlaceholder")).Style(s.Width(140))
			ui.TextInput(branch).Placeholder(st.Locale.TR("submodules.add.branchPlaceholder")).Style(s.Width(90))
			ui.PrimaryButton(st.Locale.TR("common.add")).Disabled(func() bool {
				return strings.TrimSpace(remoteURL.Get()) == "" || strings.TrimSpace(relPath.Get()) == ""
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				if st.Ctx == nil || ws == nil || repo == nil {
					return
				}
				u := strings.TrimSpace(remoteURL.Peek())
				p := strings.TrimSpace(relPath.Peek())
				b := strings.TrimSpace(branch.Peek())
				state.RunTask(st, "sub-add", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.AddSubmodule(ctx, ws.ID, repo.ID, u, p, b)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					remoteURL.Set("")
					relPath.Set("")
					branch.Set("")
					st.RefreshActiveRepo()
				})
			})
		})

		ui.Dynamic(func() {
			ui.Checkbox(recursive, st.Locale.R("submodules.updateRecursive"))
		})

		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return
			}
			rs := st.RepoState(repo.ID)
			ui.List(rs.Submodules, func(sub gitcli.SubmoduleInfo) string { return sub.Path }, func(sub gitcli.SubmoduleInfo, r ui.ListRow) {
				ui.Row().Style(s.Padding(6, 8), s.Gap(8), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
					ui.Column().Style(s.Grow(1), s.Gap(2)).Children(func() {
						ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
							ui.Text(sub.Name).Style(s.FontSize(12), s.FontWeight(s.Semibold))
							if sub.Initialized {
								ui.Badge(st.Locale.TR("submodules.initialized"))
							} else {
								ui.Badge(st.Locale.TR("submodules.notInitialized"))
							}
						})
						ui.Text(fmt.Sprintf("%s → %s", sub.Path, sub.URL)).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.SingleLine(true))
					})
					if !sub.Initialized {
						ui.Button(st.Locale.TR("submodules.actions.init")).OnClick(func() { initSubmodule(st, repo.ID, sub.Name) })
					}
					ui.Button(st.Locale.TR("submodules.actions.update")).OnClick(func() { updateSubmodule(st, repo.ID, sub.Name, recursive.Peek()) })
					ui.Button(st.Locale.TR("submodules.actions.deinit")).OnClick(func() { confirmDeinitSubmodule(st, repo.ID, sub.Name) })
				})
			}).RowHeight(46).Style(s.Height(250), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
		})

		ui.Row().Style(s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogSubmodules {
			st.CloseDialog()
		}
	})
}

// SubmodulesSidebarSection renders the inline collapsible Submodules list with inline Add form and row actions.
func SubmodulesSidebarSection(st *state.AppState, rs *state.RepoUIState) {
	open := rs.SubmodulesSectionOpen
	if open == nil {
		open = ui.NewSignal(false)
	}
	adding := ui.NewSignal(false)
	addURL := ui.NewSignal("")
	addPath := ui.NewSignal("")
	addBranch := ui.NewSignal("")

	kit.DisclosureHeader(st.Locale.TR("submodules.title"), open, func() int { return len(rs.Submodules.Get()) }, func() {
		kit.ToolbarIconButton(icons.Plus, st.Locale.TR("submodules.add.button"), func() {
			open.Set(true)
			adding.Update(func(v bool) bool { return !v })
		})
	})

	ui.Show(open, func() {
		ui.Show(adding, func() {
			ui.Column().Style(
				s.Margin(4, 6),
				s.Padding(8),
				s.Gap(6),
				s.Radius(6),
				s.Background(s.Palette.Background),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Border),
			).Children(func() {
				ui.TextInput(addURL).Placeholder(st.Locale.TR("submodules.add.urlPlaceholder")).Style(s.Width(s.Fill))
				ui.TextInput(addPath).Placeholder(st.Locale.TR("submodules.add.pathPlaceholder")).Style(s.Width(s.Fill))
				ui.TextInput(addBranch).Placeholder(st.Locale.TR("submodules.add.branchPlaceholder")).Style(s.Width(s.Fill))
				ui.Row().Style(s.Gap(6), s.Justify(s.End)).Children(func() {
					ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { adding.Set(false) })
					ui.PrimaryButton(st.Locale.TR("common.add")).Disabled(func() bool {
						return strings.TrimSpace(addURL.Get()) == "" || strings.TrimSpace(addPath.Get()) == ""
					}).OnClick(func() {
						ws := st.ActiveWorkspace.Peek()
						if st.Ctx == nil || ws == nil {
							return
						}
						u := strings.TrimSpace(addURL.Peek())
						p := strings.TrimSpace(addPath.Peek())
						b := strings.TrimSpace(addBranch.Peek())
						adding.Set(false)
						state.RunTask(st, "sub-add-inline", func(ctx context.Context) (struct{}, error) {
							return struct{}{}, st.Ctx.AddSubmodule(ctx, ws.ID, rs.RepoID, u, p, b)
						}, func(_ struct{}, err error) {
							if err != nil {
								st.ShowError(err)
								return
							}
							addURL.Set("")
							addPath.Set("")
							addBranch.Set("")
							st.RefreshActiveRepo()
						})
					})
				})
			})
		})

		ui.Show(func() bool { return len(rs.Submodules.Get()) == 0 }, func() {
			ui.Text(st.Locale.TR("submodules.empty")).Style(kit.MutedSmall, s.Padding(2, 16))
		})
		ui.For(rs.Submodules, func(sub gitcli.SubmoduleInfo) string { return sub.Path }, func(sub gitcli.SubmoduleInfo) {
			row := ui.Row().Style(
				s.Padding(4, 8),
				s.Gap(4),
				s.Align(s.Center),
				s.Radius(6),
				s.Hover(s.Background(s.Palette.SurfaceHover)),
			).Children(func() {
				ui.Icon(icons.Box).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.TextMuted))
				ui.Text(sub.Name).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1)).Tooltip(fmt.Sprintf("%s → %s", sub.Path, sub.URL))
				if !sub.Initialized {
					ui.Badge(st.Locale.TR("submodules.notInitialized"))
					kit.ToolbarIconButton(icons.Play, st.Locale.TR("submodules.actions.init"), func() {
						initSubmodule(st, rs.RepoID, sub.Name)
					})
				} else {
					kit.ToolbarIconButton(icons.Refresh, st.Locale.TR("submodules.actions.update"), func() {
						updateSubmodule(st, rs.RepoID, sub.Name, true)
					})
				}
				kit.ToolbarIconButton(icons.Trash, st.Locale.TR("submodules.actions.deinit"), func() {
					confirmDeinitSubmodule(st, rs.RepoID, sub.Name)
				})
			})
			row.ContextMenu(func(m *ui.Menu) {
				if !sub.Initialized {
					m.Item(st.Locale.T("submodules.actions.init")).OnClick(func() { initSubmodule(st, rs.RepoID, sub.Name) })
				}
				m.Item(st.Locale.T("submodules.updateRecursive")).OnClick(func() { updateSubmodule(st, rs.RepoID, sub.Name, true) })
				m.Separator()
				m.Item(st.Locale.T("submodules.actions.deinit") + "…").Danger().OnClick(func() { confirmDeinitSubmodule(st, rs.RepoID, sub.Name) })
			})
		})
	})
}

func initSubmodule(st *state.AppState, repoID, name string) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	state.RunTask(st, "sub-init", func(ctx context.Context) (struct{}, error) {
		return struct{}{}, st.Ctx.InitSubmodule(ctx, ws.ID, repoID, name)
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
		}
		st.RefreshActiveRepo()
	})
}

func updateSubmodule(st *state.AppState, repoID, name string, recursive bool) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	state.RunTask(st, "sub-upd", func(ctx context.Context) (struct{}, error) {
		return struct{}{}, st.Ctx.UpdateSubmodule(ctx, ws.ID, repoID, name, recursive)
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
		}
		st.RefreshActiveRepo()
	})
}

func confirmDeinitSubmodule(st *state.AppState, repoID, name string) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	st.OpenConfirm(
		st.Locale.T("submodules.deinit.title", i18n.P("name", name)),
		st.Locale.T("submodules.deinit.description"),
		st.Locale.T("submodules.actions.deinit"),
		true,
		func() {
			state.RunTask(st, "sub-deinit", func(ctx context.Context) (struct{}, error) {
				return struct{}{}, st.Ctx.DeinitSubmodule(ctx, ws.ID, repoID, name, false)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
}
