package ai

import (
	"context"
	"fmt"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/infra/githubpr"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// PRDialog renders the Pull Request description & GitHub creation modal with auto-populated
// Base/Head target, Title+Body AI splitting, granular Copy buttons, and clickable published URL.
func PRDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	targetSlug := ui.NewSignal("")
	title := ui.NewSignal("")
	body := ui.NewSignal("")
	draft := ui.NewSignal(false)
	resultURL := ui.NewSignal("")

	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogPRDescription
	}, func(isOpen, _ bool) {
		open.Set(isOpen)
		if isOpen {
			ws := st.ActiveWorkspace.Peek()
			repo := st.ActiveRepo()
			if st.Ctx != nil && ws != nil && repo != nil {
				state.RunTask(st, "pr-target", func(ctx context.Context) (githubpr.PRTarget, error) {
					return st.Ctx.GetGitHubPRTarget(ctx, ws.ID, repo.ID)
				}, func(tgt githubpr.PRTarget, err error) {
					if err != nil {
						return
					}
					if tgt.BaseBranch != "" {
						st.PRBaseBranch.Set(tgt.BaseBranch)
					}
					if tgt.HeadBranch != "" {
						st.PRHeadBranch.Set(tgt.HeadBranch)
					}
					if tgt.Owner != "" && tgt.Repo != "" {
						targetSlug.Set(fmt.Sprintf("%s/%s", tgt.Owner, tgt.Repo))
					}
				})
			}
		}
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(640), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween), s.Width(s.Fill)).Children(func() {
			ui.Text(st.Locale.TR("commits.pr.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			ui.Show(func() bool { return targetSlug.Get() != "" }, func() {
				ui.Badge(targetSlug)
			})
		})

		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.Column().Style(s.Grow(1), s.Gap(4)).Children(func() {
				ui.Text(st.Locale.TR("commits.pr.base")).Style(kit.MutedSmall)
				ui.TextInput(st.PRBaseBranch).Placeholder("main")
			})
			ui.Column().Style(s.Grow(1), s.Gap(4)).Children(func() {
				ui.Text(st.Locale.TR("commits.pr.head")).Style(kit.MutedSmall)
				ui.TextInput(st.PRHeadBranch).Placeholder("feature/...")
			})
		})

		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("commits.pr.titleLabel")).Style(kit.MutedSmall)
			kit.GhostButton(icons.Copy, st.Locale.TR("commits.action.copyTitle"), func() {
				ui.Current().WriteClipboard(title.Peek())
				ui.Current().Toast(st.Locale.T("commits.pr.copied", i18n.P("label", st.Locale.T("commits.pr.titleLabel"))))
			})
		})
		ui.TextInput(title).Placeholder(st.Locale.TR("commits.pr.titlePlaceholder"))

		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("commits.pr.descriptionMarkdown")).Style(kit.MutedSmall)
			ui.Row().Style(s.Gap(4)).Children(func() {
				kit.GhostButton(icons.Copy, st.Locale.TR("commits.action.copyDescription"), func() {
					ui.Current().WriteClipboard(body.Peek())
					ui.Current().Toast(st.Locale.T("commits.pr.copied", i18n.P("label", st.Locale.T("commits.pr.descriptionLabel"))))
				})
				kit.GhostButton(icons.Copy, st.Locale.TR("commits.action.copyAll"), func() {
					all := strings.TrimSpace(title.Peek()) + "\n\n" + strings.TrimSpace(body.Peek())
					ui.Current().WriteClipboard(all)
					ui.Current().Toast(st.Locale.T("commits.pr.copied", i18n.P("label", st.Locale.T("commits.pr.allLabel"))))
				})
			})
		})
		ui.TextArea(body).Lines(6, 12).Style(s.Width(s.Fill))

		ui.Dynamic(func() {
			ui.Checkbox(draft, st.Locale.R("commits.pr.draft"))
		})

		ui.Show(func() bool { return resultURL.Get() != "" }, func() {
			ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Padding(6, 10), s.Radius(6), s.Background(s.Palette.Surface)).Children(func() {
				ui.Text(func() string {
					return st.Locale.R("commits.pr.urlLabel", i18n.P("url", resultURL.Get()))
				}).Style(kit.MonoSmall, s.TextColor(s.Palette.Accent), s.Grow(1), s.SingleLine(true))
				ui.Button(st.Locale.TR("common.open")).OnClick(func() {
					if st.Ctx != nil && st.Ctx.ExtTools != nil {
						_ = st.Ctx.ExtTools.OpenURL(resultURL.Peek())
					}
				})
			})
		})

		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.close")).OnClick(func() {
				st.CloseDialog()
			})
			ui.Button("").OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				if ws == nil || repo == nil {
					return
				}
				base := st.PRBaseBranch.Peek()
				head := st.PRHeadBranch.Peek()
				OpenPreview(st, "pr", func(ctx context.Context) (app.AIPreviewPayload, error) {
					return st.Ctx.BuildPRPreview(ctx, ws.ID, repo.ID, base, head)
				}, st.Locale.T("commits.pr.useGenerated"), func(text string) {
					parsedTitle, parsedBody := splitGeneratedPR(text)
					if parsedTitle != "" {
						title.Set(parsedTitle)
					}
					body.Set(parsedBody)
					st.OpenDialog(state.DialogPRDescription)
				})
			}).Children(func() {
				icons.Render(icons.Sparkles, 13)
				ui.Text(st.Locale.TR("commits.pr.draftWithAi")).Style(s.FontSize(12))
			})
			ui.PrimaryButton(st.Locale.TR("commits.pr.publish")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				if st.Ctx == nil || ws == nil || repo == nil {
					return
				}
				state.RunTask(st, "create-pr", func(ctx context.Context) (string, error) {
					return st.Ctx.CreateGitHubPR(ctx, ws.ID, repo.ID, st.PRBaseBranch.Peek(), st.PRHeadBranch.Peek(), title.Peek(), body.Peek(), draft.Peek(), true)
				}, func(url string, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					resultURL.Set(url)
					ui.Current().Toast(st.Locale.T("commits.pr.ready", i18n.P("url", url)))
				})
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogPRDescription {
			st.CloseDialog()
		}
	})
}

func splitGeneratedPR(raw string) (title, body string) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return "", ""
	}
	lines := strings.SplitN(trimmed, "\n", 2)
	first := strings.TrimSpace(lines[0])
	rest := ""
	if len(lines) > 1 {
		rest = strings.TrimSpace(lines[1])
	}
	for _, prefix := range []string{"# ", "## ", "Title:", "Title："} {
		if strings.HasPrefix(first, prefix) {
			first = strings.TrimSpace(strings.TrimPrefix(first, prefix))
			break
		}
	}
	return first, rest
}
