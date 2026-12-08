package ai

import (
	"context"
	"strings"
	"time"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/markdown"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// OpenPreview builds a scrubbed AI preview on a background task and opens DialogAIPreview.
// Nothing is ever sent to any AI provider until the user clicks Confirm & Send.
func OpenPreview(
	st *state.AppState,
	kind string,
	build func(context.Context) (app.AIPreviewPayload, error),
	applyTitle string,
	onApply func(responseText string),
) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	wsID, repoID := ws.ID, repo.ID
	state.RunTask(st, "ai-preview", build, func(payload app.AIPreviewPayload, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		sess := &state.AIPreviewSession{
			Payload:    payload,
			Workspace:  wsID,
			Repo:       repoID,
			UserDraft:  ui.NewSignal(payload.User),
			Response:   ui.NewSignal(""),
			Streaming:  ui.NewSignal(false),
			Done:       ui.NewSignal(false),
			SendError:  ui.NewSignal(""),
			ApplyTitle: applyTitle,
			OnApply:    onApply,
		}
		st.AIPreview.Set(sess)
		st.OpenDialog(state.DialogAIPreview)
	})
}

// ConfirmSend triggers the network request ONLY after explicit user confirmation in the preview modal.
func ConfirmSend(st *state.AppState, sess *state.AIPreviewSession) {
	if st == nil || st.Ctx == nil || sess == nil || sess.Streaming.Peek() {
		return
	}
	sess.SendError.Set("")
	sess.Response.Set("")
	sess.Done.Set(false)
	sess.Streaming.Set(true)
	edited := sess.UserDraft.Peek()

	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
		defer cancel()
		var acc strings.Builder
		res, err := st.Ctx.ConfirmAndSendPreview(ctx, sess.Workspace, sess.Repo, sess.Payload.PreviewID, &edited, func(delta string) {
			acc.WriteString(delta)
			snapshot := acc.String()
			st.Post(func() {
				sess.Response.Set(snapshot)
			})
		})
		st.Post(func() {
			sess.Streaming.Set(false)
			sess.Done.Set(true)
			if err != nil {
				sess.SendError.Set(st.Locale.TranslateError(err))
				return
			}
			if res.Content != "" && sess.Response.Peek() == "" {
				sess.Response.Set(res.Content)
			}
		})
	}()
}

// DiscardSession discards the preview token on the backend and closes the modal.
func DiscardSession(st *state.AppState) {
	if sess := st.AIPreview.Peek(); sess != nil && st.Ctx != nil {
		st.Ctx.DiscardPreview(sess.Payload.PreviewID)
	}
	st.AIPreview.Set(nil)
	if st.ActiveDialog.Peek() == state.DialogAIPreview {
		st.CloseDialog()
	}
}

// PreviewDialog renders the Preview-Before-Send modal whenever DialogAIPreview is active.
func PreviewDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogAIPreview && st.AIPreview.Get() != nil
	}, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(680), s.MaxHeight(620), s.Padding(16), s.Gap(10), s.Radius(12))
		panel.OnClick(func() {}) // retain dialog focus context

		ui.Dynamic(func() {
			sess := st.AIPreview.Get()
			if sess == nil {
				return
			}
			mdOpts := &markdown.Options{}
			counts := sess.Payload.Counts
			totalRedactions := counts.SecretLines + counts.Emails + counts.Phones

			ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
				ui.Text(st.Locale.TR("ai.preview.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
				ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
					ui.Badge(st.Locale.TR("ai.preview.redactedCount", i18n.P("count", totalRedactions)))
					if sess.Payload.PrivateKeyWarning {
						ui.Text(st.Locale.TR("ai.preview.privateKeyScrubbed")).Style(s.FontSize(11), s.TextColor(s.Palette.Warning))
					}
				})
			})

			ui.Text(st.Locale.TR("ai.preview.description")).Style(kit.MutedSmall)

			ui.Text(st.Locale.TR("ai.preview.editablePromptHint")).Style(kit.MutedSmall)
			ui.TextArea(sess.UserDraft).Lines(4, 7).Style(
				s.Font(theme.DefaultMonoFamily),
				s.FontSize(12),
				s.Width(s.Fill),
			)

			ui.Show(func() bool { return sess.SendError.Get() != "" }, func() {
				ui.Text(sess.SendError).Style(s.FontSize(12), s.TextColor(s.Palette.Danger))
			})

			ui.Show(func() bool { return sess.Response.Get() != "" || sess.Streaming.Get() }, func() {
				ui.Column().Style(s.Gap(4), s.Padding(10), s.Radius(8), s.Background(s.Palette.Surface), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.MaxHeight(220)).Children(func() {
					ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
						ui.Text(st.Locale.TR("ai.preview.responseTitle")).Style(s.FontSize(12), s.FontWeight(s.Medium))
						ui.Show(sess.Streaming, func() { ui.Spinner() })
					})
					ui.ScrollView().Style(s.Width(s.Fill), s.MaxHeight(180)).Children(func() {
						markdown.Stream(sess.Response, sess.Done, mdOpts)
					})
				})
			})

			ui.Row().Style(s.Gap(8), s.Justify(s.End), s.Align(s.Center)).Children(func() {
				ui.Button(st.Locale.TR("common.cancel")).OnClick(func() {
					DiscardSession(st)
				})
				ui.Button(st.Locale.TR("common.copy")).Disabled(func() bool { return sess.Response.Get() == "" }).OnClick(func() {
					ui.Current().WriteClipboard(sess.Response.Peek())
					ui.Current().Toast(st.Locale.T("common.copied"))
				})
				if sess.OnApply != nil {
					applyLabel := sess.ApplyTitle
					if applyLabel == "" {
						applyLabel = st.Locale.R("common.apply")
					}
					ui.Button(applyLabel).Disabled(func() bool { return strings.TrimSpace(sess.Response.Get()) == "" }).OnClick(func() {
						text := strings.TrimSpace(sess.Response.Peek())
						sess.OnApply(text)
						DiscardSession(st)
					})
				}
				ui.PrimaryButton(func() string {
					if sess.Streaming.Get() {
						return st.Locale.R("ai.preview.sending")
					}
					return st.Locale.R("ai.preview.send")
				}).Disabled(sess.Streaming).OnClick(func() {
					ConfirmSend(st, sess)
				})
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogAIPreview {
			DiscardSession(st)
		}
	})
}
