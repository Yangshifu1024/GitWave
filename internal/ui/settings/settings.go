package settings

import (
	"context"
	"fmt"
	"strconv"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func renderGeneralSection(st *state.AppState, sig *settingsSignals, toast func(string), reportErr func(error)) {
	repoOfflineInit := false
	if r := st.ActiveRepo(); r != nil && r.SettingsOverride != nil {
		repoOfflineInit = r.SettingsOverride.AIOffline
	}
	repoOfflineSig := ui.NewSignal(repoOfflineInit)
	ui.Watch(func() string {
		wsID := ""
		if ws := st.ActiveWorkspace.Get(); ws != nil {
			wsID = ws.ID
		}
		return wsID + ":" + st.ActiveRepoID.Get()
	}, func(next, prev string) {
		if next == prev {
			return
		}
		offline := false
		if r := st.ActiveRepo(); r != nil && r.SettingsOverride != nil {
			offline = r.SettingsOverride.AIOffline
		}
		repoOfflineSig.Set(offline)
		if ws := st.ActiveWorkspace.Peek(); ws != nil {
			st.LoadSigningConfig(ws.ID, st.ActiveRepoID.Peek())
		}
	})

	ui.Column().Style(s.Width(s.Fill), s.Gap(14)).Children(func() {
		ui.Dynamic(func() {
			r := st.ActiveRepoReactive()
			if r == nil {
				return
			}
			cfg := st.RepoState(r.ID).SigningConfig.Get()
			if cfg == nil {
				return
			}
			ui.Column().Style(settingsCardStyle).Children(func() {
				ui.Text(st.Locale.TR("commits.signature.title")).Style(cardTitleStyle(st))
				if !cfg.Enabled {
					ui.Text(st.Locale.TR("commits.signature.disabled")).Style(hintStyle(st))
					return
				}
				ui.Text(st.Locale.TR("commits.signature.enabled", i18n.P("format", cfg.Format))).Style(bodyStyle(st))
				if cfg.Key != "" {
					ui.Text(cfg.Key).Style(hintStyle(st))
				}
			})
		})
		// Languages card
		ui.Column().Style(settingsCardStyle).Children(func() {
			ui.Text(st.Locale.TR("settings.general.languages")).Style(cardTitleStyle(st))

			ui.Column().Style(s.Width(s.Fill), s.Gap(4)).Children(func() {
				ui.Row().Style(s.Width(s.Fill), s.Gap(12), s.Align(s.Center)).Children(func() {
					ui.Text(st.Locale.TR("settings.general.uiLanguage")).Style(labelStyle(st), s.Width(140))
					kit.LabeledSelect(sig.langOpt, []kit.SelectOption{
						{Value: i18n.LocaleEN, Label: "English"},
						{Value: i18n.LocaleZhCN, Label: "中文"},
					}).Style(s.Width(200))
				})
				ui.Text(st.Locale.TR("settings.general.uiLanguageHint")).Style(hintStyle(st))
			})

			ui.Column().Style(s.Width(s.Fill), s.Gap(4)).Children(func() {
				ui.Row().Style(s.Width(s.Fill), s.Gap(12), s.Align(s.Center)).Children(func() {
					ui.Text(st.Locale.TR("settings.general.aiLanguage")).Style(labelStyle(st), s.Width(140))
					kit.LabeledSelect(sig.aiLangOpt, []kit.SelectOption{
						{Value: "system", Label: st.Locale.T("settings.appearance.themeSystem")},
						{Value: "en", Label: "English"},
						{Value: "zh", Label: "中文"},
						{Value: "ja", Label: "日本語"},
						{Value: "ko", Label: "한국어"},
					}).Style(s.Width(200))
				})
				ui.Text(st.Locale.TR("settings.general.aiLanguageHint")).Style(hintStyle(st))
			})
		})

		// Auto refresh & debug card
		ui.Column().Style(settingsCardStyle).Children(func() {
			ui.Text(st.Locale.TR("settings.general.autoRefresh")).Style(cardTitleStyle(st))
			saveAR := func() {
				mins := 5
				_, _ = fmt.Sscanf(sig.autoRefreshMins.Peek(), "%d", &mins)
				if mins < 1 {
					mins = 1
				}
				if mins > 1440 {
					mins = 1440
				}
				sig.autoRefreshMins.Set(fmt.Sprintf("%d", mins))
				sec := mins * 60
				enabled := sig.autoRefreshOn.Peek()
				st.AutoRefreshEnabled.Set(enabled)
				st.AutoRefreshIntervalSec.Set(sec)
				if st.OnAutoRefreshChanged != nil {
					st.OnAutoRefreshChanged(enabled, sec)
				}
				if st.Ctx != nil {
					_ = st.Ctx.SaveAutoRefreshConfig(context.Background(), appRefreshConfig(enabled, sec))
				}
				toast(st.Locale.T("settings.refreshSaved"))
			}

			ui.Switch(sig.autoRefreshOn, st.Locale.T("settings.general.autoRefreshCheckbox")).Style(bodyStyle(st)).OnChange(saveAR)
			ui.Text(st.Locale.TR("settings.general.autoRefreshHint")).Style(hintStyle(st))

			ui.Row().Style(s.Width(s.Fill), s.Gap(10), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.general.autoRefreshIntervalLabel")).Style(labelStyle(st), s.Width(140))
				ui.TextInput(sig.autoRefreshMins).OnSubmit(saveAR).Style(s.Width(96))
				ui.Button(st.Locale.TR("common.apply")).OnClick(saveAR)
				ui.Text(st.Locale.TR("settings.general.autoRefreshIntervalHint")).Style(hintStyle(st))
			})

			ui.Box().Style(s.Width(s.Fill), s.Height(1), s.Background(s.Palette.Border))

			ui.Switch(st.ShowResources, st.Locale.T("settings.general.showResourceUsageCheckbox")).Style(bodyStyle(st)).OnChange(func() {
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.ShowResourceUsageKey, st.ShowResources.Peek())
				}
			})
			ui.Text(st.Locale.TR("settings.general.showResourceUsageHint")).Style(hintStyle(st))
		})

		// Updates card
		ui.Column().Style(settingsCardStyle).Children(func() {
			ui.Text(st.Locale.TR("settings.general.updates")).Style(cardTitleStyle(st))
			ui.Switch(st.AutoUpdateEnabled, st.Locale.T("settings.general.autoUpdateCheckbox")).Style(bodyStyle(st)).OnChange(func() {
				enabled := st.AutoUpdateEnabled.Peek()
				if st.OnAutoUpdateChanged != nil {
					st.OnAutoUpdateChanged(enabled)
				}
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.AutoUpdateKey, enabled)
				}
			})
			ui.Text(st.Locale.TR("settings.general.updatesHint")).Style(hintStyle(st))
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

		// Scoped repository AI policy card (shown when a repository is active)
		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			ws := st.ActiveWorkspace.Get()
			if repo == nil || ws == nil {
				return
			}
			ui.Column().Style(settingsCardStyle).Children(func() {
				ui.Text(st.Locale.TR("settings.scoped.offline")).Style(cardTitleStyle(st))
				ui.Switch(repoOfflineSig, st.Locale.R("settings.scoped.force")).Style(bodyStyle(st)).OnChange(func() {
					if st.Ctx == nil {
						return
					}
					sig.errBanner.Set("")
					offline := repoOfflineSig.Peek()
					if err := st.Ctx.SetRepoOffline(context.Background(), ws.ID, repo.ID, offline); err != nil {
						reportErr(err)
						return
					}
					if cur := st.ActiveWorkspace.Peek(); cur != nil && cur.ID == ws.ID {
						updated := *cur
						updated.Repos = append([]domain.RepoRef(nil), cur.Repos...)
						for i := range updated.Repos {
							if updated.Repos[i].ID == repo.ID {
								var ov domain.WorkspaceSettings
								if updated.Repos[i].SettingsOverride != nil {
									ov = *updated.Repos[i].SettingsOverride
								}
								ov.AIOffline = offline
								updated.Repos[i].SettingsOverride = &ov
								break
							}
						}
						st.ActiveWorkspace.Set(&updated)
					}
					toast(st.Locale.T("settings.general.repoPolicyUpdated"))
				})
			})
		})
	})
}

func renderAppearanceSection(st *state.AppState, sig *settingsSignals, toast func(string)) {
	applyFonts := func() {
		sansFont := domain.FontSans.Normalize(sig.sansFont.Peek())
		monoFont := domain.FontMono.Normalize(sig.monoFont.Peek())
		st.Theme.SansFont.Set(sansFont)
		st.Theme.MonoFont.Set(monoFont)

		var uiNorm string
		if uiSz, norm, ok := domain.NormalizeUISize(sig.sansSize.Peek()); ok {
			st.Theme.UISize.Set(uiSz)
			sig.sansSize.Set(norm)
			uiNorm = norm
		}
		monoNorm := domain.FontMonoSize.Normalize(sig.monoSize.Peek())
		if monoNorm != "" {
			if parsed, err := strconv.ParseFloat(monoNorm, 32); err == nil {
				st.Theme.MonoSize.Set(float32(parsed))
			}
			sig.monoSize.Set(monoNorm)
		}
		if st.Ctx != nil {
			_ = st.Ctx.SavePreference(context.Background(), domain.FontSans.Key(), sansFont)
			if uiNorm != "" {
				_ = st.Ctx.SavePreference(context.Background(), domain.GoFontSansSizeKey, uiNorm)
			}
			_ = st.Ctx.SavePreference(context.Background(), domain.FontMono.Key(), monoFont)
			if monoNorm != "" {
				_ = st.Ctx.SavePreference(context.Background(), domain.FontMonoSize.Key(), monoNorm)
			}
		}
		toast(st.Locale.T("settings.appearance.saved"))
	}

	ui.Column().Style(s.Width(s.Fill), s.Gap(14)).Children(func() {
		ui.Column().Style(settingsCardStyle).Children(func() {
			ui.Text(st.Locale.TR("settings.appearance.materialSection")).Style(cardTitleStyle(st))
			ui.Row().Style(s.Width(s.Fill), s.Gap(12), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.appearance.style")).Style(labelStyle(st), s.Width(110))
				ui.Segmented(
					sig.styleIdx,
					st.Locale.T("common.default"),
					st.Locale.T("settings.appearance.styleGlass"),
					st.Locale.T("settings.appearance.styleLiquidGlass"),
				)
			})
			ui.Row().Style(s.Width(s.Fill), s.Gap(12), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("settings.appearance.theme")).Style(labelStyle(st), s.Width(110))
				ui.Segmented(
					sig.modeIdx,
					st.Locale.T("settings.appearance.themeSystem"),
					st.Locale.T("settings.appearance.themeLight"),
					st.Locale.T("settings.appearance.themeDark"),
				)
			})
		})

		ui.Column().Style(settingsCardStyle).Children(func() {
			ui.Text(st.Locale.TR("settings.appearance.fonts")).Style(cardTitleStyle(st))

			ui.Column().Style(s.Width(s.Fill), s.Gap(4)).Children(func() {
				ui.Row().Style(s.Width(s.Fill), s.Gap(10), s.Align(s.Center)).Children(func() {
					ui.Text(st.Locale.TR("settings.appearance.uiFont")).Style(labelStyle(st), s.Width(110))
					ui.TextInput(sig.sansFont).Placeholder("system-ui").OnSubmit(applyFonts).Style(s.Grow(1))
					ui.Text(st.Locale.TR("settings.appearance.size")).Style(labelStyle(st))
					ui.TextInput(sig.sansSize).Placeholder("13").OnSubmit(applyFonts).Style(s.Width(68))
				})
				ui.Text(st.Locale.TR("settings.appearance.uiFontHint")).Style(hintStyle(st))
			})

			ui.Column().Style(s.Width(s.Fill), s.Gap(4)).Children(func() {
				ui.Row().Style(s.Width(s.Fill), s.Gap(10), s.Align(s.Center)).Children(func() {
					ui.Text(st.Locale.TR("settings.appearance.monoFont")).Style(labelStyle(st), s.Width(110))
					ui.TextInput(sig.monoFont).Placeholder(theme.DefaultMonoFamily).OnSubmit(applyFonts).Style(s.Grow(1))
					ui.Text(st.Locale.TR("settings.appearance.size")).Style(labelStyle(st))
					ui.TextInput(sig.monoSize).Placeholder("12").OnSubmit(applyFonts).Style(s.Width(68))
				})
				ui.Text(st.Locale.TR("settings.appearance.monoFontHint")).Style(hintStyle(st))
			})

			ui.Row().Style(s.Width(s.Fill), s.Justify(s.End)).Children(func() {
				ui.PrimaryButton(st.Locale.TR("settings.appearance.applyFonts")).OnClick(applyFonts)
			})
		})
	})
}

func renderShortcutsSection(st *state.AppState, toast func(string)) {
	labelKeys := [4]string{
		"settings.shortcuts.history",
		"settings.shortcuts.changes",
		"settings.shortcuts.settings",
		"settings.shortcuts.palette",
	}
	var recs [4]*ui.Signal[ui.KeyShortcut]
	resetting := false
	ui.Column().Style(settingsCardStyle).Children(func() {
		ui.Text(st.Locale.TR("settings.shortcuts.title")).Style(cardTitleStyle(st))
		ui.Text(st.Locale.TR("settings.shortcuts.syntax")).Style(hintStyle(st))

		for idx := 0; idx < 4; idx++ {
			i := idx
			cur := st.Shortcuts.Peek()
			ks, _ := ui.ParseKeyShortcut(strings.ReplaceAll(cur[i], "mod+", "CmdOrCtrl+"))
			rec := ui.NewSignal(ks)
			recs[i] = rec
			ui.Watch(func() ui.KeyShortcut { return rec.Get() }, func(val, prev ui.KeyShortcut) {
				if resetting || val == prev || val.IsZero() {
					return
				}
				next := st.Shortcuts.Peek()
				next[i] = val.Accelerator()
				st.Shortcuts.Set(next)
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.GoShortcutsKey, next)
				}
			})
			ui.Row().Style(s.Width(s.Fill), s.Gap(12), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR(labelKeys[i])).Style(bodyStyle(st), s.Grow(1))
				ui.ShortcutRecorder(rec).Style(s.Width(210))
			})
		}

		ui.Row().Style(s.Width(s.Fill), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("settings.shortcuts.resetDefaults")).OnClick(func() {
				resetting = true
				for i := 0; i < 4; i++ {
					if recs[i] != nil {
						ks, _ := ui.ParseKeyShortcut(strings.ReplaceAll(domain.DefaultShortcuts[i], "mod+", "CmdOrCtrl+"))
						recs[i].Set(ks)
					}
				}
				resetting = false
				st.Shortcuts.Set(domain.DefaultShortcuts)
				if st.Ctx != nil {
					_ = st.Ctx.SavePreference(context.Background(), domain.GoShortcutsKey, domain.DefaultShortcuts)
				}
				toast(st.Locale.T("settings.shortcuts.resetDone"))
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
