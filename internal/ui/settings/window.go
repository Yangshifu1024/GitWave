package settings

import (
	"context"
	"fmt"
	"runtime"
	"sync"
	"sync/atomic"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/infra/ssh"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

var (
	styleOptions = []string{"default", "glass", "liquid_glass"}
	modeOptions  = []string{"system", "light", "dark"}
	settingsKeys = []string{
		"settings.sections.general",
		"settings.sections.appearance",
		"settings.shortcuts.title",
		"menu.workspace.ai.label",
		"settings.sections.network",
		"settings.sections.ssh",
	}

	settingsWinMu sync.Mutex
	settingsWins  = make(map[*state.AppState]*mygo.Window)
)

type settingsPaneKey struct {
	tab    int
	locale string
}

type networkSettingsBundle struct {
	proxy         domain.ProxySettings
	detectedProxy string
}

type settingsSignals struct {
	langOpt         *ui.Signal[string]
	aiLangOpt       *ui.Signal[string]
	autoRefreshOn   *ui.Signal[bool]
	autoRefreshMins *ui.Signal[string]

	styleIdx *ui.Signal[int]
	modeIdx  *ui.Signal[int]
	sansFont *ui.Signal[string]
	sansSize *ui.Signal[string]
	monoFont *ui.Signal[string]
	monoSize *ui.Signal[string]

	aiSubTab      *ui.Signal[int]
	aiProv        *ui.Signal[string]
	aiModel       *ui.Signal[string]
	aiBaseURL     *ui.Signal[string]
	aiOffline     *ui.Signal[bool]
	aiAPIKey      *ui.Signal[string]
	aiKeyStatuses *ui.Signal[map[string]bool]
	aiSnapshot    *ui.Signal[*string]
	aiFailover    *ui.Signal[[]fallbackDraft]
	ollamaModels  *ui.Signal[[]string]
	ollamaProbed  *ui.Signal[bool]
	ollamaLoading *ui.Signal[bool]

	wsOffline   *ui.Signal[bool]
	tplCommit   *ui.Signal[string]
	tplConflict *ui.Signal[string]
	tplPR       *ui.Signal[string]
	tplHealth   *ui.Signal[string]

	proxyMode     *ui.Signal[string]
	proxyURL      *ui.Signal[string]
	detectedProxy *ui.Signal[string]

	sshKeys         *ui.Signal[[]ssh.SSHKeyInfo]
	sshAgentRunning *ui.Signal[bool]
	sshBusy         *ui.Signal[bool]
	sshForm         *ui.Signal[string] // "", "add", "test"
	sshAddPath      *ui.Signal[string]
	sshHost         *ui.Signal[string]
	sshUser         *ui.Signal[string]
	sshTestRes      *ui.Signal[*sshTestResult]
	sshErr          *ui.Signal[string]

	errBanner *ui.Signal[string]

	nextDraftID uint64
}

func newSettingsSignals(st *state.AppState) *settingsSignals {
	var wsOfflineInit bool
	var tplCommitInit, tplConflictInit, tplPRInit, tplHealthInit string
	if ws := st.ActiveWorkspace.Peek(); ws != nil {
		wsOfflineInit = ws.Settings.AIOffline
		if ws.Settings.PromptTemplates.Commit != nil {
			tplCommitInit = *ws.Settings.PromptTemplates.Commit
		}
		if ws.Settings.PromptTemplates.Conflict != nil {
			tplConflictInit = *ws.Settings.PromptTemplates.Conflict
		}
		if ws.Settings.PromptTemplates.PR != nil {
			tplPRInit = *ws.Settings.PromptTemplates.PR
		}
		if ws.Settings.PromptTemplates.Health != nil {
			tplHealthInit = *ws.Settings.PromptTemplates.Health
		}
	}

	autoRefreshOnInit := false
	autoRefreshMinsInit := "5"
	aiLangOptInit := "system"
	aiProvInit := "none"
	aiModelInit := ""
	aiBaseURLInit := ""
	aiOfflineInit := false
	var aiSnapshotInit *string
	var aiFailoverInit []fallbackDraft
	aiKeyStatusesInit := map[string]bool{}
	var nextDraftID uint64

	if st.Ctx != nil {
		bg := context.Background()
		if ar, err := st.Ctx.GetAutoRefreshConfig(bg); err == nil {
			autoRefreshOnInit = ar.Enabled
			mins := ar.IntervalSeconds / 60
			if mins < 1 {
				mins = 1
			}
			autoRefreshMinsInit = fmt.Sprintf("%d", mins)
		}
		if prefs, err := st.Ctx.GetDesktopPreferences(bg); err == nil && prefs.AILanguage != "" {
			aiLangOptInit = prefs.AILanguage
		}
		if loadedAI, err := st.Ctx.GetGlobalAISettings(bg); err == nil {
			aiSnapshotInit = loadedAI.Snapshot
			if loadedAI.Settings.Provider != nil && *loadedAI.Settings.Provider != "" {
				aiProvInit = *loadedAI.Settings.Provider
			}
			if loadedAI.Settings.Model != nil {
				aiModelInit = *loadedAI.Settings.Model
			}
			if loadedAI.Settings.BaseURL != nil {
				aiBaseURLInit = *loadedAI.Settings.BaseURL
			}
			aiOfflineInit = loadedAI.Settings.Offline
			if len(loadedAI.Settings.Failover) > 0 {
				aiFailoverInit = make([]fallbackDraft, 0, len(loadedAI.Settings.Failover))
				for _, fb := range loadedAI.Settings.Failover {
					nextDraftID++
					m := ""
					if fb.Model != nil {
						m = *fb.Model
					}
					u := ""
					if fb.BaseURL != nil {
						u = *fb.BaseURL
					}
					aiFailoverInit = append(aiFailoverInit, fallbackDraft{
						id:      nextDraftID,
						prov:    ui.NewSignal(fb.Provider),
						model:   ui.NewSignal(m),
						baseURL: ui.NewSignal(u),
					})
				}
			}
		}
		if keys, err := st.Ctx.GetProviderKeyStatuses(); err == nil && keys != nil {
			aiKeyStatusesInit = keys
		}
	}

	return &settingsSignals{
		langOpt:         ui.NewSignal(st.Locale.Locale.Peek()),
		aiLangOpt:       ui.NewSignal(aiLangOptInit),
		autoRefreshOn:   ui.NewSignal(autoRefreshOnInit),
		autoRefreshMins: ui.NewSignal(autoRefreshMinsInit),

		styleIdx: ui.NewSignal(materialIdx(st.Theme.Style.Peek())),
		modeIdx:  ui.NewSignal(themeModeIdx(st.Theme.Mode.Peek())),
		sansFont: ui.NewSignal(st.Theme.SansFont.Peek()),
		sansSize: ui.NewSignal(fmt.Sprintf("%.0f", st.Theme.UISize.Peek())),
		monoFont: ui.NewSignal(st.Theme.MonoFont.Peek()),
		monoSize: ui.NewSignal(fmt.Sprintf("%.0f", st.Theme.MonoSize.Peek())),

		aiSubTab:      ui.NewSignal(0),
		aiProv:        ui.NewSignal(aiProvInit),
		aiModel:       ui.NewSignal(aiModelInit),
		aiBaseURL:     ui.NewSignal(aiBaseURLInit),
		aiOffline:     ui.NewSignal(aiOfflineInit),
		aiAPIKey:      ui.NewSignal(""),
		aiKeyStatuses: ui.NewSignalFunc(aiKeyStatusesInit, nil),
		aiSnapshot:    ui.NewSignal(aiSnapshotInit),
		aiFailover:    ui.NewSignalFunc(aiFailoverInit, nil),
		ollamaModels:  ui.NewSignalFunc([]string(nil), nil),
		ollamaProbed:  ui.NewSignal(false),
		ollamaLoading: ui.NewSignal(false),

		wsOffline:   ui.NewSignal(wsOfflineInit),
		tplCommit:   ui.NewSignal(tplCommitInit),
		tplConflict: ui.NewSignal(tplConflictInit),
		tplPR:       ui.NewSignal(tplPRInit),
		tplHealth:   ui.NewSignal(tplHealthInit),

		proxyMode:     ui.NewSignal("system"),
		proxyURL:      ui.NewSignal(""),
		detectedProxy: ui.NewSignal(""),

		sshKeys:         ui.NewSignalFunc([]ssh.SSHKeyInfo(nil), nil),
		sshAgentRunning: ui.NewSignal(true),
		sshBusy:         ui.NewSignal(false),
		sshForm:         ui.NewSignal(""),
		sshAddPath:      ui.NewSignal(""),
		sshHost:         ui.NewSignal("github.com"),
		sshUser:         ui.NewSignal("git"),
		sshTestRes:      ui.NewSignal[*sshTestResult](nil),
		sshErr:          ui.NewSignal(""),

		errBanner:   ui.NewSignal(""),
		nextDraftID: nextDraftID,
	}
}

// CloseSettingsWindow closes the active child Settings window for st, if any.
func CloseSettingsWindow(st *state.AppState) {
	if st == nil {
		return
	}
	settingsWinMu.Lock()
	existing := settingsWins[st]
	delete(settingsWins, st)
	settingsWinMu.Unlock()
	if existing != nil && !existing.IsDestroyed() {
		existing.Close()
	}
}

// OpenSettingsTab opens or focuses the native Settings window on one of the 6 sections (0=General .. 5=SSH).
func OpenSettingsTab(st *state.AppState, tab int) {
	if st == nil {
		return
	}
	if tab < 0 || tab >= len(settingsKeys) {
		tab = 0
	}
	st.SettingsTab.Set(tab)

	parent := st.Window()
	if parent == nil {
		return
	}

	settingsWinMu.Lock()
	existing := settingsWins[st]
	if existing != nil && existing.IsDestroyed() {
		delete(settingsWins, st)
		existing = nil
	}
	settingsWinMu.Unlock()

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
		Title:                st.Locale.T("settings.title"),
		Width:                840,
		Height:               620,
		MinWidth:             720,
		MinHeight:            520,
		Parent:               parent,
		DisableMaximize:      true,
		DisableFullScreen:    true,
		StateKey:             "settings",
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
				win.SetTitle(st.Locale.R("settings.title"))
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
			viewWithLifecycle(st, func() {
				win.Close()
			}, &winClosed)()
		}),
	})

	settingsWinMu.Lock()
	settingsWins[st] = win
	settingsWinMu.Unlock()

	win.OnClosed(func() {
		winClosed.Store(true)
		settingsWinMu.Lock()
		if settingsWins[st] == win {
			delete(settingsWins, st)
		}
		settingsWinMu.Unlock()
	})
}

// View renders the Settings layout (left sidebar rail + right scrollable section pane)
// suitable for both the native Settings window and headless ui.Tester specs.
func View(st *state.AppState, onClose func()) func() {
	return viewWithLifecycle(st, onClose, nil)
}

func viewWithLifecycle(st *state.AppState, onClose func(), winClosed *atomic.Bool) func() {
	return func() {
		winCtx := ui.Current()
		var tb ui.Reader[ui.TitleBar]
		if winCtx != nil {
			tb = winCtx.TitleBar()
		}
		toast := func(msg string) {
			if winCtx != nil && msg != "" {
				winCtx.Toast(msg)
			}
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

		sig := newSettingsSignals(st)
		reportErr := func(err error) {
			if err == nil {
				return
			}
			sig.errBanner.Set(st.Locale.TranslateError(err))
			st.ShowError(err)
		}

		if st.Ctx != nil {
			state.RunTask(st, "settings-load-network", func(ctx context.Context) (networkSettingsBundle, error) {
				ps, _ := st.Ctx.LoadProxySettings(ctx)
				return networkSettingsBundle{
					proxy:         ps,
					detectedProxy: st.Ctx.DetectedSystemProxy(),
				}, nil
			}, func(b networkSettingsBundle, _ error) {
				postUI(func() {
					if b.proxy.Mode != "" {
						sig.proxyMode.Set(string(b.proxy.Mode))
					}
					if b.proxy.ManualURL != nil {
						sig.proxyURL.Set(*b.proxy.ManualURL)
					}
					sig.detectedProxy.Set(b.detectedProxy)
				})
			})

			state.RunTask(st, "settings-load-ssh", func(ctx context.Context) (ssh.KeyListStatus, error) {
				return st.Ctx.ListSSHKeysWithStatus(ctx)
			}, func(status ssh.KeyListStatus, err error) {
				if err != nil {
					return
				}
				postUI(func() {
					sig.sshAgentRunning.Set(status.AgentRunning)
					sig.sshKeys.Set(status.Keys)
				})
			})
		}

		// Immediate persistence watchers for General & Appearance controls.
		ui.Watch(func() int { return sig.styleIdx.Get() }, func(idx, prev int) {
			if idx == prev || idx < 0 || idx >= len(styleOptions) {
				return
			}
			parsedStyle := theme.ParseStyle(styleOptions[idx])
			st.Theme.Style.Set(parsedStyle)
			if st.Ctx != nil {
				_ = st.Ctx.SavePreference(context.Background(), app.StyleKey, string(parsedStyle))
			}
		})
		ui.Watch(func() int { return sig.modeIdx.Get() }, func(idx, prev int) {
			if idx == prev || idx < 0 || idx >= len(modeOptions) {
				return
			}
			parsedMode := theme.ParseMode(modeOptions[idx])
			st.Theme.Mode.Set(parsedMode)
			if st.Ctx != nil {
				_ = st.Ctx.SavePreference(context.Background(), domain.AppearanceKey, string(parsedMode))
			}
		})
		ui.Watch(func() string { return st.Locale.Locale.Get() }, func(loc, _ string) {
			if loc != "" && sig.langOpt.Peek() != loc {
				sig.langOpt.Set(loc)
			}
		})
		ui.Watch(func() string { return sig.langOpt.Get() }, func(lang, prev string) {
			if lang == "" || prev == "" || lang == prev || lang == st.Locale.Locale.Peek() {
				return
			}
			st.Locale.SetLocale(lang)
			st.Locale.ApplyToApp()
			if st.Ctx != nil {
				_ = st.Ctx.SavePreference(context.Background(), domain.LanguageKey, lang)
			}
		})
		ui.Watch(func() string { return sig.aiLangOpt.Get() }, func(lang, prev string) {
			if lang == "" || prev == "" || lang == prev || st.Ctx == nil {
				return
			}
			val := lang
			if lang == "system" {
				val = ""
			}
			_ = st.Ctx.SavePreference(context.Background(), domain.ReplyLanguageKey, val)
		})
		// Keep workspace AI form signals synced if user switches workspaces while Settings stays open.
		ui.Watch(func() string {
			if ws := st.ActiveWorkspace.Get(); ws != nil {
				return ws.ID
			}
			return ""
		}, func(nextID, prevID string) {
			if nextID == prevID {
				return
			}
			ws := st.ActiveWorkspace.Peek()
			if ws == nil {
				sig.wsOffline.Set(false)
				sig.tplCommit.Set("")
				sig.tplConflict.Set("")
				sig.tplPR.Set("")
				sig.tplHealth.Set("")
				return
			}
			sig.wsOffline.Set(ws.Settings.AIOffline)
			if ws.Settings.PromptTemplates.Commit != nil {
				sig.tplCommit.Set(*ws.Settings.PromptTemplates.Commit)
			} else {
				sig.tplCommit.Set("")
			}
			if ws.Settings.PromptTemplates.Conflict != nil {
				sig.tplConflict.Set(*ws.Settings.PromptTemplates.Conflict)
			} else {
				sig.tplConflict.Set("")
			}
			if ws.Settings.PromptTemplates.PR != nil {
				sig.tplPR.Set(*ws.Settings.PromptTemplates.PR)
			} else {
				sig.tplPR.Set("")
			}
			if ws.Settings.PromptTemplates.Health != nil {
				sig.tplHealth.Set(*ws.Settings.PromptTemplates.Health)
			} else {
				sig.tplHealth.Set("")
			}
		})

		ui.Shortcut(0, ui.KeyEscape, func() {
			if st.SettingsTab.Peek() == 5 && sig.sshForm.Peek() != "" && !sig.sshBusy.Peek() {
				sig.sshForm.Set("")
				sig.sshErr.Set("")
				return
			}
			if onClose != nil {
				onClose()
			}
		})

		ui.Row().Style(kit.FillAll, s.Gap(0)).Children(func() {
			navIcons := []*ui.SVG{
				icons.Settings,
				icons.Palette,
				icons.Keyboard,
				icons.Sparkles,
				icons.Globe,
				icons.Key,
			}

			// Left Navigation Sidebar (supports macOS traffic lights / drag handle; no bottom Close button).
			sidebar := ui.Column().Style(
				s.Width(196),
				s.Height(s.Fill),
				s.NoShrink(true),
				s.Gap(0),
				kit.BorderRight,
			)
			kit.ApplyGlassChrome(sidebar, st.Theme, "sidebar", 0.35)
			sidebar.Children(func() {
				// Top window drag area & platform safe clearance
				ui.Row().DragWindow().Style(s.Width(s.Fill), s.Align(s.Center), s.Dynamic(func() s.Attr {
					var b ui.TitleBar
					if tb != nil {
						b = tb.Get()
					}
					h := float32(38)
					if b.Bottom > 0 && h < b.Bottom+6 {
						h = b.Bottom + 6
					}
					return s.Of(s.Height(h), s.Padding(0, 14))
				})).Children(func() {
					ui.Show(func() bool {
						if tb == nil {
							return true
						}
						return tb.Get().Left == 0
					}, func() {
						ui.Text(st.Locale.TR("settings.title")).Style(
							cardTitleStyle(st),
							s.SingleLine(true),
						)
					})
				})

				ui.Column().Style(s.Width(s.Fill), s.Grow(1), s.Padding(6, 10, 14, 10), s.Gap(4)).Children(func() {
					for idx, key := range settingsKeys {
						i := idx
						k := key
						svgIcon := navIcons[i]
						ui.Row().Style(
							s.Width(s.Fill),
							s.Height(34),
							s.Padding(0, 10),
							s.Gap(8),
							s.Radius(6),
							s.Align(s.Center),
							s.Dynamic(func() s.Attr {
								if st.SettingsTab.Get() == i {
									return s.Of(s.Background(s.Palette.Selection), s.BorderWidth(1), s.BorderColor(s.Palette.Focus))
								}
								return s.Attr{}
							}),
							s.Hover(s.Background(s.Palette.SurfaceHover)),
						).Children(func() {
							icons.Render(svgIcon, 14)
							ui.Text(st.Locale.TR(k)).Style(
								navTextStyle(st),
								s.SingleLine(true),
								s.Dynamic(func() s.Attr {
									if st.SettingsTab.Get() == i {
										return s.FontWeight(s.Semibold)
									}
									return s.Attr{}
								}),
							)
						}).OnClick(func() {
							prev := st.SettingsTab.Peek()
							if prev == 5 && i != 5 {
								sig.sshForm.Set("")
								sig.sshErr.Set("")
							}
							sig.errBanner.Set("")
							st.SettingsTab.Set(i)
						})
					}
				})
			})

			// Right Content Area
			ui.Column().Style(s.Grow(1), s.MinWidth(0), s.Height(s.Fill), s.Gap(0), s.Background(s.Palette.Background)).Children(func() {
				// Top header + draggable region (respects right-side native window controls on Windows/Linux)
				ui.Row().DragWindow().Style(
					s.Width(s.Fill),
					s.Align(s.Center),
					s.Justify(s.SpaceBetween),
					s.Dynamic(func() s.Attr {
						var b ui.TitleBar
						if tb != nil {
							b = tb.Get()
						}
						h := float32(48)
						if b.Bottom > 0 && h < b.Bottom+12 {
							h = b.Bottom + 12
						}
						rightPad := float32(24)
						if b.Right > 0 && rightPad < b.Right+16 {
							rightPad = b.Right + 16
						}
						return s.Of(s.Height(h), s.Padding(6, rightPad, 4, 24))
					}),
				).Children(func() {
					ui.Text(func() string {
						tab := st.SettingsTab.Get()
						if tab >= 0 && tab < len(settingsKeys) {
							return st.Locale.R(settingsKeys[tab])
						}
						return st.Locale.R("settings.title")
					}).Style(sectionTitleStyle(st), s.SingleLine(true))
				})

				ui.ScrollView().Style(s.Grow(1), s.Width(s.Fill)).Children(func() {
					ui.Column().Style(s.Width(s.Fill), s.Padding(8, 24, 24, 24), s.Gap(12)).Children(func() {
						ui.Show(func() bool { return sig.errBanner.Get() != "" }, func() {
							ui.Row().Style(
								s.Width(s.Fill),
								s.Padding(10, 12),
								s.Gap(10),
								s.Align(s.Center),
								s.Radius(8),
								s.Background(s.Palette.Danger.Alpha(0.12)),
								s.BorderWidth(1),
								s.BorderColor(s.Palette.Danger.Alpha(0.35)),
							).Children(func() {
								ui.Text(sig.errBanner).Selectable().Style(bodyStyle(st), s.TextColor(s.Palette.Danger), s.Grow(1))
								ui.Button(st.Locale.TR("common.close")).OnClick(func() {
									sig.errBanner.Set("")
								})
							})
						})

						ui.DynamicOn(func() settingsPaneKey {
							return settingsPaneKey{
								tab:    st.SettingsTab.Get(),
								locale: st.Locale.Locale.Get(),
							}
						}, func(pk settingsPaneKey) {
							switch pk.tab {
							case 0:
								renderGeneralSection(st, sig, toast, reportErr)
							case 1:
								renderAppearanceSection(st, sig, toast)
							case 2:
								renderShortcutsSection(st, toast)
							case 3:
								renderAISection(st, sig, toast, reportErr)
							case 4:
								renderNetworkSection(st, sig, toast, reportErr)
							case 5:
								renderSSHSection(st, sig)
							}
						})
					})
				})
			})
		})
	}
}

func materialIdx(stStyle theme.Style) int {
	switch stStyle {
	case theme.StyleGlass:
		return 1
	case theme.StyleLiquidGlass:
		return 2
	default:
		return 0
	}
}

func themeModeIdx(m theme.Mode) int {
	switch m {
	case theme.ModeLight:
		return 1
	case theme.ModeDark:
		return 2
	default:
		return 0
	}
}

func clampFontSize(v, minV float32) float32 {
	if v < minV {
		return minV
	}
	return v
}

func uiBaseSize(st *state.AppState) float32 {
	if st == nil || st.Theme == nil {
		return 13
	}
	v := st.Theme.UISize.Get()
	if v <= 0 {
		return 13
	}
	return v
}

func monoBaseSize(st *state.AppState) float32 {
	if st == nil || st.Theme == nil {
		return 12
	}
	v := st.Theme.MonoSize.Get()
	if v <= 0 {
		return 12
	}
	return v
}

func navTextStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.FontSize(clampFontSize(uiBaseSize(st)-1, 11))
	})
}

func bodyStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.Of(s.FontSize(uiBaseSize(st)), s.TextColor(s.Palette.Text))
	})
}

func labelStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.Of(s.FontSize(uiBaseSize(st)), s.FontWeight(s.Medium), s.TextColor(s.Palette.Text))
	})
}

func hintStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.Of(s.FontSize(clampFontSize(uiBaseSize(st)-1, 11)), s.TextColor(s.Palette.TextMuted))
	})
}

func cardTitleStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.Of(s.FontSize(uiBaseSize(st)+1), s.FontWeight(s.Semibold), s.TextColor(s.Palette.Text))
	})
}

func sectionTitleStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.Of(s.FontSize(uiBaseSize(st)+5), s.FontWeight(s.Semibold), s.TextColor(s.Palette.Text))
	})
}

func monoBodyStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.Of(s.Font(theme.DefaultMonoFamily), s.FontSize(monoBaseSize(st)))
	})
}

func monoMutedStyle(st *state.AppState) s.Attr {
	return s.Dynamic(func() s.Attr {
		return s.Of(s.Font(theme.DefaultMonoFamily), s.FontSize(clampFontSize(monoBaseSize(st)-1, 10)), s.TextColor(s.Palette.TextMuted))
	})
}

var settingsCardStyle = s.Of(
	s.Width(s.Fill),
	s.Padding(16),
	s.Gap(12),
	s.Radius(8),
	s.Background(s.Palette.Surface),
	s.BorderWidth(1),
	s.BorderColor(s.Palette.Border),
)
