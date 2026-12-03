package workbench

import (
	"path/filepath"
	"slices"
	"time"

	"github.com/nsgo-dev/nsgo/base"
	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/ui"
)

type operationRecord struct {
	at                      time.Time
	operation, repo, detail string
	failed                  bool
}

func (w *workbench) recordOperation(key changesWriteKey, operation, detail string, failed bool) {
	if key.path == "" {
		return
	}
	history := w.operationHistory.Get()
	next := slices.Clone(history[max(0, len(history)-199):])
	w.operationHistory.Set(append(next, operationRecord{
		at: time.Now(), operation: operation, repo: key.path, detail: detail, failed: failed,
	}))
}

func (w *workbench) operationHistoryDialog(chrome palette) core.Node {
	title := w.tr("Operation history", "操作记录")
	close := func() { w.operationHistoryOpen.Set(false) }
	return fadeDialog(ui.Dialog{Title: title, Open: w.operationHistoryOpen.Get, Style: core.Style{Width: core.Pt(660)},
		OnOpenChange: func(open bool, _ base.Reason) { w.operationHistoryOpen.Set(open) },
		Children: []core.Node{core.Dynamic(func(*core.Scope) core.Node {
			history := w.operationHistory.Get()
			if len(history) == 0 {
				return chrome.label(w.tr("No operations in this session", "本次会话暂无操作"), chrome.muted, 13)
			}
			rows := make([]core.Node, 0, len(history))
			for i := len(history) - 1; i >= 0; i-- {
				entry := history[i]
				color := chrome.text
				result := w.tr("Completed", "已完成")
				if entry.failed {
					color = chrome.danger
					result = w.tr("Failed", "失败")
				}
				title := entry.operation + " · " + filepath.Base(entry.repo) + " · " + result
				children := []core.Node{chrome.label(title, color, 13),
					chrome.label(entry.at.Format("2006-01-02 15:04:05")+"  "+entry.repo, chrome.muted, 11)}
				if entry.detail != "" {
					children = append(children, core.Text{Content: entry.detail, Selectable: core.SelectableOn,
						Style: core.Style{Color: chrome.muted, FontSize: chrome.uiSize(12)}})
				}
				rows = append(rows, core.View{Style: core.Style{Gap: 3, Padding: core.Symmetric(8, 4),
					Borders: core.Edges{Bottom: 1}, BorderColor: chrome.border}, Children: children})
			}
			return core.Scroll{Style: core.Style{MaxHeight: core.Pt(420)}, Children: rows}
		})},
		Footer: []core.Node{action(chrome, w.tr("Close", "关闭"), close)},
	})
}
