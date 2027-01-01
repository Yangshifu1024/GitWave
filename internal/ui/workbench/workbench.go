package workbench

import (
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/changes"
	"github.com/Yangshifu1024/GitWave/internal/ui/dialogs"
	"github.com/Yangshifu1024/GitWave/internal/ui/history"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/rebase"
	"github.com/Yangshifu1024/GitWave/internal/ui/settings"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// View returns the root workbench view function ready to mount inside a MyGo window or ui.Tester.
func View(st *state.AppState) func() {
	return func() {
		c := ui.Current()
		st.BindUI(c, nil)
		bindUndoToast(st, c)

		// Apply dynamic transparency on root when OS window vibrancy is active
		vibrant := c.Vibrancy()
		c.Root().Style(s.Dynamic(func() s.Attr {
			if vibrant.Get() {
				return s.Background(s.Transparent)
			}
			return s.Background(s.Palette.Background)
		}))

		// Rebuild native menu when language or active workspace/repo changes
		ui.Watch(func() [3]string {
			wsID := ""
			if ws := st.ActiveWorkspace.Get(); ws != nil {
				wsID = ws.ID
			}
			return [3]string{st.Locale.Locale.Get(), wsID, st.ActiveRepoID.Get()}
		}, func(_, _ [3]string) {
			ApplyAppMenu(st)
		})
		ApplyAppMenu(st)

		// Reactive customizable global shortcuts (slot 0=History, 1=Changes, 2=Settings, 3=Palette)
		ui.Dynamic(func() {
			sc := st.Shortcuts.Get()
			bindCustomShortcut(sc[0], func() {
				if repo := st.ActiveRepo(); repo != nil {
					st.RepoState(repo.ID).ActiveTab.Set(state.TabHistory)
				}
			})
			bindCustomShortcut(sc[1], func() {
				if repo := st.ActiveRepo(); repo != nil {
					st.RepoState(repo.ID).ActiveTab.Set(state.TabChanges)
				}
			})
			bindCustomShortcut(sc[2], func() {
				settings.OpenSettingsTab(st, 0)
			})
			bindCustomShortcut(sc[3], func() {
				st.CommandPalette.Update(func(v bool) bool { return !v })
			})
		})

		// Fixed standard desktop shortcuts
		ui.Shortcut(ui.Cmd, ui.KeyComma, func() {
			settings.OpenSettingsTab(st, 0)
		})
		ui.Shortcut(ui.Cmd, ui.KeyR, func() {
			st.RefreshActiveRepo()
		})
		ui.Shortcut(ui.Cmd, ui.KeyB, func() {
			st.Layout.NavigatorVisible.Update(func(v bool) bool { return !v })
		})

		// Persist split ratio changes cleanly with 300ms debounce
		ui.Watch(func() [6]float32 {
			return [6]float32{
				st.Layout.NavigatorPct.Get(),
				st.Layout.ChangesFilesPct.Get(),
				st.Layout.ChangesEditorPct.Get(),
				st.Layout.HistoryPct.Get(),
				st.Layout.HistoryFilesPct.Get(),
				st.Layout.SidebarReposPct.Get(),
			}
		}, func(_, _ [6]float32) {
			st.DebounceLayoutSave()
		})

		ui.Column().Style(kit.FillAll).Children(func() {
			TitleBar(st)

			gitVersionBanner(st)

			rebase.RebaseBanner(st)

			mainContent := func() {
				ui.Column().Style(kit.FillAll, s.Dynamic(func() s.Attr {
					if st.Theme.Palette.Get().Style.IsLiquid() {
						if st.Layout.NavigatorVisible.Get() {
							return s.Padding(0, 8, 8, 4)
						}
						return s.Padding(0, 8, 8, 8)
					}
					return s.Padding(0)
				})).Children(func() {
					panel := ui.Column().Style(kit.FillAll)
					kit.ApplyGlassChrome(panel, st.Theme, "panel", 0.5)
					panel.Children(func() {
						ui.Dynamic(func() {
							repo := st.ActiveRepoReactive()
							if repo == nil {
								kit.EmptyState(
									st.Locale.TR("app.emptyState.noRepoTitle"),
									st.Locale.TR("app.emptyState.noRepoDescription"),
								)
								return
							}
							tab := st.RepoState(repo.ID).ActiveTab.Get()
							if tab == state.TabChanges {
								changes.View(st, func(rs *state.RepoUIState) {
									history.BlamePanel(st, rs)
								})
							} else {
								history.View(st)
							}
						})
					})
				})
			}

			// Focus mode collapses internal view panes only; Navigator remains independently controlled.
			ui.Box().Style(s.Grow(1), s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
				ui.Show(func() bool { return st.Layout.NavigatorVisible.Get() }, func() {
					ui.SplitPercent(st.Layout.NavigatorPct, func() {
						Navigator(st)
					}, mainContent).Reset(17.8).Limits(ui.SplitLimits{
						FirstMin:  180,
						FirstMax:  420,
						SecondMin: 400,
					}).Style(kit.FillAll)
				}, mainContent)
			})
		})

		// Mount global modals and Command Palette
		dialogs.CommandPalette(st)
		dialogs.WorkspaceDialogs(st)
		dialogs.RepositoryDialogs(st)
		dialogs.QuitGuardDialog(st)
		dialogs.ConfirmDialog(st)
		branches.AskpassDialog(st)
		branches.PullOptionsDialog(st)
		branches.PushOptionsDialog(st)
		branches.StashCreateDialog(st)
		branches.StashDetailDialog(st, func(file domain.FileDiff, split *ui.Signal[bool]) {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return
			}
			changes.RenderDomainFileDiff(st, st.RepoState(repo.ID), file, split.Get(), nil)
		})
		branches.TagsDialog(st)
		branches.StashesDialog(st)
		branches.RemotesDialog(st)
		branches.WorktreesDialog(st)
		branches.SubmodulesDialog(st)
		ai.PreviewDialog(st)
		ai.PRDialog(st)
		rebase.Dialog(st)
		settings.HooksDialog(st)
		settings.IgnoreRulesDialog(st)
		settings.IgnoreFileDialog(st)
		settings.LFSDialog(st)
		settings.HealthDialog(st)
	}
}

func gitVersionBanner(st *state.AppState) {
	ui.Show(func() bool { return st.GitCheckError.Get() != "" }, func() {
		ui.Row().Style(
			s.Width(s.Fill),
			s.Padding(8, 12),
			s.Gap(8),
			s.Align(s.Center),
			s.Background(s.Palette.Warning.Alpha(0.14)),
			s.BorderWidth(0, 0, 1, 0),
			s.BorderColor(s.Palette.Warning),
		).Children(func() {
			ui.Icon(icons.AlertTriangle).Style(s.Width(14), s.Height(14), s.TextColor(s.Palette.Warning))
			ui.Text(func() string { return st.GitCheckError.Get() }).Style(s.FontSize(12), s.TextColor(s.Palette.Warning), s.Grow(1))
			ui.Button(st.Locale.TR("app.workbench.retry")).OnClick(func() {
				st.CheckGitVersion()
			})
		})
	})
}

func bindCustomShortcut(spec string, fn func()) {
	norm := strings.ReplaceAll(strings.TrimSpace(spec), "mod+", "CmdOrCtrl+")
	if norm == "" {
		return
	}
	if ks, err := ui.ParseKeyShortcut(norm); err == nil && !ks.IsZero() {
		ui.Shortcut(ks.Mods, ks.Key, fn)
	}
}
