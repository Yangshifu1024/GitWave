package dialogs

import (
	"context"
	"path/filepath"
	"sync/atomic"
	"time"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

var forceQuit atomic.Bool

// InstallQuitGuard attaches MyGo quit and window close hooks to prevent losing uncommitted changes
// or interrupting active Git sync writes.
func InstallQuitGuard(win *mygo.Window, st *state.AppState) {
	checkBeforeExit := func() (allowNow bool) {
		if forceQuit.Load() || st == nil || st.Ctx == nil {
			return true
		}
		if st.GitBusy.Peek() {
			st.StatusText.Set(st.Locale.T("quitGuard.busy"))
			return false
		}
		ws := st.ActiveWorkspace.Peek()
		if ws == nil || len(ws.Repos) == 0 {
			return true
		}

		ctx, cancel := context.WithTimeout(st.Ctx.Lifetime(), 500*time.Millisecond)
		defer cancel()
		changes, _ := st.Ctx.ProbeRepoChanges(ctx, ws.Repos, "", app.ChangesUnknown)
		var list []state.DirtyRepoInfo
		for _, r := range ws.Repos {
			if r.Status != domain.RepoStatusActive || changes[r.ID] == app.ChangesClean {
				continue
			}
			name := filepath.Base(r.Path)
			if r.Nickname != nil && *r.Nickname != "" {
				name = *r.Nickname
			}
			fileCount := -1
			if changes[r.ID] == app.ChangesPresent {
				if wc, wcErr := st.Ctx.GetWorkingCopy(ctx, ws.ID, r.ID); wcErr == nil {
					fileCount = len(wc.Files)
				}
			}
			list = append(list, state.DirtyRepoInfo{
				RepoID:    r.ID,
				Name:      name,
				Path:      r.Path,
				FileCount: fileCount,
			})
		}
		if len(list) == 0 {
			return true
		}
		st.Post(func() {
			st.DirtyOnQuit.Set(list)
			st.OpenDialog(state.DialogQuitConfirm)
		})
		return false
	}

	if mygo.App != nil {
		mygo.App.OnBeforeQuit(func(e *mygo.QuitEvent) {
			if e.SessionEnding {
				return
			}
			if !checkBeforeExit() {
				e.PreventDefault()
			}
		})
	}
	if win != nil {
		win.OnClose(func(e *mygo.CloseEvent) {
			if !checkBeforeExit() {
				e.PreventDefault()
			}
		})
	}
}

// QuitGuardDialog renders the uncommitted-changes confirmation modal before quitting.
func QuitGuardDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogQuitConfirm && len(st.DirtyOnQuit.Get()) > 0
	}, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("quitGuard.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(st.Locale.TR("quitGuard.description")).Style(kit.MutedSmall)

		ui.ScrollView().Style(s.MaxHeight(220), s.Width(s.Fill)).Children(func() {
			ui.For(st.DirtyOnQuit, func(d state.DirtyRepoInfo) string { return d.RepoID }, func(d state.DirtyRepoInfo) {
				ui.Row().Style(s.Padding(6, 10), s.Radius(6), s.Background(s.Palette.SurfaceHover), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
					ui.Text(d.Name).Style(s.FontSize(12), s.FontWeight(s.Medium))
					if d.FileCount < 0 {
						ui.Text(st.Locale.TR("quitGuard.statusUnknown")).Style(kit.MutedSmall)
					} else {
						ui.Text(st.Locale.TR("quitGuard.fileCount", i18n.P("count", d.FileCount))).Style(kit.MutedSmall)
					}
				})
			})
		})

		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("quitGuard.cancel")).OnClick(func() {
				st.DirtyOnQuit.Set(nil)
				st.CloseDialog()
			})
			ui.PrimaryButton(st.Locale.TR("quitGuard.confirm")).OnClick(func() {
				forceQuit.Store(true)
				st.DirtyOnQuit.Set(nil)
				st.CloseDialog()
				if mygo.App != nil {
					mygo.App.Quit()
				}
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v {
			st.DirtyOnQuit.Set(nil)
			st.CloseDialog()
		}
	})
}
