package workbench

import (
	"context"
	"time"

	"github.com/nsgo-dev/nsgo/base"
	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/ui"
)

type revisionView struct {
	path, base, tip   string
	repo              *backend
	files             []fileDiff
	commits           []commitDetails
	diff              preview
	err               string
	loading, expanded bool
}

func (w *workbench) openRevisionView(view revisionView) {
	if w.core == nil {
		return
	}
	w.closeRevisionView()
	view.repo = w.core
	w.loadRevisionView(view, "", false)
}

func (w *workbench) closeRevisionView() {
	if w.stopRevisionView != nil {
		w.stopRevisionView()
		w.stopRevisionView = nil
	}
	w.revisionView.Set(nil)
}

func (w *workbench) loadRevisionView(view revisionView, file string, expanded bool) {
	if w.stopRevisionView != nil {
		w.stopRevisionView()
	}
	ctx, cancel := context.WithCancel(w.appCtx)
	w.stopRevisionView = cancel
	view.loading, view.expanded = true, expanded
	w.revisionView.Set(&view)
	go func() {
		result := view
		result.loading = false
		result.err = ""
		var err error
		switch {
		case view.path != "":
			result.commits, err = view.repo.repo.PathHistory(ctx, view.tip, view.path)
		case file == "":
			var diff preview
			diff, err = view.repo.repo.CompareCommits(ctx, view.base, view.tip, "", false)
			result.files = diff.Files
		default:
			result.diff, err = view.repo.repo.CompareCommits(ctx, view.base, view.tip, file, expanded)
		}
		if err != nil {
			result.err = changesWriteError(err)
		}
		w.cx.Post(func() {
			if ctx.Err() == nil && w.core == view.repo && w.revisionView.Get() == &view {
				w.revisionView.Set(&result)
			}
		})
	}()
}

func (w *workbench) revisionDialog(chrome palette) core.Node {
	return core.Show{When: func() bool { return w.revisionView.Get() != nil }, Then: func(cx *core.Scope) core.Node {
		collapsed := core.NewSignal(cx, false)
		return core.Dynamic(func(*core.Scope) core.Node {
			view := w.revisionView.Get()
			if view == nil {
				return core.View{}
			}
			title := w.tr("Compare commits", "比较提交")
			description := shortSHA(view.base) + " → " + shortSHA(view.tip)
			var children []core.Node
			if view.path != "" {
				title, description = w.tr("Path history", "路径历史"), view.path
				for _, entry := range view.commits {
					label := shortSHA(entry.SHA) + "  " + time.Unix(entry.Time, 0).Format("2006-01-02") + "  " + entry.Message
					children = append(children, action(chrome, label, func() {
						w.closeRevisionView()
						w.locatePaletteCommit(entry.SHA)
					}))
				}
			} else {
				for _, file := range view.files {
					children = append(children, action(chrome, file.Path, func() { w.loadRevisionView(*view, file.Path, false) }))
				}
			}
			if len(children) == 0 && !view.loading && view.err == "" {
				children = append(children, chrome.label(w.tr("No results", "没有结果"), chrome.muted, 13))
			}
			nodes := []core.Node{core.Scroll{Style: core.Style{MaxHeight: core.Pt(180)}, Children: children}}
			switch {
			case view.loading:
				nodes = append(nodes, chrome.label(w.tr("Loading…", "正在加载…"), chrome.muted, 13))
			case view.err != "":
				nodes = append(nodes, core.Text{Content: view.err, Role: core.RoleAlert})
			case len(view.diff.Files) != 0:
				file := view.diff.Files[0].Path
				nodes = append(nodes, core.View{Style: core.Style{Height: core.Pt(340)}, Children: []core.Node{
					w.fileDiffView(chrome, view.diff, fileDiffOptions{collapsed: collapsed, expanded: view.expanded, expand: func() { w.loadRevisionView(*view, file, true) }}),
				}})
			}
			return fadeDialog(ui.Dialog{TestID: "revision-dialog", Title: title, Description: description,
				Style: core.Style{Width: core.Pt(760)}, Open: func() bool { return w.revisionView.Get() != nil },
				OnOpenChange: func(open bool, _ base.Reason) {
					if !open {
						w.closeRevisionView()
					}
				},
				Children: nodes, Footer: []core.Node{action(chrome, w.tr("Close", "关闭"), w.closeRevisionView)}})
		})
	}}
}
