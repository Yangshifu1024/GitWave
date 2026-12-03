package workbench

import (
	"context"
	"fmt"

	"gitwave.work/internal/ai"

	"github.com/nsgo-dev/nsgo/base"
	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/ui"
)

type aiPreviewRequest struct {
	preview ai.PromptPreview
	answer  chan bool
}

func (w *workbench) reviewAIPrompt(ctx context.Context, preview ai.PromptPreview) error {
	request := &aiPreviewRequest{preview: preview, answer: make(chan bool, 1)}
	w.cx.Post(func() {
		if ctx.Err() == nil {
			w.answerAIPreview(false)
			w.aiPreview.Set(request)
		}
	})
	select {
	case send := <-request.answer:
		if send {
			return ctx.Err()
		}
		return context.Canceled
	case <-ctx.Done():
		w.cx.Post(func() {
			if w.aiPreview.Get() == request {
				w.aiPreview.Set(nil)
			}
		})
		return ctx.Err()
	}
}

func (w *workbench) answerAIPreview(send bool) {
	if request := w.aiPreview.Get(); request != nil {
		w.aiPreview.Set(nil)
		request.answer <- send
	}
}

func (w *workbench) aiPreviewDialog(chrome palette) core.Node {
	return core.Show{When: func() bool { return w.aiPreview.Get() != nil }, Then: func(*core.Scope) core.Node {
		request := w.aiPreview.Get()
		p := request.preview
		return fadeDialog(ui.Dialog{
			Title: w.tr("Review AI request", "预览 AI 请求"),
			Description: fmt.Sprintf(w.tr("Masked %d credential lines, %d emails and %d phone numbers.", "已遮盖 %d 行凭证、%d 个邮箱和 %d 个电话号码。"),
				p.Credentials, p.Emails, p.Phones),
			Style: core.Style{Width: core.Pt(700)},
			Open:  func() bool { return w.aiPreview.Get() == request },
			OnOpenChange: func(open bool, _ base.Reason) {
				if !open && w.aiPreview.Get() == request {
					w.answerAIPreview(false)
				}
			},
			Children: []core.Node{core.Scroll{Style: core.Style{MaxHeight: core.Pt(380)}, Children: []core.Node{
				core.Text{Content: w.tr("System", "系统提示") + "\n\n" + p.System + "\n\n" + w.tr("User", "用户内容") + "\n\n" + p.User,
					Selectable: core.SelectableOn, Style: core.Style{FontFamily: chrome.fonts.code, FontSize: chrome.codeSize(12)}},
			}}},
			Footer: []core.Node{
				action(chrome, w.tr("Cancel", "取消"), func() { w.answerAIPreview(false) }),
				action(chrome, w.tr("Send and generate", "发送并生成"), func() { w.answerAIPreview(true) }),
			},
		})
	}}
}
