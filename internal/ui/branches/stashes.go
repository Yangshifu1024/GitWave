package branches

import (
	"context"
	"fmt"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// StashCreateDialog renders a focused 480px modal to create a stash (opened from TitleBar Stash button).
func StashCreateDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	msg := ui.NewSignal("")
	includeUntracked := ui.NewSignal(true)

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogStashCreate }, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("changes.stash.saveTitle")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.TextInput(msg).Placeholder(st.Locale.TR("changes.stash.messagePlaceholder"))
		ui.Dynamic(func() {
			ui.Checkbox(includeUntracked, st.Locale.R("changes.stash.includeUntracked"))
		})
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("changes.stash.saveButton")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				if st.Ctx == nil || ws == nil || repo == nil {
					return
				}
				m := strings.TrimSpace(msg.Peek())
				untracked := includeUntracked.Peek()
				state.RunTask(st, "stash-create", func(ctx context.Context) (string, error) {
					return st.Ctx.SaveStash(ctx, ws.ID, repo.ID, m, untracked)
				}, func(_ string, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					msg.Set("")
					st.StatusText.Set(st.Locale.T("status.changesStashed"))
					st.CloseDialog()
					st.RefreshActiveRepo()
				})
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogStashCreate {
			st.CloseDialog()
		}
	})
}

// StashDetailDialog renders a large viewport modal inspecting a stash's files and full diffs.
func StashDetailDialog(st *state.AppState, renderDiff func(file domain.FileDiff, split *ui.Signal[bool])) {
	open := ui.NewSignal(false)
	selectedPath := ui.NewSignal("")
	split := ui.NewSignal(false)
	filesSplitW := ui.NewSignal[float32](280)

	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogStashDetail && st.StashDetail.Get() != nil
	}, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(1080), s.MaxWidth(1200), s.Height(620), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Dynamic(func() {
			det := st.StashDetail.Get()
			if det == nil {
				return
			}
			ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween), s.Width(s.Fill)).Children(func() {
				ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
					icons.Render(icons.Archive, 16)
					ui.Text(fmt.Sprintf("stash@{%d}: %s", det.Entry.Index, det.Entry.Message)).Style(s.FontSize(15), s.FontWeight(s.Semibold), s.SingleLine(true))
				})
				ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
					ui.Button(func() string {
						if split.Get() {
							return st.Locale.R("app.workbench.sideBySide")
						}
						return st.Locale.R("app.workbench.unified")
					}).OnClick(func() {
						split.Update(func(v bool) bool { return !v })
					})
					if repo := st.ActiveRepo(); repo != nil {
						ui.Button(st.Locale.TR("changes.stash.apply")).OnClick(func() {
							runStashAction(st, repo.ID, det.Entry.Index, domain.StashActionApply)
							st.CloseDialog()
						})
						ui.PrimaryButton(st.Locale.TR("changes.stash.pop")).OnClick(func() {
							runStashAction(st, repo.ID, det.Entry.Index, domain.StashActionPop)
							st.CloseDialog()
						})
					}
					ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
				})
			})

			if len(det.Diffs) == 0 {
				kit.EmptyState(st.Locale.TR("changes.stash.noStashes"), st.Locale.TR("changes.stash.detailEmptyFiles"))
				return
			}
			ui.Split(filesSplitW, func() {
				ui.ScrollView().Style(kit.FillAll, s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6), s.Padding(4)).Children(func() {
					for _, fd := range det.Diffs {
						f := fd
						active := selectedPath.Get() == f.Path || (selectedPath.Peek() == "" && f.Path == det.Diffs[0].Path)
						ui.Row().Style(
							s.Padding(5, 8),
							s.Gap(6),
							s.Radius(6),
							s.Align(s.Center),
							s.When(active, s.Background(s.Palette.Selection)),
							s.Hover(s.Background(s.Palette.SurfaceHover)),
						).Children(func() {
							kind := "modified"
							if f.Untracked != nil && *f.Untracked {
								kind = "untracked"
							} else if f.OldSHA == nil {
								kind = "added"
							} else if f.NewSHA == nil {
								kind = "deleted"
							}
							kit.FileStatusIcon(kind)
							ui.Text(f.Path).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
							kit.DiffStatPill(f.Additions, f.Deletions)
						}).OnClick(func() {
							selectedPath.Set(f.Path)
						})
					}
				})
			}, func() {
				cur := selectedPath.Get()
				var chosen domain.FileDiff
				chosen = det.Diffs[0]
				for _, fd := range det.Diffs {
					if fd.Path == cur {
						chosen = fd
						break
					}
				}
				if renderDiff != nil {
					renderDiff(chosen, split)
				} else {
					ui.ScrollView().Style(kit.FillAll, s.Padding(12)).Children(func() {
						ui.Text(fmt.Sprintf("%s (+%d -%d)", chosen.Path, chosen.Additions, chosen.Deletions)).Style(kit.MonoSmall)
					})
				}
			}).Style(s.Grow(1), s.Width(s.Fill))
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogStashDetail {
			st.StashDetail.Set(nil)
			st.CloseDialog()
		}
	})
}

// StashesSidebarSection renders the inline collapsible Stashes list in Sidebar with View/Apply/Pop/Drop actions.
func StashesSidebarSection(st *state.AppState, rs *state.RepoUIState) {
	open := rs.StashesSectionOpen
	if open == nil {
		open = ui.NewSignal(false)
	}
	kit.DisclosureHeader(st.Locale.TR("changes.stash.title"), open, func() int { return len(rs.Stashes.Get()) }, func() {
		kit.ToolbarIconButton(icons.Plus, st.Locale.TR("changes.stash.buttonTitle"), func() {
			st.OpenDialog(state.DialogStashCreate)
		})
	})
	ui.Show(open, func() {
		ui.Show(func() bool { return len(rs.Stashes.Get()) == 0 }, func() {
			ui.Text(st.Locale.TR("changes.stash.noStashes")).Style(kit.MutedSmall, s.Padding(2, 16))
		})
		ui.For(rs.Stashes, func(entry domain.StashEntry) string { return entry.OID }, func(entry domain.StashEntry) {
			stashLabel := fmt.Sprintf("stash@{%d}", entry.Index)
			row := ui.Row().Style(
				s.Padding(4, 8),
				s.Gap(4),
				s.Align(s.Center),
				s.Radius(6),
				s.Hover(s.Background(s.Palette.SurfaceHover)),
			).Children(func() {
				ui.Icon(icons.Archive).Style(s.Width(12), s.Height(12), s.TextColor(s.Palette.TextMuted))
				ui.Text(entry.Message).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1)).Tooltip(fmt.Sprintf("stash@{%d}: %s", entry.Index, entry.Message))
				kit.ToolbarIconButton(icons.Eye, st.Locale.TR("changes.stash.viewTooltip"), func() {
					openStashDetail(st, rs.RepoID, entry)
				})
				kit.ToolbarIconButton(icons.Check, st.Locale.TR("changes.stash.applyTooltip"), func() {
					runStashAction(st, rs.RepoID, entry.Index, domain.StashActionApply)
				})
				kit.ToolbarIconButton(icons.Undo, st.Locale.TR("changes.stash.popTooltip"), func() {
					runStashAction(st, rs.RepoID, entry.Index, domain.StashActionPop)
				})
				kit.ToolbarIconButton(icons.Trash, st.Locale.TR("changes.stash.dropTooltip"), func() {
					st.OpenConfirm(
						st.Locale.T("changes.stash.dropConfirmTitle", i18n.P("label", stashLabel)),
						st.Locale.T("changes.stash.dropConfirmIrreversible"),
						st.Locale.T("changes.stash.dropConfirm"),
						true,
						func() {
							runStashAction(st, rs.RepoID, entry.Index, domain.StashActionDrop)
						},
					)
				})
			})
			row.ContextMenu(func(m *ui.Menu) {
				m.Item(st.Locale.T("changes.stash.view") + "…").OnClick(func() { openStashDetail(st, rs.RepoID, entry) })
				m.Item(st.Locale.T("changes.stash.apply")).OnClick(func() { runStashAction(st, rs.RepoID, entry.Index, domain.StashActionApply) })
				m.Item(st.Locale.T("changes.stash.pop")).OnClick(func() { runStashAction(st, rs.RepoID, entry.Index, domain.StashActionPop) })
				m.Separator()
				m.Item(st.Locale.T("changes.stash.drop") + "…").Danger().OnClick(func() {
					st.OpenConfirm(
						st.Locale.T("changes.stash.dropConfirmTitle", i18n.P("label", stashLabel)),
						st.Locale.T("changes.stash.dropConfirmIrreversible"),
						st.Locale.T("changes.stash.dropConfirm"),
						true,
						func() {
							runStashAction(st, rs.RepoID, entry.Index, domain.StashActionDrop)
						},
					)
				})
			})
		})
	})
}

func openStashDetail(st *state.AppState, repoID string, entry domain.StashEntry) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	state.RunTask(st, "stash-diff", func(ctx context.Context) (gitcli.DiffSummary, error) {
		return st.Ctx.StashDiff(ctx, ws.ID, repoID, entry.OID)
	}, func(d gitcli.DiffSummary, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		st.StashDetail.Set(&state.StashDetailState{
			Entry: entry,
			Diffs: d.Files,
		})
		st.OpenDialog(state.DialogStashDetail)
	})
}

// StashesDialog manages saving, applying, popping, dropping, and previewing stashes from Command Palette / menu.
func StashesDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	msg := ui.NewSignal("")
	includeUntracked := ui.NewSignal(false)

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogStashes }, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(640), s.MaxHeight(560), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("changes.stash.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))

		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.TextInput(msg).Placeholder(st.Locale.TR("changes.stash.messagePlaceholder")).Style(s.Grow(1))
			ui.Dynamic(func() {
				ui.Checkbox(includeUntracked, st.Locale.R("changes.stash.includeUntracked"))
			})
			ui.PrimaryButton(st.Locale.TR("changes.stash.saveButton")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				if st.Ctx == nil || ws == nil || repo == nil {
					return
				}
				m := strings.TrimSpace(msg.Peek())
				untracked := includeUntracked.Peek()
				state.RunTask(st, "stash-save", func(ctx context.Context) (string, error) {
					return st.Ctx.SaveStash(ctx, ws.ID, repo.ID, m, untracked)
				}, func(_ string, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					msg.Set("")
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
			ui.List(rs.Stashes, func(entry domain.StashEntry) string { return entry.OID }, func(entry domain.StashEntry, r ui.ListRow) {
				ui.Row().Style(s.Padding(4, 8), s.Gap(6), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
					stashLabel := fmt.Sprintf("stash@{%d}", entry.Index)
					ui.Text(stashLabel).Style(kit.MonoSmall, s.TextColor(s.Palette.Accent))
					ui.Text(entry.Message).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
					ui.Button(st.Locale.TR("changes.stash.view")).OnClick(func() {
						openStashDetail(st, repo.ID, entry)
					})
					ui.Button(st.Locale.TR("changes.stash.apply")).OnClick(func() { runStashAction(st, repo.ID, entry.Index, domain.StashActionApply) })
					ui.Button(st.Locale.TR("changes.stash.pop")).OnClick(func() { runStashAction(st, repo.ID, entry.Index, domain.StashActionPop) })
					ui.Button(st.Locale.TR("changes.stash.drop")).OnClick(func() {
						st.OpenConfirm(
							st.Locale.T("changes.stash.dropConfirmTitle", i18n.P("label", stashLabel)),
							st.Locale.T("changes.stash.dropConfirmIrreversible"),
							st.Locale.T("changes.stash.dropConfirm"),
							true,
							func() {
								runStashAction(st, repo.ID, entry.Index, domain.StashActionDrop)
							},
						)
					})
				})
			}).RowHeight(34).Style(s.Height(260), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
		})

		ui.Row().Style(s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogStashes {
			st.CloseDialog()
		}
	})
}

func runStashAction(st *state.AppState, repoID string, idx uint32, action domain.StashAction) {
	ws := st.ActiveWorkspace.Peek()
	if st.Ctx == nil || ws == nil {
		return
	}
	state.RunTask(st, "stash-act", func(ctx context.Context) (struct{}, error) {
		return struct{}{}, st.Ctx.ApplyStashAction(ctx, ws.ID, repoID, idx, action)
	}, func(_ struct{}, err error) {
		if err != nil {
			st.ShowError(err)
		}
		st.RefreshActiveRepo()
	})
}
