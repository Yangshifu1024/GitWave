package settings

import (
	"context"
	"fmt"
	"path/filepath"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

var standardHooks = []string{"pre-commit", "commit-msg", "pre-push", "post-checkout", "post-merge"}

// HooksDialog renders the standalone 720px master-detail Git Hooks editor modal.
func HooksDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	hooks := ui.NewSignalFunc([]domain.HookInfo(nil), nil)
	selHook := ui.NewSignal("pre-commit")
	buf := editor.NewBuffer("#!/bin/sh\n")
	dirty := ui.NewSignal(false)

	loadHook := func(wsID, repoID, name string) {
		if st.Ctx == nil || wsID == "" || repoID == "" {
			return
		}
		state.RunTask(st, "hook-read:"+name, func(ctx context.Context) (string, error) {
			return st.Ctx.ReadHook(ctx, wsID, repoID, name)
		}, func(text string, err error) {
			if err == nil {
				buf.Set(text)
				dirty.Set(false)
			}
		})
	}

	reloadList := func(wsID, repoID string) {
		if st.Ctx == nil || wsID == "" || repoID == "" {
			return
		}
		state.RunTask(st, "hooks-list", func(ctx context.Context) ([]domain.HookInfo, error) {
			return st.Ctx.ListHooks(ctx, wsID, repoID)
		}, func(list []domain.HookInfo, err error) {
			if err == nil {
				hooks.Set(list)
			}
		})
	}

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogHooks }, func(v, _ bool) {
		open.Set(v)
		if v {
			ws := st.ActiveWorkspace.Peek()
			repo := st.ActiveRepo()
			if ws != nil && repo != nil {
				reloadList(ws.ID, repo.ID)
				loadHook(ws.ID, repo.ID, selHook.Peek())
			}
		}
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(720), s.Height(520), s.Padding(16), s.Gap(10), s.Radius(12))
		ws := st.ActiveWorkspace.Peek()
		repo := st.ActiveRepoReactive()

		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween), s.Width(s.Fill)).Children(func() {
			ui.Text(st.Locale.TR("repo.hooks.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})

		if ws == nil || repo == nil {
			kit.EmptyState(st.Locale.TR("app.emptyState.noRepoTitle"), st.Locale.TR("app.emptyState.noRepoDescription"))
			return
		}

		wsID, repoID := ws.ID, repo.ID

		ui.Row().Style(s.Grow(1), s.Gap(12), s.Width(s.Fill)).Children(func() {
			// Left master list (176px)
			ui.Column().Style(
				s.Width(176),
				s.Height(s.Fill),
				s.Padding(6),
				s.Gap(4),
				s.Radius(8),
				s.Background(s.Palette.Surface),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Border),
			).Children(func() {
				activeMap := func() map[string]bool {
					m := map[string]bool{}
					for _, h := range hooks.Get() {
						if h.Exists {
							m[h.Name] = true
						}
					}
					return m
				}
				for _, hn := range standardHooks {
					hName := hn
					ui.Row().Style(
						s.Padding(6, 8),
						s.Gap(6),
						s.Radius(6),
						s.Align(s.Center),
						s.Dynamic(func() s.Attr {
							if selHook.Get() == hName {
								return s.Background(s.Palette.Selection)
							}
							return s.Attr{}
						}),
						s.Hover(s.Background(s.Palette.SurfaceHover)),
					).Children(func() {
						ui.Box().Style(
							s.Width(7),
							s.Height(7),
							s.Radius(4),
							s.Dynamic(func() s.Attr {
								if activeMap()[hName] {
									return s.Background(s.Palette.Success)
								}
								return s.Background(s.Palette.Border)
							}),
						)
						ui.Text(hName).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
					}).OnClick(func() {
						selHook.Set(hName)
						loadHook(wsID, repoID, hName)
					})
				}
			})

			// Right detail script editor
			ui.Column().Style(s.Grow(1), s.Height(s.Fill), s.Gap(8)).Children(func() {
				ui.Row().Style(s.Align(s.Center), s.Gap(8), s.Width(s.Fill)).Children(func() {
					ui.Text(func() string {
						return fmt.Sprintf(".git/hooks/%s", selHook.Get())
					}).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.Grow(1))

					ui.Show(func() bool { return selHook.Get() == "pre-commit" }, func() {
						ui.Button(st.Locale.TR("repo.hooks.insertSample")).OnClick(func() {
							buf.Set("#!/bin/sh\nset -e\necho \"Running pre-commit checks...\"\n")
							dirty.Set(true)
						})
					})
					ui.Button(st.Locale.TR("repo.hooks.reload")).OnClick(func() {
						loadHook(wsID, repoID, selHook.Peek())
					})
					ui.PrimaryButton(st.Locale.TR("common.save")).OnClick(func() {
						name := selHook.Peek()
						state.RunTask(st, "hook-write", func(ctx context.Context) (struct{}, error) {
							return struct{}{}, st.Ctx.WriteHook(ctx, wsID, repoID, name, buf.String())
						}, func(_ struct{}, err error) {
							if err != nil {
								st.ShowError(err)
								return
							}
							dirty.Set(false)
							reloadList(wsID, repoID)
							ui.Current().Toast(st.Locale.T("repo.hooks.saved", i18n.P("name", name)))
						})
					})
				})

				ed := &editor.State{
					Buffer: buf,
					Font:   editor.Font{Family: theme.DefaultMonoFamily, Size: 12},
				}
				editor.View(ed).Style(s.Grow(1), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogHooks {
			st.CloseDialog()
		}
	})
}

// IgnoreRulesDialog renders the standalone 640px .gitignore editor modal.
func IgnoreRulesDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	buf := editor.NewBuffer("")

	load := func(wsID, repoID string) {
		if st.Ctx == nil {
			return
		}
		state.RunTask(st, "gitignore-read", func(ctx context.Context) (string, error) {
			return st.Ctx.ReadGitignore(ctx, wsID, repoID)
		}, func(text string, err error) {
			if err == nil {
				buf.Set(text)
			}
		})
	}

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogIgnoreRules }, func(v, _ bool) {
		open.Set(v)
		if v {
			if ws, repo := st.ActiveWorkspace.Peek(), st.ActiveRepo(); ws != nil && repo != nil {
				load(ws.ID, repo.ID)
			}
		}
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(640), s.Height(460), s.Padding(16), s.Gap(10), s.Radius(12))
		ws := st.ActiveWorkspace.Peek()
		repo := st.ActiveRepoReactive()

		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("repo.gitignore.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})
		ui.Text(st.Locale.TR("repo.gitignore.description")).Style(kit.MutedSmall)

		if ws != nil && repo != nil {
			ed := &editor.State{
				Buffer: buf,
				Font:   editor.Font{Family: theme.DefaultMonoFamily, Size: 12},
			}
			editor.View(ed).Style(s.Grow(1), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))

			ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
				ui.Button(st.Locale.TR("repo.hooks.reload")).OnClick(func() { load(ws.ID, repo.ID) })
				ui.PrimaryButton(st.Locale.TR("common.save")).OnClick(func() {
					state.RunTask(st, "gitignore-save", func(ctx context.Context) (struct{}, error) {
						return struct{}{}, st.Ctx.WriteGitignore(ctx, ws.ID, repo.ID, buf.String())
					}, func(_ struct{}, err error) {
						if err != nil {
							st.ShowError(err)
							return
						}
						ui.Current().Toast(st.Locale.T("repo.gitignore.saved"))
						st.CloseDialog()
						st.RefreshActiveRepo()
					})
				})
			})
		}
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogIgnoreRules {
			st.CloseDialog()
		}
	})
}

// IgnoreFileDialog renders the 480px modal to ignore an untracked file by exact path, extension, or directory.
func IgnoreFileDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	scope := ui.NewSignal("exact")

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogIgnoreFile }, func(v, _ bool) {
		open.Set(v)
		if v {
			scope.Set("exact")
		}
	})

	computePattern := func(relPath, sc string) string {
		clean := filepath.ToSlash(strings.TrimSpace(relPath))
		if clean == "" {
			return ""
		}
		switch sc {
		case "ext":
			if ext := filepath.Ext(clean); ext != "" {
				return "*" + ext
			}
			return clean
		case "dir":
			if dir := filepath.ToSlash(filepath.Dir(clean)); dir != "." && dir != "" {
				return dir + "/"
			}
			return clean
		default:
			return clean
		}
	}

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("changes.ignore.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(func() string { return st.IgnoreFileTarget.Get() }).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted))

		ui.Dynamic(func() {
			relPath := st.IgnoreFileTarget.Get()
			_ = st.Locale.Locale.Get()
			exactPat := computePattern(relPath, "exact")
			dirPat := computePattern(relPath, "dir")

			ui.RadioGroup(func() {
				ui.Radio(scope, "exact", st.Locale.R("changes.ignore.exactFile", i18n.P("pattern", exactPat)))
				if ext := filepath.Ext(relPath); ext != "" {
					ui.Radio(scope, "ext", st.Locale.R("changes.ignore.extensionPattern", i18n.P("ext", ext)))
				}
				if dir := filepath.ToSlash(filepath.Dir(relPath)); dir != "." && dir != "" {
					ui.Radio(scope, "dir", st.Locale.R("changes.ignore.directoryPattern", i18n.P("pattern", dirPat)))
				}
			})
		})

		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("changes.ignore.title")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				pat := computePattern(st.IgnoreFileTarget.Peek(), scope.Peek())
				if st.Ctx == nil || ws == nil || repo == nil || pat == "" {
					return
				}
				state.RunTask(st, "ignore-rule", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.IgnorePath(ctx, ws.ID, repo.ID, pat)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					st.CloseDialog()
					st.RefreshActiveRepo()
					ui.Current().Toast(st.Locale.T("changes.ignore.added", i18n.P("pattern", pat)))
				})
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogIgnoreFile {
			st.CloseDialog()
		}
	})
}

// LFSDialog renders the standalone 480px Git LFS modal.
func LFSDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	status := ui.NewSignalFunc(domain.LfsStatus{}, nil)
	pattern := ui.NewSignal("")

	refresh := func(wsID, repoID string) {
		if st.Ctx == nil {
			return
		}
		state.RunTask(st, "lfs-status", func(ctx context.Context) (domain.LfsStatus, error) {
			return st.Ctx.GetLfsStatus(ctx, wsID, repoID)
		}, func(s domain.LfsStatus, err error) {
			if err == nil {
				status.Set(s)
			}
		})
	}

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogLFS }, func(v, _ bool) {
		open.Set(v)
		if v {
			if ws, repo := st.ActiveWorkspace.Peek(), st.ActiveRepo(); ws != nil && repo != nil {
				refresh(ws.ID, repo.ID)
			}
		}
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ws := st.ActiveWorkspace.Peek()
		repo := st.ActiveRepoReactive()

		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("repo.lfs.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})

		if ws == nil || repo == nil {
			return
		}
		wsID, repoID := ws.ID, repo.ID

		ui.Row().Style(s.Align(s.Center), s.Gap(8)).Children(func() {
			ui.Text(func() string {
				s := status.Get()
				if !s.Available {
					return st.Locale.R("repo.lfs.unavailable")
				}
				if s.Installed {
					return st.Locale.R("repo.lfs.installedNote")
				}
				return st.Locale.R("repo.lfs.notInitialized")
			}).Style(kit.BadgePill, s.Grow(1))
			ui.Button(st.Locale.TR("repo.lfs.installButton")).OnClick(func() {
				state.RunTask(st, "lfs-install", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.LfsInstall(ctx, wsID, repoID)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					refresh(wsID, repoID)
				})
			})
		})

		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.Dynamic(func() {
				ui.TextInput(pattern).Placeholder(st.Locale.R("repo.lfs.patternPlaceholder")).Style(s.Grow(1))
			})
			ui.PrimaryButton(st.Locale.TR("repo.lfs.track")).Disabled(func() bool {
				return strings.TrimSpace(pattern.Get()) == ""
			}).OnClick(func() {
				p := strings.TrimSpace(pattern.Peek())
				state.RunTask(st, "lfs-track", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.LfsTrack(ctx, wsID, repoID, p)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					pattern.Set("")
					refresh(wsID, repoID)
				})
			})
		})

		ui.ScrollView().Style(s.MaxHeight(200), s.Width(s.Fill)).Children(func() {
			ui.Row().Style(s.Gap(6), s.Wrap(true)).Children(func() {
				ui.For(func() []string { return status.Get().Patterns }, func(p string) string { return p }, func(p string) {
					ui.Row().Style(s.Gap(4), s.Align(s.Center), s.Padding(3, 8), s.Radius(6), s.Background(s.Palette.SurfaceHover)).Children(func() {
						ui.Text(p).Style(kit.MonoSmall)
						kit.ToolbarIconButton(icons.Close, st.Locale.TR("repo.lfs.stopTrackingName", i18n.P("pattern", p)), func() {
							state.RunTask(st, "lfs-untrack", func(ctx context.Context) (struct{}, error) {
								return struct{}{}, st.Ctx.LfsUntrack(ctx, wsID, repoID, p)
							}, func(_ struct{}, err error) {
								if err != nil {
									st.ShowError(err)
									return
								}
								refresh(wsID, repoID)
							})
						})
					})
				})
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogLFS {
			st.CloseDialog()
		}
	})
}

// HealthDialog renders the standalone 580px Repository Health modal that auto-scans on open
// and offers inline AI Health Summary generation.
func HealthDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	report := ui.NewSignal[*gitcli.HealthReport](nil)
	loading := ui.NewSignal(false)

	runScan := func(wsID, repoID string) {
		if st.Ctx == nil {
			return
		}
		loading.Set(true)
		state.RunTask(st, "health-scan", func(ctx context.Context) (gitcli.HealthReport, error) {
			return st.Ctx.GetHealth(ctx, wsID, repoID, 30)
		}, func(rep gitcli.HealthReport, err error) {
			loading.Set(false)
			if err != nil {
				st.ShowError(err)
				return
			}
			cp := rep
			report.Set(&cp)
		})
	}

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogHealth }, func(v, _ bool) {
		open.Set(v)
		if v {
			if ws, repo := st.ActiveWorkspace.Peek(), st.ActiveRepo(); ws != nil && repo != nil {
				runScan(ws.ID, repo.ID)
			}
		}
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(580), s.Padding(16), s.Gap(10), s.Radius(12))
		ws := st.ActiveWorkspace.Peek()
		repo := st.ActiveRepoReactive()

		ui.Row().Style(s.Align(s.Center), s.Gap(8), s.Width(s.Fill)).Children(func() {
			repoName := ""
			if repo != nil {
				repoName = filepath.Base(repo.Path)
			}
			ui.Text(st.Locale.TR("repo.health.title", i18n.P("name", repoName))).Style(s.FontSize(15), s.FontWeight(s.Semibold), s.Grow(1))
			ui.Button(st.Locale.TR("common.refresh")).Disabled(loading).OnClick(func() {
				if ws != nil && repo != nil {
					runScan(ws.ID, repo.ID)
				}
			})
			ui.Button("").Disabled(ws == nil || repo == nil || st.Ctx == nil).OnClick(func() {
				ai.OpenPreview(st, "health", func(ctx context.Context) (app.AIPreviewPayload, error) {
					return st.Ctx.BuildHealthSummaryPreview(ctx, ws.ID, repo.ID, 30)
				}, "", nil)
			}).Children(func() {
				icons.Render(icons.Sparkles, 13)
				ui.Text(st.Locale.TR("repo.health.aiSummary")).Style(s.FontSize(12))
			})
			ui.Button(st.Locale.TR("common.close")).OnClick(func() { st.CloseDialog() })
		})

		ui.Show(loading, func() {
			ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Padding(12)).Children(func() {
				ui.Spinner()
				ui.Text(st.Locale.TR("repo.health.loading")).Style(kit.MutedSmall)
			})
		})

		ui.Dynamic(func() {
			rep := report.Get()
			if rep == nil {
				return
			}
			_ = st.Locale.Locale.Get()
			ui.Column().Style(kit.Card).Children(func() {
				ui.Text(st.Locale.R("repo.health.objectsSummary",
					i18n.P("loose", rep.LooseObjects),
					i18n.P("packs", rep.PackCount),
					i18n.P("size", fmt.Sprintf("%.2f", float64(rep.RepoSizeBytes)/(1024*1024))),
				)).Style(kit.MonoSmall)
				ui.Text(fmt.Sprintf("%s: %d", st.Locale.R("repo.health.stale"), len(rep.StaleBranches))).Style(s.FontSize(12), s.FontWeight(s.Medium))
				for _, sb := range rep.StaleBranches {
					ui.Text("  " + sb).Style(kit.MutedSmall)
				}
				ui.Text(fmt.Sprintf("%s: %d", st.Locale.R("repo.health.largeFiles"), len(rep.LargeFiles))).Style(s.FontSize(12), s.FontWeight(s.Medium))
				for _, lf := range rep.LargeFiles {
					ui.Text(fmt.Sprintf("  %s (%.1f KiB)", lf.Path, float64(lf.Size)/1024.0)).Style(kit.MonoSmall)
				}
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogHealth {
			st.CloseDialog()
		}
	})
}
