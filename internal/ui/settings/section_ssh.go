package settings

import (
	"context"
	"runtime"
	"strings"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/infra/ssh"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

type sshTestResult struct {
	success bool
	output  string
}

func renderSSHSection(st *state.AppState, sig *settingsSignals) {
	refreshSSH := func() {
		if st.Ctx == nil || sig.sshBusy.Peek() {
			return
		}
		sig.sshBusy.Set(true)
		sig.sshErr.Set("")
		state.RunTask(st, "ssh-refresh", func(ctx context.Context) (ssh.KeyListStatus, error) {
			return st.Ctx.ListSSHKeysWithStatus(ctx)
		}, func(res ssh.KeyListStatus, err error) {
			sig.sshBusy.Set(false)
			if err != nil {
				sig.sshErr.Set(st.Locale.TranslateError(err))
				return
			}
			sig.sshAgentRunning.Set(res.AgentRunning)
			sig.sshKeys.Set(res.Keys)
		})
	}

	toggleForm := func(kind string) {
		if sig.sshBusy.Peek() {
			return
		}
		sig.sshErr.Set("")
		if sig.sshForm.Peek() == kind {
			sig.sshForm.Set("")
			return
		}
		if kind == "add" {
			sig.sshAddPath.Set("")
		}
		sig.sshForm.Set(kind)
	}

	ui.Column().Style(s.Width(s.Fill), s.Gap(14)).Children(func() {
		// Top action toolbar
		ui.Row().Style(s.Width(s.Fill), s.Align(s.Center), s.Gap(8)).Children(func() {
			ui.Text(st.Locale.TR("settings.sections.ssh")).Style(cardTitleStyle(st), s.Grow(1))
			ui.Row().Style(s.Gap(8), s.Align(s.Center), s.NoShrink(true)).Children(func() {
				ui.Button(st.Locale.TR("common.refresh")).Disabled(sig.sshBusy).OnClick(refreshSSH)
				ui.Button(st.Locale.TR("ssh.actions.testConnection")).Disabled(sig.sshBusy).OnClick(func() {
					toggleForm("test")
				})
				ui.PrimaryButton(st.Locale.TR("ssh.actions.addKey")).Disabled(func() bool {
					return sig.sshBusy.Get() || !sig.sshAgentRunning.Get()
				}).OnClick(func() {
					toggleForm("add")
				})
			})
		})

		// Inline error banner
		ui.Show(func() bool { return sig.sshErr.Get() != "" }, func() {
			ui.Row().Style(
				s.Width(s.Fill),
				s.Padding(10, 12),
				s.Gap(8),
				s.Align(s.Center),
				s.Radius(8),
				s.Background(s.Palette.Danger.Alpha(0.12)),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Danger.Alpha(0.35)),
			).Children(func() {
				ui.Icon(icons.AlertTriangle).Style(s.Width(14), s.Height(14), s.NoShrink(true), s.TextColor(s.Palette.Danger))
				ui.Text(sig.sshErr).Selectable().Style(bodyStyle(st), s.TextColor(s.Palette.Danger), s.Grow(1))
				kit.ToolbarIconButton(icons.Close, st.Locale.TR("common.close"), func() {
					sig.sshErr.Set("")
				})
			})
		})

		// On-demand inline Add or Test form
		ui.DynamicOn(func() string { return sig.sshForm.Get() }, func(form string) {
			switch form {
			case "add":
				renderSSHAddForm(st, sig, refreshSSH)
			case "test":
				renderSSHTestForm(st, sig)
			}
		})

		// Independent selectable SSH connection test result card
		ui.Dynamic(func() {
			res := sig.sshTestRes.Get()
			if res == nil {
				return
			}
			ui.Column().Style(settingsCardStyle, s.Gap(8)).Children(func() {
				ui.Row().Style(s.Width(s.Fill), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
					titleKey := "ssh.test.failed"
					col := s.Palette.Danger
					if res.success {
						titleKey = "ssh.test.success"
						col = s.Palette.Success
					}
					ui.Text(st.Locale.TR(titleKey)).Style(cardTitleStyle(st), s.TextColor(col))
					kit.ToolbarIconButton(icons.Close, st.Locale.TR("common.close"), func() {
						sig.sshTestRes.Set(nil)
					})
				})
				if strings.TrimSpace(res.output) != "" {
					ui.Text(res.output).Selectable().Style(monoBodyStyle(st), s.Width(s.Fill))
				}
			})
		})

		// Agent down / empty / key list card
		ui.Dynamic(func() {
			agentUp := sig.sshAgentRunning.Get()
			keys := sig.sshKeys.Get()

			if !agentUp {
				ui.Column().Style(settingsCardStyle, s.Gap(10)).Children(func() {
					ui.Text(st.Locale.TR("ssh.agentDown.title")).Style(cardTitleStyle(st))
					ui.Text(st.Locale.TR("ssh.agentDown.description")).Style(hintStyle(st))
					if runtime.GOOS == "windows" {
						ui.Row().Style(s.Justify(s.Start)).Children(func() {
							ui.Button(st.Locale.TR("ssh.agentDown.startButton")).Disabled(sig.sshBusy).OnClick(func() {
								if st.Ctx == nil {
									return
								}
								sig.sshBusy.Set(true)
								sig.sshErr.Set("")
								state.RunTask(st, "ssh-start-agent", func(ctx context.Context) (ssh.KeyListStatus, error) {
									if err := st.Ctx.StartWindowsAgentService(ctx); err != nil {
										return ssh.KeyListStatus{}, err
									}
									return st.Ctx.ListSSHKeysWithStatus(ctx)
								}, func(res ssh.KeyListStatus, err error) {
									sig.sshBusy.Set(false)
									if err != nil {
										sig.sshErr.Set(st.Locale.TranslateError(err))
										return
									}
									sig.sshAgentRunning.Set(res.AgentRunning)
									sig.sshKeys.Set(res.Keys)
								})
							})
						})
					}
				})
				return
			}

			if len(keys) == 0 {
				ui.Column().Style(settingsCardStyle, s.Gap(6)).Children(func() {
					ui.Text(st.Locale.TR("ssh.empty.title")).Style(cardTitleStyle(st))
					ui.Text(st.Locale.TR("ssh.empty.description")).Style(hintStyle(st))
				})
				return
			}

			ui.Column().Style(
				s.Width(s.Fill),
				s.Radius(8),
				s.Background(s.Palette.Surface),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Border),
				s.Overflow(s.Clip),
			).Children(func() {
				for idx, k := range keys {
					item := k
					rowStyle := s.Of(
						s.Width(s.Fill),
						s.Padding(12, 14),
						s.Gap(12),
						s.Align(s.Center),
					)
					if idx < len(keys)-1 {
						rowStyle = s.Of(rowStyle, kit.BorderBottom)
					}

					primary := item.Path
					if primary == "" {
						primary = item.Comment
					}
					secondary := item.Fingerprint
					if secondary == "" {
						if item.Type != "" && item.Comment != "" && item.Comment != primary {
							secondary = item.Type + " · " + item.Comment
						} else if item.Type != "" {
							secondary = item.Type
						} else {
							secondary = item.Comment
						}
					}

					ui.Row().Style(rowStyle).Children(func() {
						ui.Icon(icons.Key).Style(s.Width(15), s.Height(15), s.NoShrink(true), s.TextColor(s.Palette.TextMuted))

						ui.Column().Style(s.Grow(1), s.MinWidth(0), s.Gap(4)).Children(func() {
							ui.Row().Style(s.Width(s.Fill), s.Gap(8), s.Align(s.Center)).Children(func() {
								ui.Text(primary).Style(bodyStyle(st), s.FontWeight(s.Medium), s.SingleLine(true), s.MinWidth(0)).Tooltip(primary)
								if item.Loaded {
									ui.Badge(st.Locale.TR("ssh.loaded")).Style(s.NoShrink(true))
								}
							})
							if secondary != "" {
								ui.Text(secondary).Selectable().Style(monoMutedStyle(st), s.SingleLine(true)).Tooltip(secondary)
							}
						})

						if item.Loaded {
							ui.Button(st.Locale.TR("ssh.actions.unload")).Disabled(func() bool {
								return sig.sshBusy.Get() || item.Path == ""
							}).Style(s.NoShrink(true)).OnClick(func() {
								if st.Ctx == nil || item.Path == "" {
									return
								}
								sig.sshBusy.Set(true)
								sig.sshErr.Set("")
								state.RunTask(st, "ssh-unload", func(ctx context.Context) (ssh.KeyListStatus, error) {
									if err := st.Ctx.RemoveSSHKey(ctx, item.Path); err != nil {
										return ssh.KeyListStatus{}, err
									}
									return st.Ctx.ListSSHKeysWithStatus(ctx)
								}, func(res ssh.KeyListStatus, err error) {
									sig.sshBusy.Set(false)
									if err != nil {
										sig.sshErr.Set(st.Locale.TranslateError(err))
										return
									}
									sig.sshAgentRunning.Set(res.AgentRunning)
									sig.sshKeys.Set(res.Keys)
								})
							})
						} else if item.Path != "" {
							ui.Button(st.Locale.TR("ssh.actions.load")).Disabled(sig.sshBusy).Style(s.NoShrink(true)).OnClick(func() {
								if st.Ctx == nil {
									return
								}
								sig.sshBusy.Set(true)
								sig.sshErr.Set("")
								state.RunTask(st, "ssh-load", func(ctx context.Context) (ssh.KeyListStatus, error) {
									if err := st.Ctx.AddSSHKey(ctx, item.Path); err != nil {
										return ssh.KeyListStatus{}, err
									}
									return st.Ctx.ListSSHKeysWithStatus(ctx)
								}, func(res ssh.KeyListStatus, err error) {
									sig.sshBusy.Set(false)
									if err != nil {
										sig.sshErr.Set(st.Locale.TranslateError(err))
										return
									}
									sig.sshAgentRunning.Set(res.AgentRunning)
									sig.sshKeys.Set(res.Keys)
								})
							})
						}
					})
				}
			})
		})
	})
}

func renderSSHAddForm(st *state.AppState, sig *settingsSignals, _ func()) {
	submitAdd := func() {
		path := strings.TrimSpace(sig.sshAddPath.Peek())
		if st.Ctx == nil || path == "" || sig.sshBusy.Peek() {
			return
		}
		sig.sshBusy.Set(true)
		sig.sshErr.Set("")
		state.RunTask(st, "ssh-add", func(ctx context.Context) (ssh.KeyListStatus, error) {
			if err := st.Ctx.AddSSHKey(ctx, path); err != nil {
				return ssh.KeyListStatus{}, err
			}
			return st.Ctx.ListSSHKeysWithStatus(ctx)
		}, func(res ssh.KeyListStatus, err error) {
			sig.sshBusy.Set(false)
			if err != nil {
				sig.sshErr.Set(st.Locale.TranslateError(err))
				return
			}
			sig.sshAddPath.Set("")
			sig.sshForm.Set("")
			sig.sshAgentRunning.Set(res.AgentRunning)
			sig.sshKeys.Set(res.Keys)
		})
	}

	ui.Column().Style(settingsCardStyle, s.Gap(10)).Children(func() {
		ui.Text(st.Locale.TR("ssh.actions.addKey")).Style(cardTitleStyle(st))
		ui.Text(st.Locale.TR("ssh.add.keyPath")).Style(labelStyle(st))
		ui.Row().Style(s.Width(s.Fill), s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.TextInput(sig.sshAddPath).Placeholder("~/.ssh/id_ed25519").OnSubmit(submitAdd).Style(s.Grow(1))
			ui.Button(st.Locale.TR("common.browse")).Disabled(sig.sshBusy).OnClick(func() {
				paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
					Title: st.Locale.T("ssh.add.chooseKey"),
				})
				if err == nil && len(paths) > 0 {
					sig.sshAddPath.Set(paths[0])
					sig.sshErr.Set("")
				}
			})
		})
		ui.Text(st.Locale.TR("ssh.add.hint")).Style(hintStyle(st))
		ui.Row().Style(s.Width(s.Fill), s.Justify(s.End), s.Gap(8)).Children(func() {
			ui.Button(st.Locale.TR("ssh.actions.cancel")).Disabled(sig.sshBusy).OnClick(func() {
				sig.sshForm.Set("")
				sig.sshErr.Set("")
			})
			ui.PrimaryButton(st.Locale.TR("ssh.actions.add")).Disabled(func() bool {
				return sig.sshBusy.Get() || strings.TrimSpace(sig.sshAddPath.Get()) == ""
			}).OnClick(submitAdd)
		})
	})
}

func renderSSHTestForm(st *state.AppState, sig *settingsSignals) {
	runTest := func() {
		host := strings.TrimSpace(sig.sshHost.Peek())
		user := strings.TrimSpace(sig.sshUser.Peek())
		if st.Ctx == nil || host == "" || user == "" || sig.sshBusy.Peek() {
			return
		}
		sig.sshBusy.Set(true)
		sig.sshErr.Set("")
		sig.sshTestRes.Set(nil)
		state.RunTask(st, "ssh-test", func(ctx context.Context) (sshTestResult, error) {
			out, ok, err := st.Ctx.TestSSHConnection(ctx, host, user)
			if err != nil {
				return sshTestResult{}, err
			}
			if !ok && strings.TrimSpace(out) == "" {
				out = st.Locale.T("ssh.test.response", i18n.P("out", "-"))
			}
			return sshTestResult{success: ok, output: out}, nil
		}, func(res sshTestResult, err error) {
			sig.sshBusy.Set(false)
			if err != nil {
				sig.sshErr.Set(st.Locale.TranslateError(err))
				return
			}
			r := res
			sig.sshTestRes.Set(&r)
		})
	}

	ui.Column().Style(settingsCardStyle, s.Gap(12)).Children(func() {
		ui.Text(st.Locale.TR("ssh.actions.testConnection")).Style(cardTitleStyle(st))
		ui.Row().Style(s.Width(s.Fill), s.Gap(10), s.Wrap(true)).Children(func() {
			ui.Column().Style(s.Grow(1), s.MinWidth(180), s.Gap(6)).Children(func() {
				ui.Text(st.Locale.TR("ssh.test.host")).Style(labelStyle(st))
				ui.TextInput(sig.sshHost).Placeholder("github.com").OnSubmit(runTest).Style(s.Width(s.Fill))
			})
			ui.Column().Style(s.Width(150), s.Gap(6)).Children(func() {
				ui.Text(st.Locale.TR("ssh.test.user")).Style(labelStyle(st))
				ui.TextInput(sig.sshUser).Placeholder("git").OnSubmit(runTest).Style(s.Width(s.Fill))
			})
		})
		ui.Row().Style(s.Width(s.Fill), s.Justify(s.End), s.Gap(8)).Children(func() {
			ui.Button(st.Locale.TR("ssh.actions.cancel")).Disabled(sig.sshBusy).OnClick(func() {
				sig.sshForm.Set("")
				sig.sshErr.Set("")
			})
			ui.PrimaryButton(func() string {
				if sig.sshBusy.Get() {
					return st.Locale.R("ssh.test.testing")
				}
				return st.Locale.R("ssh.test.run")
			}).Disabled(func() bool {
				return sig.sshBusy.Get() ||
					strings.TrimSpace(sig.sshHost.Get()) == "" ||
					strings.TrimSpace(sig.sshUser.Get()) == ""
			}).OnClick(runTest)
		})
	})
}
