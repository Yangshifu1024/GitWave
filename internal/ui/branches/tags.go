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
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// TagsDialog manages creating and deleting local Git tags.
func TagsDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	name := ui.NewSignal("")
	target := ui.NewSignal("HEAD")
	message := ui.NewSignal("")
	annotated := ui.NewSignal(true)

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogTags }, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(540), s.MaxHeight(520), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("repo.tags.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))

		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.TextInput(name).Placeholder("v2.0.0").Style(s.Grow(1))
			ui.TextInput(target).Placeholder("HEAD").Style(s.Width(120))
			ui.Dynamic(func() {
				ui.Checkbox(annotated, st.Locale.R("commits.tag.annotatedLabel"))
			})
			ui.PrimaryButton(st.Locale.TR("commits.action.create")).Disabled(func() bool {
				return strings.TrimSpace(name.Get()) == ""
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				if st.Ctx == nil || ws == nil || repo == nil {
					return
				}
				tagName := strings.TrimSpace(name.Peek())
				tgt := strings.TrimSpace(target.Peek())
				msg := message.Peek()
				ann := annotated.Peek()
				state.RunTask(st, "tag-create", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.CreateTag(ctx, ws.ID, repo.ID, tagName, tgt, msg, ann)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					name.Set("")
					message.Set("")
					st.RefreshActiveRepo()
				})
			})
		})
		ui.Show(annotated, func() {
			ui.TextInput(message).Placeholder(st.Locale.TR("commits.tag.annotationPlaceholder"))
		})

		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return
			}
			rs := st.RepoState(repo.ID)
			ui.List(rs.Tags, func(tg gitcli.TagInfo) string { return tg.Name }, func(tg gitcli.TagInfo, r ui.ListRow) {
				ui.Row().Style(s.Padding(4, 8), s.Gap(8), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
					ui.Text(tg.Name).Style(s.FontSize(12), s.FontWeight(s.Medium))
					short := tg.TargetSHA
					if len(short) > 7 {
						short = short[:7]
					}
					ui.Text(short).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted))
					ui.Text(tg.Message).Style(kit.MutedSmall, s.SingleLine(true), s.Grow(1))
					ui.Button(st.Locale.TR("common.delete")).OnClick(func() {
						confirmDeleteTag(st, repo.ID, tg.Name)
					})
				})
			}).RowHeight(32).Style(s.Height(260), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
		})

		ui.Row().Style(s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogTags {
			st.CloseDialog()
		}
	})
}

// TagsSidebarSection renders the inline collapsible Tags list with + button and context menus.
func TagsSidebarSection(st *state.AppState, rs *state.RepoUIState) {
	open := rs.TagsSectionOpen
	if open == nil {
		open = ui.NewSignal(false)
	}
	kit.DisclosureHeader(st.Locale.TR("repo.tags.title"), open, func() int { return len(rs.Tags.Get()) }, func() {
		kit.ToolbarIconButton(icons.Plus, st.Locale.TR("commits.tag.createButton"), func() {
			st.OpenDialog(state.DialogTags)
		})
	})
	ui.Show(open, func() {
		ui.Show(func() bool { return len(rs.Tags.Get()) == 0 }, func() {
			ui.Text(st.Locale.TR("repo.tags.empty")).Style(kit.MutedSmall, s.Padding(2, 16))
		})
		ui.For(rs.Tags, func(tg gitcli.TagInfo) string { return tg.Name }, func(tg gitcli.TagInfo) {
			row := ui.Row().Style(
				s.Padding(4, 10),
				s.Gap(6),
				s.Align(s.Center),
				s.Radius(6),
				s.Hover(s.Background(s.Palette.SurfaceHover)),
			).Children(func() {
				ui.Icon(icons.Tag).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.TextMuted))
				ui.Text(tg.Name).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
				if len(tg.TargetSHA) >= 7 {
					ui.Text(tg.TargetSHA[:7]).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(10), s.TextColor(s.Palette.TextMuted))
				}
			})
			if tg.Message != "" {
				row.Tooltip(tg.Message)
			}
			row.OnClick(func() {
				if ws := st.ActiveWorkspace.Peek(); ws != nil {
					rs.ActiveTab.Set(state.TabHistory)
					st.LocateCommit(ws.ID, rs.RepoID, tg.TargetSHA)
				}
			}).ContextMenu(func(m *ui.Menu) {
				m.Item(st.Locale.T("commits.inspect.compareCurrent")).OnClick(func() { rs.OpenComparison("refs/tags/"+tg.Name, "HEAD", true) })
				m.Item(st.Locale.T("app.workbench.viewCommit")).OnClick(func() {
					if ws := st.ActiveWorkspace.Peek(); ws != nil {
						rs.ActiveTab.Set(state.TabHistory)
						st.LocateCommit(ws.ID, rs.RepoID, tg.TargetSHA)
					}
				})
				m.Separator()
				m.Item(st.Locale.T("repo.tags.menu.delete") + "…").Danger().OnClick(func() {
					confirmDeleteTag(st, rs.RepoID, tg.Name)
				})
			})
		})
	})
}

// TagsSidebar keeps backward compatibility for older callers.
func TagsSidebar(st *state.AppState, rs *state.RepoUIState) {
	TagsSidebarSection(st, rs)
}

func confirmDeleteTag(st *state.AppState, repoID, tagName string) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	st.OpenConfirm(
		st.Locale.T("repo.tags.deleteDialog.title"),
		st.Locale.T("repo.tags.deleteDialog.descriptionLocalOnly", i18n.P("name", tagName)),
		st.Locale.T("common.delete"),
		true,
		func() {
			state.RunTask(st, "tag-del", func(ctx context.Context) (struct{}, error) {
				return struct{}{}, st.Ctx.DeleteTag(ctx, ws.ID, repoID, tagName)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
}
