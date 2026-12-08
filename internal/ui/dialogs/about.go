package dialogs

import (
	"context"
	"runtime"
	"sync"
	"sync/atomic"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/assets"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
	"github.com/Yangshifu1024/GitWave/internal/version"
)

const aboutGitHubURL = "https://github.com/Yangshifu1024/GitWave"

var (
	aboutIconOnce sync.Once
	aboutIconBmp  *ui.Bitmap

	aboutWinMu sync.Mutex
	aboutWins  = make(map[*state.AppState]*mygo.Window)
)

func loadAboutIcon() *ui.Bitmap {
	aboutIconOnce.Do(func() {
		if bmp, err := ui.DecodeBitmap(assets.AppIconPNG); err == nil {
			aboutIconBmp = bmp
		}
	})
	return aboutIconBmp
}

// CloseAboutWindow closes the active child About window for st, if any.
func CloseAboutWindow(st *state.AppState) {
	if st == nil {
		return
	}
	aboutWinMu.Lock()
	existing := aboutWins[st]
	delete(aboutWins, st)
	aboutWinMu.Unlock()
	if existing != nil && !existing.IsDestroyed() {
		existing.Close()
	}
}

// OpenAboutWindow opens or focuses the native About GitWave child window.
func OpenAboutWindow(st *state.AppState) {
	if st == nil {
		return
	}
	parent := st.Window()
	if parent == nil {
		return
	}

	aboutWinMu.Lock()
	existing := aboutWins[st]
	if existing != nil && existing.IsDestroyed() {
		delete(aboutWins, st)
		existing = nil
	}
	aboutWinMu.Unlock()

	if existing != nil {
		if existing.IsMinimized() {
			existing.Restore()
		}
		existing.Show()
		existing.Focus()
		return
	}

	var win *mygo.Window
	var winClosed atomic.Bool
	win = mygo.NewWindow(mygo.WindowOptions{
		Title:                st.Locale.T("about.title"),
		Width:                440,
		Height:               320,
		Parent:               parent,
		DisableResize:        true,
		DisableMinimize:      true,
		DisableMaximize:      true,
		DisableFullScreen:    true,
		TitleBarStyle:        mygo.TitleBarHiddenInset,
		TitleBarHeight:       38,
		TrafficLightPosition: &mygo.Point{X: 13, Y: 13},
		Vibrancy:             theme.VibrancyFor(st.Theme.Style.Peek(), runtime.GOOS),
		VibrancyTint:         theme.VibrancyTintFor(st.Theme.Style.Peek()),
		Content: ui.View(func() {
			c := ui.Current()
			// Never call st.BindUI(c, win) here so we do not overwrite the main window handle.
			ui.Effect(func() {
				st.Theme.ApplyToWindow(c, win)
				win.SetTitle(st.Locale.R("about.title"))
			})
			vibrant := c.Vibrancy()
			c.Root().Style(s.Dynamic(func() s.Attr {
				if vibrant.Get() {
					return s.Background(s.Transparent)
				}
				return s.Background(s.Palette.Background)
			}))
			if ks, err := ui.ParseKeyShortcut("CmdOrCtrl+W"); err == nil && !ks.IsZero() {
				ui.Shortcut(ks.Mods, ks.Key, func() {
					win.Close()
				})
			}
			aboutViewWithLifecycle(st, func() {
				win.Close()
			}, &winClosed)()
		}),
	})

	aboutWinMu.Lock()
	aboutWins[st] = win
	aboutWinMu.Unlock()

	win.OnClosed(func() {
		winClosed.Store(true)
		aboutWinMu.Lock()
		if aboutWins[st] == win {
			delete(aboutWins, st)
		}
		aboutWinMu.Unlock()
	})
}

// AboutView renders the About GitWave window body (native titlebar drag clearance + centered
// app identity and quick actions) suitable for both the native child window and headless tests.
func AboutView(st *state.AppState, onClose func()) func() {
	return aboutViewWithLifecycle(st, onClose, nil)
}

func aboutViewWithLifecycle(st *state.AppState, onClose func(), winClosed *atomic.Bool) func() {
	return func() {
		winCtx := ui.Current()
		var tb ui.Reader[ui.TitleBar]
		if winCtx != nil {
			tb = winCtx.TitleBar()
		}
		postUI := func(fn func()) {
			if fn == nil {
				return
			}
			if winClosed != nil && winClosed.Load() {
				return
			}
			wrapped := func() {
				if winClosed != nil && winClosed.Load() {
					return
				}
				fn()
			}
			if winCtx != nil {
				winCtx.Post(wrapped)
				return
			}
			st.Post(wrapped)
		}

		opening := ui.NewSignal(false)
		errMsg := ui.NewSignal("")

		runExternal := func(task func() error) {
			if opening.Peek() {
				return
			}
			opening.Set(true)
			errMsg.Set("")
			state.RunTask(st, "about-launch", func(_ context.Context) (struct{}, error) {
				return struct{}{}, task()
			}, func(_ struct{}, err error) {
				postUI(func() {
					opening.Set(false)
					if err != nil {
						errMsg.Set(st.Locale.TranslateError(err))
					}
				})
			})
		}

		ui.Shortcut(0, ui.KeyEscape, func() {
			if onClose != nil {
				onClose()
			}
		})

		col := ui.Column().Style(kit.FillAll, s.Gap(0))
		kit.ApplyGlassChrome(col, st.Theme, "title", 0.35)
		col.Children(func() {
			// Top draggable titlebar region respecting native OS window controls.
			ui.Row().DragWindow().Style(
				s.Width(s.Fill),
				s.Align(s.Center),
				s.Justify(s.Center),
				s.Dynamic(func() s.Attr {
					var b ui.TitleBar
					if tb != nil {
						b = tb.Get()
					}
					h := float32(38)
					if b.Bottom > 0 && h < b.Bottom+6 {
						h = b.Bottom + 6
					}
					pad := float32(16)
					if b.Left+12 > pad {
						pad = b.Left + 12
					}
					if b.Right+12 > pad {
						pad = b.Right + 12
					}
					return s.Of(s.Height(h), s.Padding(0, pad))
				}),
			).Children(func() {
				ui.Text(st.Locale.TR("about.title")).Style(
					s.FontSize(13),
					s.FontWeight(s.Semibold),
					s.SingleLine(true),
				)
			})

			// Centered identity + actions matching crates/gitwave-ui/src/about.rs
			ui.Column().Style(
				s.Grow(1),
				s.Width(s.Fill),
				s.Padding(8, 24, 24, 24),
				s.Gap(12),
				s.Align(s.Center),
				s.Justify(s.Center),
			).Children(func() {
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
					ui.Text(version.Display()).Selectable().Style(s.FontSize(13), s.TextColor(s.Palette.TextMuted))
				})

				ui.Column().Style(s.Align(s.Center), s.Gap(2)).Children(func() {
					ui.Text(st.Locale.TR("about.commit", i18n.P("hash", version.CommitDisplay()))).Selectable().Style(
						s.FontSize(12),
						s.TextColor(s.Palette.TextMuted),
						s.TextAlign(s.Center),
					)
					ui.Text(st.Locale.TR("about.buildTime", i18n.P("time", version.BuildTimeDisplay()))).Selectable().Style(
						s.FontSize(12),
						s.TextColor(s.Palette.TextMuted),
						s.TextAlign(s.Center),
					)
				})

				ui.Row().Style(s.Padding(8, 0, 0, 0), s.Gap(8), s.Align(s.Center), s.Justify(s.Center), s.Wrap(true)).Children(func() {
					ui.Button("").Disabled(opening).OnClick(func() {
						runExternal(func() error {
							if st.Ctx == nil || st.Ctx.ExtTools == nil {
								return nil
							}
							dir, err := st.Ctx.DataDir()
							if err != nil {
								return err
							}
							return st.Ctx.ExtTools.OpenInFileManager(dir)
						})
					}).Children(func() {
						icons.Render(icons.FolderOpen, 14)
						ui.Text(st.Locale.TR("about.appData")).Style(s.FontSize(12))
					})

					ui.Button("").Disabled(opening).OnClick(func() {
						runExternal(func() error {
							if st.Ctx == nil || st.Ctx.ExtTools == nil {
								return nil
							}
							return st.Ctx.ExtTools.OpenURL(aboutGitHubURL)
						})
					}).Children(func() {
						icons.Render(icons.GitHub, 14)
						ui.Text(st.Locale.TR("about.github")).Style(s.FontSize(12))
					})
				})

				ui.Show(func() bool { return errMsg.Get() != "" }, func() {
					ui.Text(errMsg).Style(s.FontSize(12), s.TextColor(s.Palette.Danger), s.TextAlign(s.Center))
				})
			})
		})
	}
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
