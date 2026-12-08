package settings

import (
	"context"
	"fmt"
	"strings"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/infra/ssh"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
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
)

type settingsPaneKey struct {
	tab    int
	locale string
}

type settingsBundle struct {
	ar    app.AutoRefreshConfig
	ai    app.LoadedGlobalAISettings
	keys  map[string]bool
	proxy domain.ProxySettings
	ssh   []ssh.SSHKeyInfo
	prefs app.DesktopPreferences
}

// OpenSettingsTab opens Settings scrolled to one of the 6 sections (0=General .. 5=SSH).
func OpenSettingsTab(st *state.AppState, tab int) {
	if tab < 0 || tab >= len(settingsKeys) {
		tab = 0
	}
	st.SettingsTab.Set(tab)
	st.OpenDialog(state.DialogSettings)
}

// Dialog renders the 800px legacy-layout Settings modal with a 176px left navigation rail,
// 6 sections (General, Appearance, Shortcuts, AI [Provider/Fallback/Workspace], Network, SSH),
// and immediate preference persistence.
func Dialog(st *state.AppState) {
	open := ui.NewSignal(false)
	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogSettings
	}, func(v, _ bool) {
		open.Set(v)
	})

	langOpt := ui.NewSignal(st.Locale.Locale.Peek())
	aiLangOpt := ui.NewSignal("system")
	autoRefreshOn := ui.NewSignal(false)
	autoRefreshMins := ui.NewSignal("5")

	styleIdx := ui.NewSignal(0)
	modeIdx := ui.NewSignal(0)
	sansFont := ui.NewSignal(st.Theme.SansFont.Peek())
	sansSize := ui.NewSignal(fmt.Sprintf("%.0f", st.Theme.UISize.Peek()))
	monoFont := ui.NewSignal(st.Theme.MonoFont.Peek())
	monoSize := ui.NewSignal(fmt.Sprintf("%.0f", st.Theme.MonoSize.Peek()))

	aiSubTab := ui.NewSignal(0) // 0=Provider, 1=Fallback, 2=Workspace Templates
	aiProv := ui.NewSignal("openai")
	aiModel := ui.NewSignal("gpt-4o-mini")
	aiBaseURL := ui.NewSignal("")
	aiOffline := ui.NewSignal(false)
	aiAPIKey := ui.NewSignal("")
	aiKeyStatuses := ui.NewSignalFunc(map[string]bool{}, nil)
	aiSnapshot := ui.NewSignal[*string](nil)
	aiFailover := ui.NewSignalFunc([]domain.AIProviderConfig(nil), nil)
	ollamaModels := ui.NewSignalFunc([]string(nil), nil)
	ollamaLoading := ui.NewSignal(false)

	wsOffline := ui.NewSignal(false)
	tplCommit := ui.NewSignal("")
	tplConflict := ui.NewSignal("")
	tplPR := ui.NewSignal("")
	tplHealth := ui.NewSignal("")

	proxyMode := ui.NewSignal("system")
	proxyURL := ui.NewSignal("")

	sshKeys := ui.NewSignalFunc([]ssh.SSHKeyInfo(nil), nil)
	sshAddPath := ui.NewSignal("")
	sshHost := ui.NewSignal("github.com")
	sshUser := ui.NewSignal("git")
	sshTestOut := ui.NewSignal("")
	sshShowAdd := ui.NewSignal(false)

	syncMaterialIdx := func(stStyle theme.Style) int {
		switch stStyle {
		case theme.StyleGlass:
			return 1
		case theme.StyleLiquidGlass:
			return 2
		default:
			return 0
		}
	}
	syncModeIdx := func(m theme.Mode) int {
		switch m {
		case theme.ModeLight:
			return 1
		case theme.ModeDark:
			return 2
		default:
			return 0
		}
	}

	ui.Watch(func() bool { return open.Get() }, func(isOpen, _ bool) {
		if !isOpen {
			return
		}
		langOpt.Set(st.Locale.Locale.Peek())
		styleIdx.Set(syncMaterialIdx(st.Theme.Style.Peek()))
		modeIdx.Set(syncModeIdx(st.Theme.Mode.Peek()))
		sansFont.Set(st.Theme.SansFont.Peek())
		sansSize.Set(fmt.Sprintf("%.0f", st.Theme.UISize.Peek()))
		monoFont.Set(st.Theme.MonoFont.Peek())
		monoSize.Set(fmt.Sprintf("%.0f", st.Theme.MonoSize.Peek()))

		if ws := st.ActiveWorkspace.Peek(); ws != nil {
			wsOffline.Set(ws.Settings.AIOffline)
			if ws.Settings.PromptTemplates.Commit != nil {
				tplCommit.Set(*ws.Settings.PromptTemplates.Commit)
			} else {
				tplCommit.Set("")
			}
			if ws.Settings.PromptTemplates.Conflict != nil {
				tplConflict.Set(*ws.Settings.PromptTemplates.Conflict)
			} else {
				tplConflict.Set("")
			}
			if ws.Settings.PromptTemplates.PR != nil {
				tplPR.Set(*ws.Settings.PromptTemplates.PR)
			} else {
				tplPR.Set("")
			}
			if ws.Settings.PromptTemplates.Health != nil {
				tplHealth.Set(*ws.Settings.PromptTemplates.Health)
			} else {
				tplHealth.Set("")
			}
		}

		if st.Ctx == nil {
			return
		}
		state.RunTask(st, "settings-load", func(ctx context.Context) (settingsBundle, error) {
			var b settingsBundle
			b.ar, _ = st.Ctx.GetAutoRefreshConfig(ctx)
			b.ai, _ = st.Ctx.GetGlobalAISettings(ctx)
			b.keys, _ = st.Ctx.GetProviderKeyStatuses()
			b.proxy, _ = st.Ctx.LoadProxySettings(ctx)
			b.ssh, _ = st.Ctx.ListSSHKeys(ctx)
			b.prefs, _ = st.Ctx.GetDesktopPreferences(ctx)
			return b, nil
		}, func(b settingsBundle, _ error) {
			autoRefreshOn.Set(b.ar.Enabled)
			mins := b.ar.IntervalSeconds / 60
			if mins < 1 {
				mins = 1
			}
			autoRefreshMins.Set(fmt.Sprintf("%d", mins))
			if b.prefs.AILanguage != "" {
				aiLangOpt.Set(b.prefs.AILanguage)
			} else {
				aiLangOpt.Set("system")
			}

			aiSnapshot.Set(b.ai.Snapshot)
			if b.ai.Settings.Provider != nil && *b.ai.Settings.Provider != "" {
				aiProv.Set(*b.ai.Settings.Provider)
			} else {
				aiProv.Set("none")
			}
			if b.ai.Settings.Model != nil {
				aiModel.Set(*b.ai.Settings.Model)
			}
			if b.ai.Settings.BaseURL != nil {
				aiBaseURL.Set(*b.ai.Settings.BaseURL)
			}
			aiOffline.Set(b.ai.Settings.Offline)
			aiFailover.Set(append([]domain.AIProviderConfig(nil), b.ai.Settings.Failover...))
			if b.keys != nil {
				aiKeyStatuses.Set(b.keys)
			}
			proxyMode.Set(string(b.proxy.Mode))
			if b.proxy.ManualURL != nil {
				proxyURL.Set(*b.proxy.ManualURL)
			}
			sshKeys.Set(b.ssh)
		})
	})

	// Immediate persistence for General & Appearance segmented/select toggles
	ui.Watch(func() int { return styleIdx.Get() }, func(idx, prev int) {
		if !open.Peek() || idx == prev || idx < 0 || idx >= len(styleOptions) {
			return
		}
		parsedStyle := theme.ParseStyle(styleOptions[idx])
		st.Theme.Style.Set(parsedStyle)
		if st.Ctx != nil {
			_ = st.Ctx.SavePreference(context.Background(), app.StyleKey, string(parsedStyle))
		}
	})
	ui.Watch(func() int { return modeIdx.Get() }, func(idx, prev int) {
		if !open.Peek() || idx == prev || idx < 0 || idx >= len(modeOptions) {
			return
		}
		parsedMode := theme.ParseMode(modeOptions[idx])
		st.Theme.Mode.Set(parsedMode)
		if st.Ctx != nil {
			_ = st.Ctx.SavePreference(context.Background(), domain.AppearanceKey, string(parsedMode))
		}
	})
	ui.Watch(func() string { return st.Locale.Locale.Get() }, func(loc, _ string) {
		if loc != "" && langOpt.Peek() != loc {
			langOpt.Set(loc)
		}
	})
	ui.Watch(func() string { return langOpt.Get() }, func(lang, prev string) {
		if !open.Peek() || lang == "" || prev == "" || lang == prev || lang == st.Locale.Locale.Peek() {
			return
		}
		st.Locale.SetLocale(lang)
		st.Locale.ApplyToApp()
		if st.Ctx != nil {
			_ = st.Ctx.SavePreference(context.Background(), domain.LanguageKey, lang)
		}
	})
	ui.Watch(func() string { return aiLangOpt.Get() }, func(lang, prev string) {
		if !open.Peek() || lang == "" || prev == "" || lang == prev || st.Ctx == nil {
			return
		}
		val := lang
		if lang == "system" {
			val = ""
		}
		_ = st.Ctx.SavePreference(context.Background(), domain.ReplyLanguageKey, val)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(800), s.Height(580), s.Padding(0), s.Gap(0), s.Radius(12), s.Overflow(s.Clip))

		ui.Row().Style(kit.FillAll).Children(func() {
			// Left Vertical Navigation Rail (176px)
			navIcons := []*ui.SVG{
				icons.Settings,
				icons.Palette,
				icons.Keyboard,
				icons.Sparkles,
				icons.Globe,
				icons.Key,
			}
			ui.Column().Style(
				s.Width(176),
				s.Height(s.Fill),
				s.Padding(14, 10),
				s.Gap(4),
				s.Background(s.Palette.Surface),
				kit.BorderRight,
			).Children(func() {
				ui.Text(st.Locale.TR("settings.title")).Style(
					s.FontSize(15),
					s.FontWeight(s.Semibold),
					s.Padding(4, 8, 10, 8),
				)
				for idx, key := range settingsKeys {
					i := idx
					k := key
					svgIcon := navIcons[i]
					ui.Row().Style(
						s.Width(s.Fill),
						s.Height(32),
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
						ui.Text(st.Locale.TR(k)).Style(s.FontSize(13), s.Dynamic(func() s.Attr {
							if st.SettingsTab.Get() == i {
								return s.FontWeight(s.Semibold)
							}
							return s.Attr{}
						}))
					}).OnClick(func() {
						st.SettingsTab.Set(i)
					})
				}
				ui.Spacer()
				ui.Button(st.Locale.TR("common.close")).Style(s.Width(s.Fill)).OnClick(func() {
					st.CloseDialog()
				})
			})

			// Right Scrollable Pane
			ui.Column().Style(s.Grow(1), s.Height(s.Fill), s.Padding(18, 20), s.Gap(12)).Children(func() {
				ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween), s.Width(s.Fill)).Children(func() {
					ui.Text(func() string {
						tab := st.SettingsTab.Get()
						if tab >= 0 && tab < len(settingsKeys) {
							return st.Locale.R(settingsKeys[tab])
						}
						return st.Locale.R("settings.title")
					}).Style(s.FontSize(16), s.FontWeight(s.Semibold))
				})

				ui.ScrollView().Style(s.Grow(1), s.Width(s.Fill)).Children(func() {
					ui.DynamicOn(func() settingsPaneKey {
						return settingsPaneKey{
							tab:    st.SettingsTab.Get(),
							locale: st.Locale.Locale.Get(),
						}
					}, func(pk settingsPaneKey) {
						switch pk.tab {
						case 0:
							renderGeneralSection(st, langOpt, aiLangOpt, autoRefreshOn, autoRefreshMins)
						case 1:
							renderAppearanceSection(st, styleIdx, modeIdx, sansFont, sansSize, monoFont, monoSize)
						case 2:
							renderShortcutsSection(st)
						case 3:
							renderAISection(st, aiSubTab, aiProv, aiModel, aiBaseURL, aiOffline, aiAPIKey, aiKeyStatuses, aiSnapshot, aiFailover, ollamaModels, ollamaLoading, wsOffline, tplCommit, tplConflict, tplPR, tplHealth)
						case 4:
							renderNetworkSection(st, proxyMode, proxyURL)
						case 5:
							renderSSHSection(st, sshKeys, sshAddPath, sshHost, sshUser, sshTestOut, sshShowAdd)
						}
					})
				})
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(isOpen, _ bool) {
		if !isOpen && st.ActiveDialog.Peek() == state.DialogSettings {
			st.CloseDialog()
		}
	})
}

func renderGeneralSection(
	st *state.AppState,
	langOpt, aiLangOpt *ui.Signal[string],
	autoOn *ui.Signal[bool],
	autoMins *ui.Signal[string],
) {
	repoOfflineSig := ui.NewSignal(false)
	if r := st.ActiveRepo(); r != nil && r.SettingsOverride != nil {
		repoOfflineSig.Set(r.SettingsOverride.AIOffline)
	}

	ui.Column().Style(s.Gap(12), s.Padding(2)).Children(func() {
		ui.Column().Style(kit.Card).Children(func() {
			ui.Text(st.Locale.TR("settings.general.languages")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
			ui.Row().Style(s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.general.uiLanguage")).Style(kit.MutedSmall, s.Width(130))
				kit.LabeledSelect(langOpt, []kit.SelectOption{
					{Value: i18n.LocaleEN, Label: "English"},
					{Value: i18n.LocaleZhCN, Label: "中文"},
				}).Style(s.Width(170))
			})
			ui.Row().Style(s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.general.aiLanguage")).Style(kit.MutedSmall, s.Width(130))
				kit.LabeledSelect(aiLangOpt, []kit.SelectOption{
					{Value: "system", Label: st.Locale.T("settings.appearance.themeSystem")},
					{Value: "en", Label: "English"},
					{Value: "zh", Label: "中文"},
					{Value: "ja", Label: "日本語"},
					{Value: "ko", Label: "한국어"},
				}).Style(s.Width(170))
			})
		})

		ui.Column().Style(kit.Card).Children(func() {
			ui.Text(st.Locale.TR("settings.general.autoRefresh")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
			saveAR := func() {
				mins := 5
				_, _ = fmt.Sscanf(autoMins.Peek(), "%d", &mins)
				if mins < 1 {
					mins = 1
				}
				sec := mins * 60
				enabled := autoOn.Peek()
				st.AutoRefreshEnabled.Set(enabled)
				st.AutoRefreshIntervalSec.Set(sec)
				if st.OnAutoRefreshChanged != nil {
					st.OnAutoRefreshChanged(enabled, sec)
				}
				if st.Ctx != nil {
					_ = st.Ctx.SaveAutoRefreshConfig(context.Background(), app.AutoRefreshConfig{
						Enabled:         enabled,
						IntervalSeconds: sec,
					})
				}
			}
			ui.Switch(autoOn, st.Locale.T("settings.general.autoRefreshCheckbox")).OnChange(saveAR)
			ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.general.autoRefreshIntervalLabel")).Style(kit.MutedSmall, s.Width(130))
				ui.TextInput(autoMins).OnSubmit(saveAR).Style(s.Width(90))
				ui.Button(st.Locale.TR("common.apply")).OnClick(saveAR)
			})
			ui.Switch(st.ShowResources, st.Locale.T("settings.general.showResourceUsageCheckbox")).OnChange(func() {
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.ShowResourceUsageKey, st.ShowResources.Peek())
				}
			})
		})

		ui.Column().Style(kit.Card).Children(func() {
			ui.Text(st.Locale.TR("settings.general.updates")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
			ui.Switch(st.AutoUpdateEnabled, st.Locale.T("settings.general.autoUpdateCheckbox")).OnChange(func() {
				enabled := st.AutoUpdateEnabled.Peek()
				if st.OnAutoUpdateChanged != nil {
					st.OnAutoUpdateChanged(enabled)
				}
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.AutoUpdateKey, enabled)
				}
			})
			ui.Row().Style(s.Justify(s.Start)).Children(func() {
				ui.Button(st.Locale.TR("settings.general.checkForUpdates")).Disabled(func() bool {
					return st.OnCheckForUpdates == nil
				}).OnClick(func() {
					if st.OnCheckForUpdates != nil {
						st.OnCheckForUpdates()
					}
				})
			})
		})

		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			ws := st.ActiveWorkspace.Get()
			if repo == nil || ws == nil {
				return
			}
			ui.Column().Style(kit.Card).Children(func() {
				ui.Text(st.Locale.TR("settings.scoped.offline")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
				ui.Switch(repoOfflineSig, st.Locale.R("settings.scoped.force")).OnChange(func() {
					if st.Ctx == nil {
						return
					}
					if err := st.Ctx.SetRepoOffline(context.Background(), ws.ID, repo.ID, repoOfflineSig.Peek()); err != nil {
						st.ShowError(err)
					} else {
						ui.Current().Toast(st.Locale.T("settings.general.repoPolicyUpdated"))
					}
				})
			})
		})
	})
}

func renderAppearanceSection(st *state.AppState, styleIdx, modeIdx *ui.Signal[int], sansFont, sansSize, monoFont, monoSize *ui.Signal[string]) {
	applyFonts := func() {
		st.Theme.SansFont.Set(sansFont.Peek())
		st.Theme.MonoFont.Set(monoFont.Peek())
		var uiSz float32 = 13
		if n, _ := fmt.Sscanf(sansSize.Peek(), "%f", &uiSz); n == 1 && uiSz >= 10 && uiSz <= 24 {
			st.Theme.UISize.Set(uiSz)
		}
		var mSz float32 = 12
		if n, _ := fmt.Sscanf(monoSize.Peek(), "%f", &mSz); n == 1 && mSz >= 9 && mSz <= 24 {
			st.Theme.MonoSize.Set(mSz)
		}
		if st.Ctx != nil {
			_ = st.Ctx.SavePreference(context.Background(), domain.FontSans.Key(), sansFont.Peek())
			_ = st.Ctx.SavePreference(context.Background(), domain.FontSansSize.Key(), sansSize.Peek())
			_ = st.Ctx.SavePreference(context.Background(), domain.FontMono.Key(), monoFont.Peek())
			_ = st.Ctx.SavePreference(context.Background(), domain.FontMonoSize.Key(), monoSize.Peek())
		}
		ui.Current().Toast(st.Locale.T("settings.appearance.saved"))
	}

	ui.Column().Style(s.Gap(12), s.Padding(2)).Children(func() {
		ui.Column().Style(kit.Card).Children(func() {
			ui.Text(st.Locale.TR("settings.appearance.materialSection")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
			ui.Row().Style(s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.appearance.style")).Style(kit.MutedSmall, s.Width(90))
				ui.Segmented(
					styleIdx,
					st.Locale.T("common.default"),
					st.Locale.T("settings.appearance.styleGlass"),
					st.Locale.T("settings.appearance.styleLiquidGlass"),
				)
			})
			ui.Row().Style(s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.appearance.theme")).Style(kit.MutedSmall, s.Width(90))
				ui.Segmented(
					modeIdx,
					st.Locale.T("settings.appearance.themeSystem"),
					st.Locale.T("settings.appearance.themeLight"),
					st.Locale.T("settings.appearance.themeDark"),
				)
			})
		})

		ui.Column().Style(kit.Card).Children(func() {
			ui.Text(st.Locale.TR("settings.appearance.fonts")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
			ui.Row().Style(s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.appearance.uiFont")).Style(kit.MutedSmall, s.Width(90))
				ui.TextInput(sansFont).Placeholder("system-ui").OnSubmit(applyFonts).Style(s.Grow(1))
				ui.Text(st.Locale.TR("settings.appearance.size")).Style(kit.MutedSmall)
				ui.TextInput(sansSize).Placeholder("13").OnSubmit(applyFonts).Style(s.Width(60))
			})
			ui.Row().Style(s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.appearance.monoFont")).Style(kit.MutedSmall, s.Width(90))
				ui.TextInput(monoFont).Placeholder(theme.DefaultMonoFamily).OnSubmit(applyFonts).Style(s.Grow(1))
				ui.Text(st.Locale.TR("settings.appearance.size")).Style(kit.MutedSmall)
				ui.TextInput(monoSize).Placeholder("12").OnSubmit(applyFonts).Style(s.Width(60))
			})
			ui.Row().Style(s.Justify(s.End)).Children(func() {
				ui.PrimaryButton(st.Locale.TR("settings.appearance.applyFonts")).OnClick(applyFonts)
			})
		})
	})
}

func renderShortcutsSection(st *state.AppState) {
	labelKeys := [4]string{
		"settings.shortcuts.history",
		"settings.shortcuts.changes",
		"settings.shortcuts.settings",
		"settings.shortcuts.palette",
	}
	ui.Column().Style(kit.Card).Children(func() {
		ui.Text(st.Locale.TR("settings.shortcuts.title")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
		for idx := 0; idx < 4; idx++ {
			i := idx
			cur := st.Shortcuts.Peek()
			ks, _ := ui.ParseKeyShortcut(strings.ReplaceAll(cur[i], "mod+", "CmdOrCtrl+"))
			rec := ui.NewSignal(ks)
			ui.Watch(func() ui.KeyShortcut { return rec.Get() }, func(val, prev ui.KeyShortcut) {
				if val == prev || val.IsZero() {
					return
				}
				next := st.Shortcuts.Peek()
				next[i] = val.Accelerator()
				st.Shortcuts.Set(next)
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.GoShortcutsKey, next)
				}
			})
			ui.Row().Style(s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR(labelKeys[i])).Style(s.FontSize(12), s.Grow(1))
				ui.ShortcutRecorder(rec).Style(s.Width(190))
			})
		}
		ui.Row().Style(s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("settings.shortcuts.resetDefaults")).OnClick(func() {
				st.Shortcuts.Set(domain.DefaultShortcuts)
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.GoShortcutsKey, domain.DefaultShortcuts)
				}
				ui.Current().Toast(st.Locale.T("settings.shortcuts.resetDone"))
			})
		})
	})
}

func renderAISection(
	st *state.AppState,
	subTab *ui.Signal[int],
	prov, model, baseURL *ui.Signal[string],
	offline *ui.Signal[bool],
	apiKey *ui.Signal[string],
	statuses *ui.Signal[map[string]bool],
	snapshot *ui.Signal[*string],
	failover *ui.Signal[[]domain.AIProviderConfig],
	ollamaModels *ui.Signal[[]string],
	ollamaLoading *ui.Signal[bool],
	wsOffline *ui.Signal[bool],
	tplCommit, tplConflict, tplPR, tplHealth *ui.Signal[string],
) {
	saveGlobalAI := func() {
		if st.Ctx == nil {
			return
		}
		p := strings.TrimSpace(prov.Peek())
		if p == "none" {
			p = ""
		}
		m := strings.TrimSpace(model.Peek())
		u := strings.TrimSpace(baseURL.Peek())
		cfg := app.GlobalAISettings{
			Offline:  offline.Peek(),
			Failover: append([]domain.AIProviderConfig(nil), failover.Peek()...),
		}
		if p != "" {
			cfg.Provider = &p
		}
		if m != "" {
			cfg.Model = &m
		}
		if u != "" {
			cfg.BaseURL = &u
		}
		nextSnap, err := st.Ctx.SaveGlobalAISettings(context.Background(), snapshot.Peek(), cfg)
		if err != nil {
			st.ShowError(err)
			return
		}
		snapshot.Set(&nextSnap)
		ui.Current().Toast(st.Locale.T("ai.saved"))
	}

	fallbackOpts := []kit.SelectOption{
		{Value: "openai", Label: st.Locale.T("ai.provider.openai")},
		{Value: "anthropic", Label: st.Locale.T("ai.provider.anthropic")},
		{Value: "ollama", Label: st.Locale.T("ai.provider.ollama")},
	}
	providerOpts := append([]kit.SelectOption{
		{Value: "none", Label: st.Locale.T("ai.provider.unconfigured")},
	}, fallbackOpts...)

	ui.Column().Style(s.Gap(12), s.Padding(2)).Children(func() {
		ui.Segmented(
			subTab,
			st.Locale.T("ai.provider.label"),
			st.Locale.T("ai.fallback.label"),
			st.Locale.T("menu.menus.workspace"),
		)

		ui.DynamicOn(func() int { return subTab.Get() }, func(seg int) {
			switch seg {
			case 0:
				ui.Column().Style(kit.Card).Children(func() {
					ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
						ui.Text(st.Locale.TR("ai.provider.label")).Style(kit.MutedSmall, s.Width(76))
						kit.LabeledSelect(prov, providerOpts).Style(s.Width(160))
						ui.Text(st.Locale.TR("ai.modelPlaceholder")).Style(kit.MutedSmall)
						ui.TextInput(model).Placeholder("gpt-4o-mini").Style(s.Grow(1))
					})
					ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
						ui.Text(st.Locale.TR("ai.baseUrlPlaceholder")).Style(kit.MutedSmall, s.Width(76))
						ui.TextInput(baseURL).Placeholder(st.Locale.TR("ai.defaultEndpoint")).Style(s.Grow(1))
					})
					ui.Switch(offline, st.Locale.T("ai.offlineMode"))

					// Ollama local model probe
					ui.Show(func() bool { return prov.Get() == "ollama" }, func() {
						ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Wrap(true)).Children(func() {
							ui.Button(st.Locale.TR("ai.detectOllama")).Disabled(ollamaLoading).OnClick(func() {
								if st.Ctx == nil {
									return
								}
								ollamaLoading.Set(true)
								u := strings.TrimSpace(baseURL.Peek())
								off := offline.Peek()
								state.RunTask(st, "probe-ollama", func(ctx context.Context) ([]string, error) {
									return st.Ctx.ProbeOllamaModels(ctx, u, off)
								}, func(models []string, err error) {
									ollamaLoading.Set(false)
									if err != nil {
										st.ShowError(err)
										return
									}
									ollamaModels.Set(models)
								})
							})
							ui.Show(ollamaLoading, func() { ui.Spinner() })
							for _, mName := range ollamaModels.Get() {
								cand := mName
								ui.Button(cand).OnClick(func() { model.Set(cand) })
							}
						})
					})

					ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
						ui.Text(st.Locale.TR("ai.apiKey")).Style(kit.MutedSmall, s.Width(76))
						ui.TextInput(apiKey).Password(true).Placeholder(st.Locale.TR("ai.apiKeyKeep")).Style(s.Grow(1))
						ui.Text(func() string {
							if statuses.Get()[prov.Get()] {
								return st.Locale.R("ai.keyStatus.saved")
							}
							return st.Locale.R("ai.keyStatus.empty")
						}).Style(kit.BadgePill)
						ui.Button(st.Locale.TR("ai.saveKey")).Disabled(func() bool { return strings.TrimSpace(apiKey.Get()) == "" }).OnClick(func() {
							if st.Ctx == nil {
								return
							}
							p := prov.Peek()
							if err := st.Ctx.SetProviderAPIKey(p, apiKey.Peek()); err != nil {
								st.ShowError(err)
								return
							}
							apiKey.Set("")
							if m, err := st.Ctx.GetProviderKeyStatuses(); err == nil {
								statuses.Set(m)
							}
							ui.Current().Toast(st.Locale.T("ai.apiKeySaved"))
						})
						ui.Button(st.Locale.TR("ai.clearStoredKey")).OnClick(func() {
							if st.Ctx == nil {
								return
							}
							_ = st.Ctx.DeleteProviderAPIKey(prov.Peek())
							if m, err := st.Ctx.GetProviderKeyStatuses(); err == nil {
								statuses.Set(m)
							}
							ui.Current().Toast(st.Locale.T("ai.apiKeyCleared"))
						})
					})

					ui.Row().Style(s.Justify(s.End)).Children(func() {
						ui.PrimaryButton(st.Locale.TR("ai.actions.save")).OnClick(saveGlobalAI)
					})
				})

			case 1:
				addFbProv := ui.NewSignal("anthropic")
				addFbModel := ui.NewSignal("")
				addFbURL := ui.NewSignal("")
				ui.Column().Style(kit.Card).Children(func() {
					ui.Text(st.Locale.TR("ai.fallback.label")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
					ui.Text(st.Locale.TR("ai.fallback.hint")).Style(kit.MutedSmall)

					ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
						kit.LabeledSelect(addFbProv, fallbackOpts).Style(s.Width(120))
						ui.TextInput(addFbModel).Placeholder(st.Locale.TR("ai.fallback.modelPlaceholder")).Style(s.Grow(1))
						ui.TextInput(addFbURL).Placeholder(st.Locale.TR("ai.baseUrlPlaceholder")).Style(s.Width(160))
						ui.Button(st.Locale.TR("common.add")).OnClick(func() {
							p := addFbProv.Peek()
							m := strings.TrimSpace(addFbModel.Peek())
							u := strings.TrimSpace(addFbURL.Peek())
							entry := domain.AIProviderConfig{Provider: p}
							if m != "" {
								entry.Model = &m
							}
							if u != "" {
								entry.BaseURL = &u
							}
							failover.Update(func(cur []domain.AIProviderConfig) []domain.AIProviderConfig {
								return append(append([]domain.AIProviderConfig(nil), cur...), entry)
							})
							addFbModel.Set("")
							addFbURL.Set("")
						})
					})

					ui.Dynamic(func() {
						list := failover.Get()
						if len(list) == 0 {
							ui.Text(st.Locale.TR("ai.fallback.empty")).Style(kit.MutedSmall)
							return
						}
						for idx, entry := range list {
							i := idx
							e := entry
							mName := st.Locale.R("ai.fallback.modelPlaceholder")
							if e.Model != nil && *e.Model != "" {
								mName = *e.Model
							}
							ui.Row().Style(s.Padding(4, 8), s.Gap(8), s.Align(s.Center), s.Radius(6), s.Background(s.Palette.Background)).Children(func() {
								ui.Badge(fmt.Sprintf("#%d", i+1))
								ui.Text(e.Provider).Style(s.FontSize(12), s.FontWeight(s.Semibold))
								ui.Text(mName).Style(kit.MonoSmall, s.Grow(1))
								ui.Button(st.Locale.TR("ai.fallback.remove")).OnClick(func() {
									failover.Update(func(cur []domain.AIProviderConfig) []domain.AIProviderConfig {
										out := make([]domain.AIProviderConfig, 0, len(cur))
										for j, item := range cur {
											if j != i {
												out = append(out, item)
											}
										}
										return out
									})
								})
							})
						}
					})

					ui.Row().Style(s.Justify(s.End)).Children(func() {
						ui.PrimaryButton(st.Locale.TR("ai.actions.save")).OnClick(saveGlobalAI)
					})
				})

			case 2:
				ui.Dynamic(func() {
					ws := st.ActiveWorkspace.Get()
					if ws == nil {
						ui.Text(st.Locale.TR("ai.workspace.selectHint")).Style(kit.MutedSmall)
						return
					}
					ui.Column().Style(kit.Card).Children(func() {
						ui.Text(st.Locale.TR("ai.titleWithWorkspace", i18n.P("name", ws.Name))).Style(s.FontSize(13), s.FontWeight(s.Semibold))
						ui.Switch(wsOffline, st.Locale.T("ai.workspace.offlineMode"))
						ui.Text(st.Locale.TR("ai.templates.commitLabel")).Style(kit.MutedSmall)
						ui.TextArea(tplCommit).Lines(2, 4).Placeholder(st.Locale.TR("ai.templates.commitPlaceholder"))
						ui.Text(st.Locale.TR("ai.templates.conflictLabel")).Style(kit.MutedSmall)
						ui.TextArea(tplConflict).Lines(2, 4).Placeholder(st.Locale.TR("ai.templates.conflictPlaceholder"))
						ui.Text(st.Locale.TR("ai.templates.prLabel")).Style(kit.MutedSmall)
						ui.TextArea(tplPR).Lines(2, 4).Placeholder(st.Locale.TR("ai.templates.prPlaceholder"))
						ui.Text(st.Locale.TR("ai.templates.healthLabel")).Style(kit.MutedSmall)
						ui.TextArea(tplHealth).Lines(2, 4).Placeholder(st.Locale.TR("ai.templates.healthPlaceholder"))
						ui.Row().Style(s.Justify(s.End)).Children(func() {
							ui.PrimaryButton(st.Locale.TR("ai.actions.save")).OnClick(func() {
								if st.Ctx == nil {
									return
								}
								nextSettings := ws.Settings
								nextSettings.AIOffline = wsOffline.Peek()
								nextSettings.PromptTemplates.Commit = optTrimStrPtr(tplCommit.Peek())
								nextSettings.PromptTemplates.Conflict = optTrimStrPtr(tplConflict.Peek())
								nextSettings.PromptTemplates.PR = optTrimStrPtr(tplPR.Peek())
								nextSettings.PromptTemplates.Health = optTrimStrPtr(tplHealth.Peek())
								if err := st.Ctx.UpdateWorkspaceSettings(context.Background(), ws.ID, nextSettings); err != nil {
									st.ShowError(err)
									return
								}
								ui.Current().Toast(st.Locale.T("ai.workspaceSaved"))
							})
						})
					})
				})
			}
		})
	})
}

func renderNetworkSection(st *state.AppState, proxyMode, proxyURL *ui.Signal[string]) {
	ui.Column().Style(kit.Card).Children(func() {
		ui.Text(st.Locale.TR("settings.network.proxy")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			kit.LabeledSelect(proxyMode, []kit.SelectOption{
				{Value: "system", Label: st.Locale.T("settings.network.modeSystem")},
				{Value: "manual", Label: st.Locale.T("settings.network.modeManual")},
				{Value: "off", Label: st.Locale.T("settings.network.modeOff")},
			}).Style(s.Width(140))
			ui.TextInput(proxyURL).Placeholder(st.Locale.TR("settings.network.manualUrlPlaceholder")).Style(s.Grow(1))
			ui.PrimaryButton(st.Locale.TR("settings.saveProxy")).OnClick(func() {
				if st.Ctx == nil {
					return
				}
				u := strings.TrimSpace(proxyURL.Peek())
				ps := domain.ProxySettings{Mode: domain.ProxyMode(proxyMode.Peek())}
				if u != "" {
					ps.ManualURL = &u
				}
				if err := st.Ctx.SaveProxySettings(context.Background(), ps); err != nil {
					st.ShowError(err)
					return
				}
				ui.Current().Toast(st.Locale.T("settings.network.saved"))
			})
		})
	})
}

func renderSSHSection(
	st *state.AppState,
	sshKeys *ui.Signal[[]ssh.SSHKeyInfo],
	sshAddPath, sshHost, sshUser, sshTestOut *ui.Signal[string],
	showAdd *ui.Signal[bool],
) {
	ui.Column().Style(s.Gap(12)).Children(func() {
		ui.Column().Style(kit.Card).Children(func() {
			ui.Row().Style(s.Align(s.Center), s.Gap(8), s.Width(s.Fill)).Children(func() {
				ui.Text(st.Locale.TR("settings.sections.ssh")).Style(s.FontSize(13), s.FontWeight(s.Semibold), s.Grow(1))
				kit.ToolbarIconButton(icons.Refresh, st.Locale.TR("common.refresh"), func() {
					if st.Ctx != nil {
						if list, err := st.Ctx.ListSSHKeys(context.Background()); err == nil {
							sshKeys.Set(list)
						}
					}
				})
				ui.Button(st.Locale.TR("ssh.actions.addKey")).OnClick(func() {
					showAdd.Update(func(v bool) bool { return !v })
				})
			})

			ui.Show(showAdd, func() {
				ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
					ui.TextInput(sshAddPath).Placeholder("~/.ssh/id_ed25519").Style(s.Grow(1))
					ui.Button(st.Locale.TR("common.browse")).OnClick(func() {
						paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
							Title: st.Locale.T("ssh.add.chooseKey"),
						})
						if err == nil && len(paths) > 0 {
							sshAddPath.Set(paths[0])
						}
					})
					ui.PrimaryButton(st.Locale.TR("ssh.actions.add")).OnClick(func() {
						if st.Ctx == nil || strings.TrimSpace(sshAddPath.Peek()) == "" {
							return
						}
						if err := st.Ctx.AddSSHKey(context.Background(), strings.TrimSpace(sshAddPath.Peek())); err != nil {
							st.ShowError(err)
							return
						}
						sshAddPath.Set("")
						showAdd.Set(false)
						if list, err := st.Ctx.ListSSHKeys(context.Background()); err == nil {
							sshKeys.Set(list)
						}
					})
				})
			})

			ui.Dynamic(func() {
				keys := sshKeys.Get()
				if len(keys) == 0 {
					ui.Text(st.Locale.TR("ssh.empty.title")).Style(kit.MutedSmall)
					return
				}
				for _, k := range keys {
					item := k
					ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Padding(4, 6), s.Radius(6), s.Background(s.Palette.Background)).Children(func() {
						ui.Icon(icons.Key).Style(s.Width(13), s.Height(13), s.TextColor(s.Palette.TextMuted))
						ui.Column().Style(s.Grow(1), s.Gap(2)).Children(func() {
							ui.Text(item.Path).Style(kit.MonoSmall, s.SingleLine(true))
							if item.Fingerprint != "" {
								ui.Text(item.Fingerprint).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(10), s.TextColor(s.Palette.TextMuted), s.SingleLine(true))
							}
						})
						if item.Loaded {
							ui.Badge(st.Locale.TR("ssh.loaded"))
						}
						ui.Button(st.Locale.TR("ssh.actions.unload")).OnClick(func() {
							if st.Ctx == nil {
								return
							}
							_ = st.Ctx.RemoveSSHKey(context.Background(), item.Path)
							if list, err := st.Ctx.ListSSHKeys(context.Background()); err == nil {
								sshKeys.Set(list)
							}
						})
					})
				}
			})
		})

		ui.Column().Style(kit.Card).Children(func() {
			ui.Text(st.Locale.TR("ssh.actions.testConnection")).Style(s.FontSize(13), s.FontWeight(s.Semibold))
			ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
				ui.TextInput(sshHost).Placeholder("github.com").Style(s.Width(170))
				ui.TextInput(sshUser).Placeholder("git").Style(s.Width(80))
				ui.Button(st.Locale.TR("ssh.test.run")).OnClick(func() {
					if st.Ctx == nil {
						return
					}
					state.RunTask(st, "ssh-test", func(ctx context.Context) (string, error) {
						out, ok, err := st.Ctx.TestSSHConnection(ctx, sshHost.Peek(), sshUser.Peek())
						if err != nil {
							return "", err
						}
						if ok {
							return st.Locale.T("ssh.test.success") + ": " + out, nil
						}
						return st.Locale.T("ssh.test.response", i18n.P("out", out)), nil
					}, func(res string, err error) {
						if err != nil {
							sshTestOut.Set(st.Locale.TranslateError(err))
							return
						}
						sshTestOut.Set(res)
					})
				})
				ui.Text(sshTestOut).Style(kit.MutedSmall, s.Grow(1))
			})
		})
	})
}

func optTrimStrPtr(raw string) *string {
	t := strings.TrimSpace(raw)
	if t == "" {
		return nil
	}
	return &t
}
