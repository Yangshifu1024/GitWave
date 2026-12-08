package settings

import (
	"context"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func renderNetworkSection(st *state.AppState, sig *settingsSignals, toast func(string), reportErr func(error)) {
	saveProxy := func() {
		if st.Ctx == nil {
			return
		}
		sig.errBanner.Set("")
		mode := domain.ProxyMode(sig.proxyMode.Peek())
		ps := domain.ProxySettings{Mode: mode}
		if mode == domain.ProxyModeManual {
			u := strings.TrimSpace(sig.proxyURL.Peek())
			if u != "" {
				ps.ManualURL = &u
			}
		} else if u := strings.TrimSpace(sig.proxyURL.Peek()); u != "" {
			ps.ManualURL = &u
		}
		if err := st.Ctx.SaveProxySettings(context.Background(), ps); err != nil {
			reportErr(err)
			return
		}
		sig.detectedProxy.Set(st.Ctx.DetectedSystemProxy())
		toast(st.Locale.T("settings.network.saved"))
	}

	modeCards := []struct {
		mode string
		key  string
		icon *ui.SVG
	}{
		{"system", "settings.network.modeSystem", icons.Globe},
		{"manual", "settings.network.modeManual", icons.Settings},
		{"off", "settings.network.modeOff", icons.Monitor},
	}

	ui.Column().Style(settingsCardStyle, s.Gap(14)).Children(func() {
		ui.Text(st.Locale.TR("settings.network.proxy")).Style(cardTitleStyle(st))

		// 3 large icon mode cards matching legacy settings.rs
		ui.Row().Style(s.Width(s.Fill), s.Gap(10)).Children(func() {
			for _, mc := range modeCards {
				item := mc
				ui.Column().Style(
					s.Grow(1),
					s.Height(74),
					s.Align(s.Center),
					s.Justify(s.Center),
					s.Gap(6),
					s.Radius(8),
					s.BorderWidth(1),
					s.Dynamic(func() s.Attr {
						if sig.proxyMode.Get() == item.mode {
							return s.Of(s.Background(s.Palette.Selection), s.BorderColor(s.Palette.Focus))
						}
						return s.Of(s.Background(s.Palette.Background), s.BorderColor(s.Palette.Border))
					}),
					s.Hover(s.Background(s.Palette.SurfaceHover)),
				).Children(func() {
					ui.Icon(item.icon).Style(
						s.Width(20),
						s.Height(20),
						s.Dynamic(func() s.Attr {
							if sig.proxyMode.Get() == item.mode {
								return s.TextColor(s.Palette.Accent)
							}
							return s.TextColor(s.Palette.TextMuted)
						}),
					)
					ui.Text(st.Locale.TR(item.key)).Style(
						bodyStyle(st),
						s.SingleLine(true),
						s.Dynamic(func() s.Attr {
							if sig.proxyMode.Get() == item.mode {
								return s.FontWeight(s.Semibold)
							}
							return s.Attr{}
						}),
					)
				}).OnClick(func() {
					prev := sig.proxyMode.Peek()
					sig.proxyMode.Set(item.mode)
					if prev != item.mode {
						if item.mode != "manual" || strings.TrimSpace(sig.proxyURL.Peek()) != "" {
							saveProxy()
						}
					}
				})
			}
		})

		// Mode description hint
		ui.Text(func() string {
			switch sig.proxyMode.Get() {
			case "manual":
				return st.Locale.R("settings.network.modeManualHint")
			case "off":
				return st.Locale.R("settings.network.modeOffHint")
			default:
				return st.Locale.R("settings.network.modeSystemHint")
			}
		}).Style(hintStyle(st))

		// System mode: read-only masked detected proxy status bar
		ui.Show(func() bool { return sig.proxyMode.Get() == "system" }, func() {
			ui.Row().Style(
				s.Width(s.Fill),
				s.Padding(8, 12),
				s.Gap(8),
				s.Align(s.Center),
				s.Radius(6),
				s.Background(s.Palette.Background),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Border),
			).Children(func() {
				ui.Icon(icons.Globe).Style(s.Width(14), s.Height(14), s.NoShrink(true), s.TextColor(s.Palette.TextMuted))
				ui.Text(func() string {
					detected := strings.TrimSpace(sig.detectedProxy.Get())
					if detected == "" {
						return st.Locale.R("settings.network.detectedNone")
					}
					return st.Locale.R("settings.network.detectedProxy", i18n.P("url", detected))
				}).Selectable().Style(monoMutedStyle(st), s.Grow(1))
			})
		})

		// Manual mode: expanded address field, loopback hint, and save button
		ui.Show(func() bool { return sig.proxyMode.Get() == "manual" }, func() {
			ui.Column().Style(s.Width(s.Fill), s.Gap(10)).Children(func() {
				ui.Column().Style(s.Width(s.Fill), s.Gap(6)).Children(func() {
					ui.Text(st.Locale.TR("settings.network.manualUrl")).Style(labelStyle(st))
					ui.TextInput(sig.proxyURL).
						Placeholder(st.Locale.TR("settings.network.manualUrlPlaceholder")).
						OnSubmit(saveProxy).
						Style(s.Width(s.Fill))
				})
				ui.Text(st.Locale.TR("settings.network.loopbackHint")).Style(hintStyle(st))
				ui.Row().Style(s.Justify(s.Start)).Children(func() {
					ui.PrimaryButton(st.Locale.TR("settings.saveProxy")).OnClick(saveProxy)
				})
			})
		})
	})
}
