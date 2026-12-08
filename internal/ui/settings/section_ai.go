package settings

import (
	"context"
	"fmt"
	"strconv"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

type fallbackDraft struct {
	id      uint64
	prov    *ui.Signal[string]
	model   *ui.Signal[string]
	baseURL *ui.Signal[string]
}

func appRefreshConfig(enabled bool, sec int) app.AutoRefreshConfig {
	return app.AutoRefreshConfig{
		Enabled:         enabled,
		IntervalSeconds: sec,
	}
}

func renderAISection(st *state.AppState, sig *settingsSignals, toast func(string), reportErr func(error)) {
	fallbackOpts := []kit.SelectOption{
		{Value: "openai", Label: st.Locale.T("ai.provider.openai")},
		{Value: "anthropic", Label: st.Locale.T("ai.provider.anthropic")},
		{Value: "ollama", Label: st.Locale.T("ai.provider.ollama")},
	}
	providerOpts := append([]kit.SelectOption{
		{Value: "none", Label: st.Locale.T("ai.provider.unconfigured")},
	}, fallbackOpts...)

	saveGlobalAI := func() {
		if st.Ctx == nil {
			return
		}
		sig.errBanner.Set("")
		p := strings.TrimSpace(sig.aiProv.Peek())
		if p == "none" {
			p = ""
		}
		if key := strings.TrimSpace(sig.aiAPIKey.Peek()); (p == "openai" || p == "anthropic") && key != "" {
			if err := st.Ctx.SetProviderAPIKey(p, key); err != nil {
				reportErr(err)
				return
			}
			sig.aiAPIKey.Set("")
			if m, err := st.Ctx.GetProviderKeyStatuses(); err == nil && m != nil {
				sig.aiKeyStatuses.Set(m)
			}
		}

		m := strings.TrimSpace(sig.aiModel.Peek())
		u := strings.TrimSpace(sig.aiBaseURL.Peek())
		drafts := sig.aiFailover.Peek()
		fbList := make([]domain.AIProviderConfig, 0, len(drafts))
		for _, d := range drafts {
			entry := domain.AIProviderConfig{
				Provider: d.prov.Peek(),
				Model:    optTrimStrPtr(d.model.Peek()),
				BaseURL:  optTrimStrPtr(d.baseURL.Peek()),
			}
			fbList = append(fbList, entry)
		}

		cfg := app.GlobalAISettings{
			Offline:  sig.aiOffline.Peek(),
			Failover: fbList,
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
		nextSnap, err := st.Ctx.SaveGlobalAISettings(context.Background(), sig.aiSnapshot.Peek(), cfg)
		if err != nil {
			reportErr(err)
			return
		}
		sig.aiSnapshot.Set(&nextSnap)
		toast(st.Locale.T("ai.saved"))
	}

	ui.Column().Style(s.Width(s.Fill), s.Gap(14)).Children(func() {
		ui.Text(st.Locale.TR("ai.description")).Style(hintStyle(st))

		ui.Segmented(
			sig.aiSubTab,
			st.Locale.T("ai.provider.label"),
			st.Locale.T("ai.fallback.label"),
			st.Locale.T("ai.workspaceSettings"),
		)

		ui.DynamicOn(func() int { return sig.aiSubTab.Get() }, func(seg int) {
			switch seg {
			case 0:
				renderAIProviderTab(st, sig, providerOpts, saveGlobalAI, toast, reportErr)
			case 1:
				renderAIFallbackTab(st, sig, fallbackOpts, saveGlobalAI)
			case 2:
				renderAIWorkspaceTab(st, sig, toast, reportErr)
			}
		})
	})
}

func renderAIProviderTab(
	st *state.AppState,
	sig *settingsSignals,
	providerOpts []kit.SelectOption,
	saveGlobalAI func(),
	toast func(string),
	reportErr func(error),
) {
	ui.Watch(func() string { return sig.aiProv.Get() }, func(next, prev string) {
		if next == prev || prev == "" {
			return
		}
		sig.aiAPIKey.Set("")
		sig.ollamaModels.Set(nil)
		sig.ollamaProbed.Set(false)
	})

	ui.Column().Style(s.Width(s.Fill), s.Gap(14)).Children(func() {
		ui.Column().Style(settingsCardStyle, s.Gap(14)).Children(func() {
			// Provider select
			ui.Column().Style(s.Width(s.Fill), s.Gap(6)).Children(func() {
				ui.Text(st.Locale.TR("ai.provider.label")).Style(labelStyle(st))
				kit.LabeledSelect(sig.aiProv, providerOpts).Style(s.Width(s.Fill))
			})

			ui.Dynamic(func() {
				p := sig.aiProv.Get()
				if p == "" || p == "none" {
					return
				}

				// Model field
				ui.Column().Style(s.Width(s.Fill), s.Gap(6)).Children(func() {
					ui.Text(st.Locale.TR("ai.modelPlaceholder")).Style(labelStyle(st))
					ui.TextInput(sig.aiModel).Placeholder(st.Locale.TR("ai.defaultModel")).Style(s.Width(s.Fill))
				})

				// Ollama local model probe
				if p == "ollama" {
					ui.Column().Style(s.Width(s.Fill), s.Gap(8)).Children(func() {
						ui.Row().Style(s.Width(s.Fill), s.Gap(8), s.Align(s.Center)).Children(func() {
							ui.Button(st.Locale.TR("ai.detectOllama")).Disabled(sig.ollamaLoading).OnClick(func() {
								if st.Ctx == nil {
									return
								}
								sig.errBanner.Set("")
								sig.ollamaLoading.Set(true)
								sig.ollamaProbed.Set(false)
								u := strings.TrimSpace(sig.aiBaseURL.Peek())
								off := sig.aiOffline.Peek()
								state.RunTask(st, "probe-ollama", func(ctx context.Context) ([]string, error) {
									return st.Ctx.ProbeOllamaModels(ctx, u, off)
								}, func(models []string, err error) {
									sig.ollamaLoading.Set(false)
									if err != nil {
										reportErr(err)
										return
									}
									sig.ollamaModels.Set(models)
									sig.ollamaProbed.Set(true)
								})
							})
							ui.Show(sig.ollamaLoading, func() { ui.Spinner() })
							ui.Show(func() bool { return sig.ollamaProbed.Get() && !sig.ollamaLoading.Get() }, func() {
								ui.Text(func() string {
									models := sig.ollamaModels.Get()
									if len(models) == 0 {
										return st.Locale.R("ai.ollamaNoModels")
									}
									return st.Locale.R("ai.ollamaFound", i18n.P("num", len(models)))
								}).Style(hintStyle(st))
							})
						})

						ui.Show(func() bool { return len(sig.ollamaModels.Get()) > 0 }, func() {
							ui.Row().Style(s.Width(s.Fill), s.Gap(6), s.Wrap(true)).Children(func() {
								for _, mName := range sig.ollamaModels.Get() {
									cand := mName
									ui.Button(cand).OnClick(func() {
										sig.aiModel.Set(cand)
									})
								}
							})
						})
					})
				}

				// Base URL field
				ui.Column().Style(s.Width(s.Fill), s.Gap(6)).Children(func() {
					ui.Text(st.Locale.TR("ai.baseUrlPlaceholder")).Style(labelStyle(st))
					ui.TextInput(sig.aiBaseURL).Placeholder(st.Locale.TR("ai.defaultEndpoint")).Style(s.Width(s.Fill))
					hintKey := "ai.baseUrlHint." + p
					ui.Text(st.Locale.TR(hintKey)).Style(hintStyle(st))
				})

				// Cloud API Key section (hidden for Ollama)
				if p == "openai" || p == "anthropic" {
					ui.Box().Style(s.Width(s.Fill), s.Height(1), s.Background(s.Palette.Border))

					ui.Column().Style(s.Width(s.Fill), s.Gap(8)).Children(func() {
						ui.Row().Style(s.Width(s.Fill), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
							ui.Text(st.Locale.TR("ai.apiKey")).Style(labelStyle(st))
							ui.Text(func() string {
								if sig.aiKeyStatuses.Get()[sig.aiProv.Get()] {
									return st.Locale.R("ai.keyStatus.saved")
								}
								return st.Locale.R("ai.keyStatus.empty")
							}).Style(
								s.NoShrink(true),
								s.SingleLine(true),
								s.Padding(3, 8),
								s.Radius(6),
								s.FontSize(11),
								s.FontWeight(s.Medium),
								s.Dynamic(func() s.Attr {
									if sig.aiKeyStatuses.Get()[sig.aiProv.Get()] {
										return s.Of(s.Background(s.Palette.Success.Alpha(0.14)), s.TextColor(s.Palette.Success))
									}
									return s.Of(s.Background(s.Palette.SurfaceHover), s.TextColor(s.Palette.TextMuted))
								}),
							)
						})

						ui.TextInput(sig.aiAPIKey).Password(true).Placeholder(func() string {
							if sig.aiKeyStatuses.Get()[sig.aiProv.Get()] {
								return st.Locale.R("ai.apiKeyKeep")
							}
							return st.Locale.R("ai.apiKey")
						}).Style(s.Width(s.Fill))

						ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
							ui.Button(st.Locale.TR("ai.saveKey")).Disabled(func() bool {
								return strings.TrimSpace(sig.aiAPIKey.Get()) == ""
							}).OnClick(func() {
								if st.Ctx == nil {
									return
								}
								sig.errBanner.Set("")
								curProv := sig.aiProv.Peek()
								key := strings.TrimSpace(sig.aiAPIKey.Peek())
								if key == "" {
									return
								}
								if err := st.Ctx.SetProviderAPIKey(curProv, key); err != nil {
									reportErr(err)
									return
								}
								sig.aiAPIKey.Set("")
								if m, err := st.Ctx.GetProviderKeyStatuses(); err == nil && m != nil {
									sig.aiKeyStatuses.Set(m)
								}
								toast(st.Locale.T("ai.apiKeySaved"))
							})

							ui.Button(st.Locale.TR("ai.clearStoredKey")).Disabled(func() bool {
								return !sig.aiKeyStatuses.Get()[sig.aiProv.Get()]
							}).OnClick(func() {
								if st.Ctx == nil {
									return
								}
								sig.errBanner.Set("")
								if err := st.Ctx.DeleteProviderAPIKey(sig.aiProv.Peek()); err != nil {
									reportErr(err)
									return
								}
								if m, err := st.Ctx.GetProviderKeyStatuses(); err == nil && m != nil {
									sig.aiKeyStatuses.Set(m)
								}
								toast(st.Locale.T("ai.apiKeyCleared"))
							})
						})
					})
				}
			})
		})

		// Global offline mode toggle card
		ui.Column().Style(settingsCardStyle).Children(func() {
			ui.Switch(sig.aiOffline, st.Locale.T("ai.offlineMode")).Style(bodyStyle(st))
		})

		ui.Row().Style(s.Width(s.Fill), s.Justify(s.End)).Children(func() {
			ui.PrimaryButton(st.Locale.TR("ai.actions.save")).OnClick(saveGlobalAI)
		})
	})
}

func renderAIFallbackTab(
	st *state.AppState,
	sig *settingsSignals,
	fallbackOpts []kit.SelectOption,
	saveGlobalAI func(),
) {
	ui.Column().Style(s.Width(s.Fill), s.Gap(14)).Children(func() {
		ui.Text(st.Locale.TR("ai.fallback.hint")).Style(hintStyle(st))

		ui.DynamicOn(func() string {
			list := sig.aiFailover.Get()
			var sb strings.Builder
			for i, item := range list {
				if i > 0 {
					sb.WriteByte(',')
				}
				sb.WriteString(strconv.FormatUint(item.id, 10))
			}
			return sb.String()
		}, func(_ string) {
			list := sig.aiFailover.Peek()
			if len(list) == 0 {
				ui.Column().Style(settingsCardStyle).Children(func() {
					ui.Text(st.Locale.TR("ai.fallback.empty")).Style(hintStyle(st))
				})
				return
			}

			ui.Column().Style(s.Width(s.Fill), s.Gap(12)).Children(func() {
				for idx, draft := range list {
					i := idx
					d := draft
					total := len(list)
					ui.Column().Style(
						s.Width(s.Fill),
						s.Padding(14),
						s.Gap(10),
						s.Radius(8),
						s.Background(s.Palette.Surface),
						s.BorderWidth(1),
						s.BorderColor(s.Palette.Border),
					).Children(func() {
						ui.Row().Style(s.Width(s.Fill), s.Gap(8), s.Align(s.Center)).Children(func() {
							ui.Badge(fmt.Sprintf("#%d", i+1))
							ui.Text(st.Locale.TR("ai.fallback.ariaLabel", i18n.P("num", i+1))).Style(labelStyle(st), s.Grow(1))
							ui.Button(st.Locale.TR("ai.fallback.moveUp")).Disabled(i == 0).OnClick(func() {
								sig.aiFailover.Update(func(cur []fallbackDraft) []fallbackDraft {
									if i <= 0 || i >= len(cur) {
										return cur
									}
									next := append([]fallbackDraft(nil), cur...)
									next[i-1], next[i] = next[i], next[i-1]
									return next
								})
							})
							ui.Button(st.Locale.TR("ai.fallback.moveDown")).Disabled(i >= total-1).OnClick(func() {
								sig.aiFailover.Update(func(cur []fallbackDraft) []fallbackDraft {
									if i < 0 || i >= len(cur)-1 {
										return cur
									}
									next := append([]fallbackDraft(nil), cur...)
									next[i], next[i+1] = next[i+1], next[i]
									return next
								})
							})
							ui.Button(st.Locale.TR("ai.fallback.remove")).OnClick(func() {
								sig.aiFailover.Update(func(cur []fallbackDraft) []fallbackDraft {
									out := make([]fallbackDraft, 0, len(cur))
									for _, item := range cur {
										if item.id != d.id {
											out = append(out, item)
										}
									}
									return out
								})
							})
						})

						ui.Row().Style(s.Width(s.Fill), s.Gap(10), s.Align(s.Center)).Children(func() {
							kit.LabeledSelect(d.prov, fallbackOpts).Style(s.Width(160))
							ui.TextInput(d.model).Placeholder(st.Locale.TR("ai.fallback.modelPlaceholder")).Style(s.Grow(1))
						})

						ui.TextInput(d.baseURL).Placeholder(st.Locale.TR("ai.baseUrlPlaceholder")).Style(s.Width(s.Fill))
					})
				}
			})
		})

		ui.Row().Style(s.Width(s.Fill), s.Justify(s.SpaceBetween), s.Align(s.Center)).Children(func() {
			ui.Button(st.Locale.TR("ai.fallback.add")).OnClick(func() {
				sig.nextDraftID++
				id := sig.nextDraftID
				sig.aiFailover.Update(func(cur []fallbackDraft) []fallbackDraft {
					return append(append([]fallbackDraft(nil), cur...), fallbackDraft{
						id:      id,
						prov:    ui.NewSignal("ollama"),
						model:   ui.NewSignal(""),
						baseURL: ui.NewSignal(""),
					})
				})
			})
			ui.PrimaryButton(st.Locale.TR("ai.actions.save")).OnClick(saveGlobalAI)
		})
	})
}

func renderAIWorkspaceTab(st *state.AppState, sig *settingsSignals, toast func(string), reportErr func(error)) {
	ui.Dynamic(func() {
		ws := st.ActiveWorkspace.Get()
		if ws == nil {
			ui.Column().Style(settingsCardStyle).Children(func() {
				ui.Text(st.Locale.TR("ai.workspace.selectHint")).Style(hintStyle(st))
			})
			return
		}
		ui.Column().Style(s.Width(s.Fill), s.Gap(14)).Children(func() {
			ui.Column().Style(settingsCardStyle).Children(func() {
				ui.Text(st.Locale.TR("ai.titleWithWorkspace", i18n.P("name", ws.Name))).Style(cardTitleStyle(st))
				ui.Switch(sig.wsOffline, st.Locale.T("ai.workspace.offlineMode")).Style(bodyStyle(st))
			})

			ui.Column().Style(settingsCardStyle, s.Gap(12)).Children(func() {
				ui.Text(st.Locale.TR("ai.templates.title")).Style(cardTitleStyle(st))
				ui.Text(func() string {
					return st.Locale.R("ai.templates.hint") + st.Locale.R("ai.templates.hintTail")
				}).Style(hintStyle(st))

				renderTemplateField(st, st.Locale.TR("ai.templates.commitLabel"), st.Locale.TR("ai.templates.commitPlaceholder"), sig.tplCommit)
				renderTemplateField(st, st.Locale.TR("ai.templates.conflictLabel"), st.Locale.TR("ai.templates.conflictPlaceholder"), sig.tplConflict)
				renderTemplateField(st, st.Locale.TR("ai.templates.prLabel"), st.Locale.TR("ai.templates.prPlaceholder"), sig.tplPR)
				renderTemplateField(st, st.Locale.TR("ai.templates.healthLabel"), st.Locale.TR("ai.templates.healthPlaceholder"), sig.tplHealth)

				ui.Row().Style(s.Width(s.Fill), s.Justify(s.End)).Children(func() {
					ui.PrimaryButton(st.Locale.TR("ai.actions.save")).OnClick(func() {
						if st.Ctx == nil {
							return
						}
						sig.errBanner.Set("")
						nextSettings := ws.Settings
						nextSettings.AIOffline = sig.wsOffline.Peek()
						nextSettings.PromptTemplates.Commit = optTrimStrPtr(sig.tplCommit.Peek())
						nextSettings.PromptTemplates.Conflict = optTrimStrPtr(sig.tplConflict.Peek())
						nextSettings.PromptTemplates.PR = optTrimStrPtr(sig.tplPR.Peek())
						nextSettings.PromptTemplates.Health = optTrimStrPtr(sig.tplHealth.Peek())
						if err := st.Ctx.UpdateWorkspaceSettings(context.Background(), ws.ID, nextSettings); err != nil {
							reportErr(err)
							return
						}
						if cur := st.ActiveWorkspace.Peek(); cur != nil && cur.ID == ws.ID {
							updated := *cur
							updated.Settings = nextSettings
							st.ActiveWorkspace.Set(&updated)
						}
						toast(st.Locale.T("ai.workspaceSaved"))
					})
				})
			})
		})
	})
}

func renderTemplateField(st *state.AppState, label, placeholder func() string, val *ui.Signal[string]) {
	ui.Column().Style(s.Width(s.Fill), s.Gap(6)).Children(func() {
		ui.Text(label).Style(labelStyle(st))
		ui.TextArea(val).Lines(3, 5).Placeholder(placeholder).Style(s.Width(s.Fill))
	})
}
