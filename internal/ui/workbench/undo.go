package workbench

import (
	"context"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/egoist/mygo/ui"
)

func bindUndoToast(st *state.AppState, c *ui.Context) {
	if st.Ctx == nil {
		return
	}
	st.Ctx.SetUndoObserver(func(path string, change app.RefChange) {
		if st.Ctx.UndoClosing() {
			return
		}
		st.Post(func() {
			if st.Ctx.UndoClosing() {
				return
			}
			repo := st.ActiveRepo()
			if repo == nil || repo.Path != path {
				return
			}
			c.AddToast(ui.Toast{ID: "git-operation", Title: st.Locale.T("menu.undo.recorded", i18n.P("operation", change.Operation)), Action: st.Locale.T("menu.undo.action"), Timeout: 10 * time.Second, OnAction: func() {
				current := st.ActiveRepo()
				if current != nil && current.Path == path {
					openUndo(st, false, &change)
				}
			}})
		})
	})
}

func openUndo(st *state.AppState, redo bool, expected *app.RefChange) {
	repo := st.ActiveRepo()
	ws := st.ActiveWorkspace.Peek()
	if repo == nil || ws == nil || st.Ctx == nil {
		return
	}
	isCurrentRepo := func() bool {
		currentWS, currentRepo := st.ActiveWorkspace.Peek(), st.ActiveRepo()
		return !st.Ctx.UndoClosing() && currentWS != nil && currentWS.ID == ws.ID && currentRepo != nil && currentRepo.ID == repo.ID
	}
	label := st.Locale.T("menu.undo.action")
	if redo {
		label = st.Locale.T("menu.undo.redo")
	}
	state.RunTask(st, "preview-undo", func(ctx context.Context) (app.UndoPreview, error) {
		return st.Ctx.PreviewUndo(ctx, ws.ID, repo.ID, redo)
	}, func(preview app.UndoPreview, err error) {
		if !isCurrentRepo() {
			return
		}
		if err != nil {
			st.ShowError(err)
			return
		}
		if expected != nil && (!preview.Change.At.Equal(expected.At) || preview.Change.Ref != expected.Ref) {
			return
		}
		display := func(oid string) string {
			if oid == "" {
				return st.Locale.T("menu.undo.absent")
			}
			return oid
		}
		desc := st.Locale.T("menu.undo.move", i18n.P("operation", preview.Change.Operation), i18n.P("ref", preview.Change.Ref), i18n.P("from", display(preview.Change.Before)), i18n.P("to", display(preview.Change.After)))
		if preview.Published {
			desc += "\n" + st.Locale.T("menu.undo.published")
		}
		st.OpenConfirm(label, desc, label, true, func() {
			if !isCurrentRepo() {
				return
			}
			state.RunTask(st, "apply-undo:"+repo.ID, func(ctx context.Context) (struct{}, error) {
				return struct{}{}, st.Ctx.ApplyUndo(ctx, ws.ID, repo.ID, preview)
			}, func(_ struct{}, err error) {
				if err != nil {
					st.ShowError(err)
				}
				st.RefreshActiveRepo()
			})
		})
	})
}
