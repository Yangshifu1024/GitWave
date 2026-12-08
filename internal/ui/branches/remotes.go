package branches

import (
	"context"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// RemotesDialog manages repository remotes (add, edit fetch/push URL, remove).
func RemotesDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	name := ui.NewSignal("")
	fetchURL := ui.NewSignal("")
	pushURL := ui.NewSignal("")
	editingName := ui.NewSignal("")

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogRemotes }, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(600), s.MaxHeight(540), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("remotes.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))

		ui.Column().Style(s.Gap(6), s.Padding(10), s.Radius(8), s.Background(s.Palette.Surface), s.BorderWidth(1), s.BorderColor(s.Palette.Border)).Children(func() {
			ui.Row().Style(s.Gap(8)).Children(func() {
				ui.TextInput(name).Placeholder(st.Locale.TR("remotes.add.namePlaceholder")).ReadOnly(func() bool { return editingName.Get() != "" }).Style(s.Width(130))
				ui.TextInput(fetchURL).Placeholder(st.Locale.TR("remotes.add.urlPlaceholder")).Style(s.Grow(1))
			})
			ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
				ui.TextInput(pushURL).Placeholder(st.Locale.TR("remotes.edit.pushPlaceholder")).Style(s.Grow(1))
				ui.Show(func() bool { return editingName.Get() != "" }, func() {
					ui.Button(st.Locale.TR("common.cancel")).OnClick(func() {
						editingName.Set("")
						name.Set("")
						fetchURL.Set("")
						pushURL.Set("")
					})
				})
				ui.PrimaryButton(func() string {
					if editingName.Get() != "" {
						return st.Locale.R("common.save")
					}
					return st.Locale.R("remotes.actions.add")
				}).Disabled(func() bool {
					return strings.TrimSpace(name.Get()) == "" || strings.TrimSpace(fetchURL.Get()) == ""
				}).OnClick(func() {
					ws := st.ActiveWorkspace.Peek()
					repo := st.ActiveRepo()
					if st.Ctx == nil || ws == nil || repo == nil {
						return
					}
					rName := strings.TrimSpace(name.Peek())
					rURL := strings.TrimSpace(fetchURL.Peek())
					pURL := strings.TrimSpace(pushURL.Peek())
					isEdit := editingName.Peek() != ""
					state.RunTask(st, "remote-save", func(ctx context.Context) (struct{}, error) {
						if isEdit {
							if err := st.Ctx.SetRemoteURL(ctx, ws.ID, repo.ID, rName, rURL); err != nil {
								return struct{}{}, err
							}
							var pPtr *string
							if pURL != "" {
								pPtr = &pURL
							}
							return struct{}{}, st.Ctx.SetRemotePushURL(ctx, ws.ID, repo.ID, rName, pPtr)
						}
						return struct{}{}, st.Ctx.AddRemote(ctx, ws.ID, repo.ID, rName, rURL)
					}, func(_ struct{}, err error) {
						if err != nil {
							st.ShowError(err)
							return
						}
						editingName.Set("")
						name.Set("")
						fetchURL.Set("")
						pushURL.Set("")
						st.RefreshActiveRepo()
					})
				})
			})
		})

		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return
			}
			rs := st.RepoState(repo.ID)
			ui.List(rs.Remotes, func(rem gitcli.RemoteInfo) string { return rem.Name }, func(rem gitcli.RemoteInfo, r ui.ListRow) {
				ui.Row().Style(s.Padding(6, 8), s.Gap(8), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
					ui.Column().Style(s.Grow(1), s.Gap(2)).Children(func() {
						ui.Text(rem.Name).Style(s.FontSize(12), s.FontWeight(s.Semibold))
						ui.Text(rem.URL).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.SingleLine(true))
					})
					ui.Button(st.Locale.TR("remotes.actions.fetch")).OnClick(func() { Fetch(st, rem.Name) })
					ui.Button(st.Locale.TR("common.edit")).OnClick(func() {
						editingName.Set(rem.Name)
						name.Set(rem.Name)
						fetchURL.Set(rem.URL)
						pushURL.Set(rem.PushURL)
					})
					ui.Button(st.Locale.TR("common.remove")).OnClick(func() { confirmRemoveRemote(st, repo.ID, rem.Name) })
				})
			}).RowHeight(44).Style(s.Height(240), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
		})

		ui.Row().Style(s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogRemotes {
			st.CloseDialog()
		}
	})
}

// RemotesSidebarSection renders the inline collapsible Remotes list in Sidebar with right-click Fetch/Edit/Remove.
func RemotesSidebarSection(st *state.AppState, rs *state.RepoUIState) {
	open := rs.RemotesSectionOpen
	if open == nil {
		open = ui.NewSignal(false)
	}
	kit.DisclosureHeader(st.Locale.TR("remotes.title"), open, func() int { return len(rs.Remotes.Get()) }, func() {
		kit.ToolbarIconButton(icons.Plus, st.Locale.TR("remotes.actions.add"), func() {
			st.OpenDialog(state.DialogRemotes)
		})
	})
	ui.Show(open, func() {
		ui.Show(func() bool { return len(rs.Remotes.Get()) == 0 }, func() {
			ui.Text(st.Locale.TR("remotes.empty")).Style(kit.MutedSmall, s.Padding(2, 16))
		})
		ui.For(rs.Remotes, func(rem gitcli.RemoteInfo) string { return rem.Name }, func(rem gitcli.RemoteInfo) {
			row := ui.Row().Style(
				s.Padding(4, 10),
				s.Gap(6),
				s.Align(s.Center),
				s.Radius(6),
				s.Hover(s.Background(s.Palette.SurfaceHover)),
			).Children(func() {
				ui.Icon(icons.Globe).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.TextMuted))
				ui.Text(rem.Name).Style(s.FontSize(12), s.FontWeight(s.Medium))
				ui.Text(rem.URL).Style(kit.MutedSmall, s.SingleLine(true), s.Grow(1))
			}).Tooltip(rem.URL)
			row.ContextMenu(func(m *ui.Menu) {
				m.Item(st.Locale.T("remotes.actions.fetch") + " " + rem.Name).OnClick(func() { Fetch(st, rem.Name) })
				m.Item(st.Locale.T("remotes.actions.edit")).OnClick(func() { st.OpenDialog(state.DialogRemotes) })
				m.Separator()
				m.Item(st.Locale.T("common.remove") + "…").Danger().OnClick(func() {
					confirmRemoveRemote(st, rs.RepoID, rem.Name)
				})
			})
		})
	})
}

func confirmRemoveRemote(st *state.AppState, repoID, remoteName string) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	st.OpenConfirm(
		st.Locale.T("remotes.delete.title", i18n.P("name", remoteName)),
		st.Locale.T("remotes.delete.description"),
		st.Locale.T("common.remove"),
		true,
		func() {
			state.RunTask(st, "remote-del", func(ctx context.Context) (struct{}, error) {
				return struct{}{}, st.Ctx.RemoveRemote(ctx, ws.ID, repoID, remoteName)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
}
