package history

import (
	"context"
	"fmt"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/changes"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

type patchSelection struct {
	base, target string
	file         domain.FileSummary
}

func renderInspection(st *state.AppState, rs *state.RepoUIState, req state.HistoryInspection) {
	ws := st.ActiveWorkspace.Peek()
	if ws == nil {
		return
	}
	loadKey, patchKey := "inspect:"+rs.RepoID, "inspect-patch:"+rs.RepoID
	cancelTasks := func() { st.CancelTask(loadKey); st.CancelTask(patchKey) }
	// MyGo builds a replacement before disposing the old panel.
	ownerKey := "inspection-view:" + rs.RepoID
	owner := st.NextGeneration(ownerKey)
	cancelTasks()
	ui.OnCleanup(func() {
		if st.IsCurrentGeneration(ownerKey, owner) {
			cancelTasks()
		}
	})
	selection := ui.NewSignal[*patchSelection](nil)
	ui.Column().Style(kit.FillAll, s.Gap(4), s.Padding(4, 8)).Children(func() {
		ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
			if req.FilePath != "" {
				ui.Text(st.Locale.TR("commits.inspect.fileHistory")).Style(s.FontWeight(s.Semibold))
				ui.Text(req.FilePath).Style(s.Grow(1), s.SingleLine(true)).Tooltip(req.FilePath)
			} else {
				comparisonControls(st, rs, req)
			}
			ui.Button(st.Locale.TR("commits.action.close")).OnClick(func() { rs.Inspection.Set(nil) })
		})
		left := func() {
			if req.FilePath != "" {
				fileHistoryList(st, rs, ws.ID, req.FilePath, loadKey, selection)
				return
			}
			comparisonFiles(st, rs, ws.ID, req, loadKey, selection)
		}
		right := func() {
			ui.DynamicOn(func() *patchSelection { return selection.Get() }, func(selected *patchSelection) {
				if selected == nil {
					return
				}
				inspectionPatch(st, rs, ws.ID, patchKey, *selected)
			})
		}
		ui.SplitPercent(st.Layout.HistoryFilesPct, left, right).Limits(ui.SplitLimits{FirstMin: 180, SecondMin: 220}).Style(s.Grow(1), s.Width(s.Fill))
	})
}

func comparisonControls(st *state.AppState, rs *state.RepoUIState, req state.HistoryInspection) {
	base, target := ui.NewSignal(req.Base), ui.NewSignal(req.Target)
	three := ui.NewSignal(req.ThreeDot)
	ui.TextInput(base).Placeholder(st.Locale.TR("commits.inspect.base")).Style(s.Grow(1))
	ui.Button("⇄").Tooltip(st.Locale.TR("commits.inspect.swap")).OnClick(func() { rs.OpenComparison(target.Peek(), base.Peek(), three.Peek()) })
	ui.TextInput(target).Placeholder(st.Locale.TR("commits.inspect.target")).Style(s.Grow(1))
	ui.Checkbox(three, st.Locale.T("commits.inspect.threeDot"))
	ui.Button(st.Locale.TR("commits.inspect.compare")).Disabled(func() bool { return strings.TrimSpace(base.Get()) == "" || strings.TrimSpace(target.Get()) == "" }).OnClick(func() {
		rs.OpenComparison(strings.TrimSpace(base.Peek()), strings.TrimSpace(target.Peek()), three.Peek())
	})
}

func comparisonFiles(st *state.AppState, rs *state.RepoUIState, wsID string, req state.HistoryInspection, key string, selection *ui.Signal[*patchSelection]) {
	if req.Base == "" || req.Target == "" || st.Ctx == nil {
		return
	}
	result := ui.NewSignal[*gitcli.RefComparison](nil)
	busy := ui.NewSignal(true)
	state.RunTask(st, key, func(ctx context.Context) (gitcli.RefComparison, error) {
		return st.Ctx.CompareRefs(ctx, wsID, rs.RepoID, req.Base, req.Target, req.ThreeDot)
	}, func(r gitcli.RefComparison, err error) {
		busy.Set(false)
		if err != nil {
			st.ShowError(err)
			return
		}
		result.Set(&r)
		if len(r.Files) > 0 {
			selection.Set(&patchSelection{r.Base, r.Target, r.Files[0]})
		}
	})
	ui.Column().Style(kit.FillAll).Children(func() {
		ui.Show(busy, func() { ui.Spinner() })
		ui.DynamicOn(func() *gitcli.RefComparison { return result.Get() }, func(r *gitcli.RefComparison) {
			if r == nil {
				return
			}
			if r.TooLarge {
				ui.Text(st.Locale.TR("commits.inspect.limit"))
				return
			}
			var add, del uint64
			for _, f := range r.Files {
				add += uint64(f.Additions)
				del += uint64(f.Deletions)
			}
			ui.Text(fmt.Sprintf("%s → %s", req.Base, req.Target)).Style(s.SingleLine(true))
			ui.Text(st.Locale.TR("commits.inspect.stats", i18n.P("n", len(r.Files)), i18n.P("add", add), i18n.P("del", del))).Style(kit.MutedSmall)
			ui.List(func() []domain.FileSummary { return r.Files }, func(f domain.FileSummary) string { return f.Path }, func(f domain.FileSummary, _ ui.ListRow) {
				name := f.Path
				if f.OldPath != nil {
					name = *f.OldPath + " → " + f.Path
				}
				ui.Row().Style(s.Width(s.Fill), s.Gap(6), s.Align(s.Center)).Children(func() {
					kit.FileStatusIcon(string(f.Kind))
					ui.Text(name).Style(s.SingleLine(true)).Tooltip(name)
				}).OnClick(func() { selection.Set(&patchSelection{r.Base, r.Target, f}) })
			}).RowHeight(24).Style(s.Grow(1), s.Width(s.Fill))
		})
	})
}

func fileHistoryList(st *state.AppState, rs *state.RepoUIState, wsID, path, key string, selection *ui.Signal[*patchSelection]) {
	if st.Ctx == nil {
		return
	}
	rows := ui.NewSignalFunc([]domain.CommitSummary(nil), nil)
	head := ""
	more, busy := ui.NewSignal(false), ui.NewSignal(true)
	previous := ui.NewSignal("")
	choose := func(c domain.CommitSummary) {
		parent := ""
		if len(c.Parents) > 0 {
			parent = c.Parents[0]
		}
		f := domain.FileSummary{Path: path}
		if older := previous.Peek(); older != "" {
			all := rows.Peek()
			if len(all) > 0 && all[len(all)-1].SHA == c.SHA {
				f.OldPath = &older
			}
		}
		selection.Set(&patchSelection{parent, c.SHA, f})
	}
	load := func() {
		pinned, offset := head, len(rows.Peek())
		state.RunTask(st, key, func(ctx context.Context) (gitcli.FileHistoryPage, error) {
			return st.Ctx.FileHistory(ctx, wsID, rs.RepoID, path, pinned, offset)
		}, func(page gitcli.FileHistoryPage, err error) {
			busy.Set(false)
			if err != nil {
				st.ShowError(err)
				return
			}
			head = page.Head
			previous.Set(page.PreviousPath)
			more.Set(page.More)
			rows.Set(append(rows.Peek(), page.Commits...))
			if offset == 0 && len(page.Commits) > 0 {
				choose(page.Commits[0])
			}
		})
	}
	ui.Column().Style(kit.FillAll).Children(func() {
		ui.Show(busy, func() { ui.Spinner() })
		ui.Show(func() bool { return !busy.Get() && len(rows.Get()) == 0 }, func() { ui.Text(st.Locale.TR("commits.inspect.emptyHistory")) })
		ui.List(rows, func(c domain.CommitSummary) string { return c.SHA }, func(c domain.CommitSummary, _ ui.ListRow) {
			ui.Text(c.SHA[:8]+"  "+c.MessageSummary).Style(s.SingleLine(true), s.Width(s.Fill)).Tooltip(c.MessageSummary).OnClick(func() { choose(c) })
		}).RowHeight(24).Style(s.Grow(1), s.Width(s.Fill))
		ui.Show(more, func() {
			ui.Button(st.Locale.TR("palette.continueSearch")).Disabled(busy).OnClick(func() {
				if !busy.Peek() {
					busy.Set(true)
					load()
				}
			})
		})
		ui.Show(func() bool { return previous.Get() != "" }, func() {
			ui.Button(func() string { return st.Locale.R("commits.inspect.older", i18n.P("path", previous.Get())) }).OnClick(func() { rs.OpenFileHistory(previous.Peek()) })
		})
	})
	load()
}

func inspectionPatch(st *state.AppState, rs *state.RepoUIState, wsID, key string, pick patchSelection) {
	if st.Ctx == nil {
		return
	}
	p := ui.NewSignal[*gitcli.DiffPreview](nil)
	busy := ui.NewSignal(true)
	state.RunTask(st, key, func(ctx context.Context) (gitcli.DiffPreview, error) {
		return st.Ctx.ComparisonPatch(ctx, wsID, rs.RepoID, pick.base, pick.target, pick.file)
	}, func(preview gitcli.DiffPreview, err error) {
		busy.Set(false)
		if err != nil {
			st.ShowError(err)
			return
		}
		p.Set(&preview)
	})
	ui.Column().Style(kit.FillAll).Children(func() {
		ui.Text(pick.file.Path).Style(kit.MonoSmall, s.SingleLine(true))
		ui.Show(busy, func() { ui.Spinner() })
		ui.DynamicOn(func() *gitcli.DiffPreview { return p.Get() }, func(cur *gitcli.DiffPreview) {
			if cur == nil {
				return
			}
			if cur.Truncated {
				ui.Text(st.Locale.TR("commits.inspect.limit"))
			}
			if cur.TooLarge {
				return
			}
			if len(cur.Diff.Files) == 0 || len(cur.Diff.Files[0].Hunks) == 0 {
				ui.Text(st.Locale.TR("commits.inspect.noText"))
				return
			}
			changes.RenderDomainFileDiff(st, rs, cur.Diff.Files[0], false, nil)
		})
	})
}
