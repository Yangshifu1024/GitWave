package history

import (
	"fmt"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// BlamePanel displays line-by-line git blame attribution using a virtualized ui.Table.
func BlamePanel(st *state.AppState, rs *state.RepoUIState) {
	ui.Column().Style(kit.FillAll).Children(func() {
		ui.Row().Style(
			s.Padding(6, 10),
			s.Gap(8),
			s.Align(s.Center),
			s.BorderWidth(0, 0, 1, 0),
			s.BorderColor(s.Palette.Border),
		).Children(func() {
			ui.Button(st.Locale.TR("commits.inspect.fileHistory")).OnClick(func() { rs.OpenFileHistory(rs.BlamePath.Peek()) })
			ui.Button(st.Locale.TR("diff.preview.back")).OnClick(func() {
				rs.DetailMode.Set(state.DetailDiff)
			})
			ui.Text(func() string {
				return st.Locale.R("diff.file.blame") + ": " + rs.BlamePath.Get()
			}).Style(s.FontSize(12), s.FontWeight(s.Semibold), s.Grow(1))
			ui.Text(func() string {
				return st.Locale.R("repo.blame.lineCount", i18n.P("count", len(rs.BlameLines.Get())))
			}).Style(kit.MutedSmall)
		})

		ui.Dynamic(func() {
			cols := []ui.TableColumn{
				{Title: "#", ID: "line", Width: 48, Align: s.End, Fixed: true},
				{Title: st.Locale.R("app.historyColumns.commit"), ID: "sha", Width: 76, Fixed: true},
				{Title: st.Locale.R("app.historyColumns.author"), ID: "author", Width: 120},
				{Title: st.Locale.R("app.historyColumns.time"), ID: "date", Width: 120},
				{Title: st.Locale.R("repo.blame.code"), ID: "code"},
			}
			ui.Table(rs.BlameLines, func(ln domain.BlameLine) uint32 { return ln.LineNo }, cols, func(ln domain.BlameLine, col int) {
				switch col {
				case 0:
					ui.Text(fmt.Sprintf("%d", ln.LineNo)).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted))
				case 1:
					short := ln.SHA
					if len(short) > 7 {
						short = short[:7]
					}
					ui.Text(short).Style(kit.MonoSmall, s.TextColor(s.Palette.Accent))
				case 2:
					ui.Text(ln.Author).Style(s.FontSize(11), s.SingleLine(true))
				case 3:
					ui.Text(st.FormatUnixTimestamp(ln.Time)).Style(kit.MutedSmall)
				default:
					ui.Text(ln.Content).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(11), s.SingleLine(true))
				}
			}).RowHeight(24).OnActivate(func(ln domain.BlameLine) {
				if ws := st.ActiveWorkspace.Peek(); ws != nil && ln.SHA != "" {
					rs.ActiveTab.Set(state.TabHistory)
					rs.DetailMode.Set(state.DetailDiff)
					st.SelectCommit(ws.ID, rs.RepoID, ln.SHA)
				}
			}).Style(s.Grow(1), s.Width(s.Fill))
		})
	})
}
