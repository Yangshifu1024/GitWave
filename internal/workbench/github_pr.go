package workbench

import (
	"strings"

	"github.com/nsgo-dev/nsgo/core"
)

func (f *aiDraftForm) prFieldsLocked() bool {
	return f.busy() || f.reviewed.Get() || f.created.Get() != ""
}

func (w *workbench) loadPRTarget(form *aiDraftForm) {
	form.activity.Set(w.tr("Checking origin…", "正在检查远程仓库…"))
	ctx := w.repoCtx
	go func() {
		target, err := form.child.repo.PullRequestTarget(ctx)
		w.cx.Post(func() {
			if ctx.Err() != nil || w.aiDraft.Get() != form {
				return
			}
			form.activity.Set("")
			if err != nil {
				if form.target.preview {
					w.generateAIDraft(form, false)
					return
				}
				form.failure.Set(changesWriteError(err))
				return
			}
			form.remote.Set(target)
			form.base.Set(target.Base)
			form.title.Set(strings.ReplaceAll(target.Head, "-", " "))
			if form.target.preview {
				w.generateAIDraft(form, false)
			}
		})
	}()
}

func (w *workbench) pullRequestAction(chrome palette, form *aiDraftForm) core.Node {
	return core.Dynamic(func(*core.Scope) core.Node {
		if link := form.created.Get(); link != "" {
			return action(chrome, w.tr("Open pull request", "打开 Pull Request"), func() { w.cx.OpenURL(link, nil) })
		}
		if form.reviewed.Get() {
			return core.View{Style: core.Style{Direction: core.Row, Gap: 5}, Children: []core.Node{
				action(chrome, w.tr("Edit", "编辑"), func() { form.reviewed.Set(false) }),
				action(chrome, w.tr("Confirm and create", "确认创建"), func() { w.createPullRequest(form) }),
			}}
		}
		label := w.tr("Review pull request", "检查 Pull Request")
		button := toolbarAction(chrome, label, func() { form.reviewed.Set(true) }, chrome.label(label, chrome.accent, 12))
		button.Disabled = func() bool {
			return form.busy() || form.remote.Get().SHA == "" || strings.TrimSpace(form.title.Get()) == "" ||
				strings.TrimSpace(form.base.Get()) == "" || form.base.Get() == form.remote.Get().Head
		}
		return button
	})
}

func (w *workbench) createPullRequest(form *aiDraftForm) {
	if w.aiDraft.Get() != form || w.core != form.child || form.busy() || !form.reviewed.Get() {
		return
	}
	target, base, title, body := form.remote.Get(), form.base.Get(), form.title.Get(), form.body.Get()
	form.activity.Set(w.tr("Creating pull request…", "正在创建 Pull Request…"))
	form.failure.Set("")
	ctx := w.repoCtx
	go func() {
		link, err := form.child.repo.CreatePullRequest(ctx, target, base, title, body)
		w.cx.Post(func() {
			if ctx.Err() != nil || w.aiDraft.Get() != form {
				return
			}
			form.activity.Set("")
			form.reviewed.Set(false)
			if err != nil {
				form.failure.Set(changesWriteError(err))
				return
			}
			form.created.Set(link)
		})
	}()
}
