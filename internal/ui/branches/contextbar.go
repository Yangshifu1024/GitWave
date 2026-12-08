package branches

import (
	"context"
	"path/filepath"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// RefreshButton renders the manual repository refresh icon button with a loading spinner
// while RefreshActiveRepo is running.
func RefreshButton(st *state.AppState, rs *state.RepoUIState) ui.Element {
	return ui.Button("").
		Label(st.Locale.TR("common.refresh")).
		Tooltip(st.Locale.TR("common.refresh")).
		Disabled(rs.Refreshing).
		Style(
			s.Height(26),
			s.Width(28),
			s.Padding(0),
			s.Justify(s.Center),
			s.Align(s.Center),
			s.Background(s.Transparent),
			s.BorderWidth(0),
			s.Hover(s.Background(s.Palette.SurfaceHover)),
		).
		OnClick(func() {
			st.RefreshActiveRepo()
		}).
		Children(func() {
			ui.Show(rs.Refreshing, func() {
				ui.Spinner().Style(s.FontSize(11))
			}, func() {
				icons.Render(icons.Refresh, 14)
			})
		})
}

// ActivityStrip renders the right-aligned header activity group:
// hidden-sidebar view switch buttons, active sync spinner + stage + Cancel button,
// and auto-refresh status badge.
func ActivityStrip(st *state.AppState, rs *state.RepoUIState) {
	ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
		// When Navigator is hidden, surface quick History / Changes toggle buttons.
		ui.Show(func() bool { return !st.Layout.NavigatorVisible.Get() }, func() {
			ui.Row().Style(s.Gap(4), s.Align(s.Center)).Children(func() {
				kit.GhostButton(icons.History, st.Locale.TR("app.workbench.history"), func() {
					rs.ActiveTab.Set(state.TabHistory)
				})
				kit.GhostButton(icons.Changes, st.Locale.TR("app.workbench.changes"), func() {
					rs.ActiveTab.Set(state.TabChanges)
				})
			})
		})

		// Active Sync progress indicator + Cancel button
		ui.Show(func() bool { return rs.SyncRunning.Get() }, func() {
			ui.Row().Style(
				s.Gap(6),
				s.Align(s.Center),
				s.Padding(2, 8),
				s.Radius(6),
				s.Background(s.Palette.Surface),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Border),
			).Children(func() {
				ui.Spinner()
				ui.Text(func() string {
					stage := rs.SyncStage.Get()
					if stage == "" {
						return st.Locale.R("status.sync.remoteOp")
					}
					return stage
				}).Style(kit.MutedSmall, s.SingleLine(true), s.MaxWidth(160))
				kit.ToolbarIconButton(icons.Close, st.Locale.TR("status.sync.cancel"), func() {
					CancelSync(st)
				})
			})
		})

		// Auto-refresh badge & manual refresh action
		ui.Show(func() bool { return st.AutoRefreshEnabled.Get() }, func() {
			ui.Badge(func() string {
				mins := st.AutoRefreshIntervalSec.Get() / 60
				if mins < 1 {
					return st.Locale.R("status.autoRefreshBadgeSec", i18n.P("n", st.AutoRefreshIntervalSec.Get()))
				}
				return st.Locale.R("status.autoRefreshBadgeMin", i18n.P("n", mins))
			}).Tooltip(st.Locale.TR("status.autoRefreshTooltip")).OnClick(func() {
				if !rs.Refreshing.Peek() {
					st.RefreshActiveRepo()
				}
			})
		})
	})
}

// RepositoryContextBar renders the 46-DIP repository context strip with repo name,
// searchable BranchPickerPopover, RefreshButton, and ActivityStrip.
func RepositoryContextBar(st *state.AppState, rs *state.RepoUIState) {
	ui.Row().Style(
		s.Height(46),
		s.Width(s.Fill),
		s.Padding(0, 12),
		s.Gap(10),
		s.Align(s.Center),
		kit.BorderBottom,
	).Children(func() {
		ui.Text(func() string {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return ""
			}
			if repo.Nickname != nil && *repo.Nickname != "" {
				return *repo.Nickname
			}
			return filepath.Base(repo.Path)
		}).Style(s.FontSize(13), s.FontWeight(s.Semibold), s.SingleLine(true))

		BranchPickerPopover(st, rs)
		RefreshButton(st, rs)
		ui.Spacer()
		ActivityStrip(st, rs)
		if st.Ctx != nil {
			_ = context.Background()
		}
	})
}
