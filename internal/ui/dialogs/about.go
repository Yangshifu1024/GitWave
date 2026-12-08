package dialogs

import (
	"context"
	"sync"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/assets"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

const (
	aboutVersion   = "v2.0.0"
	aboutGitHubURL = "https://github.com/Yangshifu1024/GitWave"
)

var (
	aboutIconOnce sync.Once
	aboutIconBmp  *ui.Bitmap
)

func loadAboutIcon() *ui.Bitmap {
	aboutIconOnce.Do(func() {
		if bmp, err := ui.DecodeBitmap(assets.AppIconPNG); err == nil {
			aboutIconBmp = bmp
		}
	})
	return aboutIconBmp
}

// AboutDialog replicates the 1:1 legacy 480px centered About GitWave modal:
// 80×80 rounded app icon, GitWave + selectable version, localized slogan,
// and App Data / GitHub quick-launch buttons.
func AboutDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	opening := ui.NewSignal(false)
	errMsg := ui.NewSignal("")

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogAbout }, func(v, _ bool) {
		if v {
			errMsg.Set("")
			opening.Set(false)
		}
		open.Set(v)
	})

	runExternal := func(task func() error) {
		if opening.Peek() {
			return
		}
		opening.Set(true)
		errMsg.Set("")
		state.RunTask(st, "about-launch", func(_ context.Context) (struct{}, error) {
			return struct{}{}, task()
		}, func(_ struct{}, err error) {
			opening.Set(false)
			if err != nil {
				errMsg.Set(st.Locale.TranslateError(err))
			}
		})
	}

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(12), s.Radius(12))

		// Top heading with Close icon button
		ui.Row().Style(s.Width(s.Fill), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("about.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			kit.ToolbarIconButton(icons.Close, st.Locale.TR("common.close"), func() {
				st.CloseDialog()
			})
		})

		// Centered identity + actions matching crates/gitwave-ui/src/about.rs
		ui.Column().Style(s.Width(s.Fill), s.Padding(16, 0), s.Gap(12), s.Align(s.Center)).Children(func() {
			if bmp := loadAboutIcon(); bmp != nil {
				ui.Box().Role(ui.RoleImage).Label(st.Locale.TR("about.appIconAlt")).Style(
					s.Width(80),
					s.Height(80),
					s.Radius(12),
					s.Overflow(s.Clip),
				).Children(func() {
					ui.Image(bmp).Style(s.Width(80), s.Height(80))
				})
			} else {
				ui.Box().Style(s.Width(80), s.Height(80), s.Radius(12), s.Align(s.Center), s.Justify(s.Center), s.Background(s.Palette.Surface)).Children(func() {
					icons.Render(icons.Branch, 40)
				})
			}

			ui.Column().Style(s.Align(s.Center), s.Gap(2)).Children(func() {
				ui.Text("GitWave").Style(s.FontSize(18), s.FontWeight(s.Semibold))
				ui.Text(aboutVersion).Selectable().Style(s.FontSize(13), s.TextColor(s.Palette.TextMuted))
			})

			ui.Text(st.Locale.TR("about.slogan")).Style(
				s.MaxWidth(320),
				s.FontSize(13),
				s.TextColor(s.Palette.TextMuted),
				s.TextAlign(s.Center),
			)

			ui.Row().Style(s.Padding(8, 0, 0, 0), s.Gap(8), s.Align(s.Center), s.Justify(s.Center), s.Wrap(true)).Children(func() {
				ui.Button("").Disabled(opening).OnClick(func() {
					runExternal(func() error {
						dir, err := storage.StateDir()
						if err != nil {
							return err
						}
						if st.Ctx == nil || st.Ctx.ExtTools == nil {
							return nil
						}
						return st.Ctx.ExtTools.OpenInFileManager(dir)
					})
				}).Children(func() {
					icons.Render(icons.FolderOpen, 14)
					ui.Text(st.Locale.TR("about.appData")).Style(s.FontSize(12))
				})

				ui.Button(st.Locale.TR("about.github")).Disabled(opening).OnClick(func() {
					runExternal(func() error {
						if st.Ctx == nil || st.Ctx.ExtTools == nil {
							return nil
						}
						return st.Ctx.ExtTools.OpenURL(aboutGitHubURL)
					})
				})
			})

			ui.Show(func() bool { return errMsg.Get() != "" }, func() {
				ui.Text(errMsg).Style(s.FontSize(12), s.TextColor(s.Palette.Danger), s.TextAlign(s.Center))
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v {
			st.CloseDialog()
		}
	})
}

// ConfirmDialog renders a reusable AlertDialog for destructive and general confirmations.
func ConfirmDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogConfirm && st.Confirm.Get() != nil
	}, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dynamic(func() {
		req := st.Confirm.Get()
		if req == nil {
			return
		}
		btnLabel := req.ConfirmText
		if btnLabel == "" {
			btnLabel = st.Locale.R("common.confirm")
		}
		ui.AlertDialog(
			open,
			req.Title,
			req.Message,
			ui.AlertButton{Label: st.Locale.R("common.cancel"), OnClick: func() {
				st.Confirm.Set(nil)
				st.CloseDialog()
			}},
			ui.AlertButton{Label: btnLabel, Destructive: req.Destructive, OnClick: func() {
				fn := req.OnConfirm
				st.Confirm.Set(nil)
				st.CloseDialog()
				if fn != nil {
					fn()
				}
			}},
		)
	})
}
