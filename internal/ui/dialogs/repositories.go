package dialogs

import (
	"context"
	"fmt"
	"strings"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

// RepositoryDialogs mounts Add Local Repos (staged multi-entry queue), Init Repo,
// Clone Repo (with protocol detection & cancel), Relink Missing Repo, Edit Nickname, and Reset Commit modals.
func RepositoryDialogs(st *state.AppState) {
	addOpen := ui.NewSignal(false)
	initOpen := ui.NewSignal(false)
	cloneOpen := ui.NewSignal(false)
	relinkOpen := ui.NewSignal(false)
	editRepoOpen := ui.NewSignal(false)
	resetOpen := ui.NewSignal(false)

	addPathInput := ui.NewSignal("")
	addQueue := ui.NewSignalFunc([]string(nil), nil)
	initPath := ui.NewSignal("")
	cloneURL := ui.NewSignal("")
	cloneDest := ui.NewSignal("")
	cloneStage := ui.NewSignal("")
	cloneRunning := ui.NewSignal(false)
	var cloneCancel context.CancelFunc
	relinkPath := ui.NewSignal("")
	editNickname := ui.NewSignal("")
	resetMode := ui.NewSignal("mixed")

	ui.Watch(func() state.DialogKind { return st.ActiveDialog.Get() }, func(k, _ state.DialogKind) {
		addOpen.Set(k == state.DialogAddRepo)
		initOpen.Set(k == state.DialogInitRepo)
		cloneOpen.Set(k == state.DialogCloneRepo)
		relinkOpen.Set(k == state.DialogRelinkRepo)
		editRepoOpen.Set(k == state.DialogEditRepo)
		resetOpen.Set(k == state.DialogResetCommit)
		if k == state.DialogEditRepo {
			if tgt := st.EditRepoTarget.Peek(); tgt != nil && tgt.Nickname != nil {
				editNickname.Set(*tgt.Nickname)
			} else {
				editNickname.Set("")
			}
		}
		if k == state.DialogResetCommit {
			resetMode.Set("mixed")
		}
	})

	// 1. Add Local Repositories (staged queue matching legacy repository_add.rs)
	queueAddPath := func(paths ...string) {
		addQueue.Update(func(cur []string) []string {
			seen := make(map[string]bool, len(cur))
			next := append([]string(nil), cur...)
			for _, p := range cur {
				seen[p] = true
			}
			for _, p := range paths {
				t := strings.TrimSpace(p)
				if t != "" && !seen[t] {
					seen[t] = true
					next = append(next, t)
				}
			}
			return next
		})
	}

	ui.Dialog(addOpen, func(panel ui.Element) {
		panel.Style(s.Width(520), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("commits.repo.addLocalTitle")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.TextInput(addPathInput).Placeholder(st.Locale.TR("repo.setup.directory")).OnSubmit(func() {
				if t := strings.TrimSpace(addPathInput.Peek()); t != "" {
					queueAddPath(t)
					addPathInput.Set("")
				}
			}).Style(s.Grow(1))
			ui.Button(st.Locale.TR("repo.setup.addToList")).Disabled(func() bool { return strings.TrimSpace(addPathInput.Get()) == "" }).OnClick(func() {
				queueAddPath(addPathInput.Peek())
				addPathInput.Set("")
			})
			ui.Button(st.Locale.TR("common.browse")).OnClick(func() {
				paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
					Title:     st.Locale.T("commits.repo.addLocalTitle"),
					Directory: true,
					Multiple:  true,
				})
				if err == nil && len(paths) > 0 {
					queueAddPath(paths...)
				}
			})
		})

		ui.Show(func() bool { return len(addQueue.Get()) > 0 }, func() {
			ui.ScrollView().Style(
				s.MaxHeight(160),
				s.Padding(6),
				s.Gap(4),
				s.Radius(6),
				s.Background(s.Palette.Surface),
				s.BorderWidth(1),
				s.BorderColor(s.Palette.Border),
			).Children(func() {
				ui.For(addQueue, func(p string) string { return p }, func(p string) {
					ui.Row().Style(s.Padding(3, 6), s.Gap(6), s.Align(s.Center)).Children(func() {
						icons.Render(icons.Folder, 12)
						ui.Text(p).Style(kit.MonoSmall, s.SingleLine(true), s.Grow(1))
						kit.ToolbarIconButton(icons.Close, st.Locale.TR("repo.setup.removeFromQueue"), func() {
							addQueue.Update(func(cur []string) []string {
								var next []string
								for _, item := range cur {
									if item != p {
										next = append(next, item)
									}
								}
								return next
							})
						})
					})
				})
			})
		})

		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() {
				addQueue.Set(nil)
				addPathInput.Set("")
				st.CloseDialog()
			})
			ui.PrimaryButton(func() string {
				n := len(addQueue.Get())
				if n == 0 && strings.TrimSpace(addPathInput.Get()) != "" {
					n = 1
				}
				if n <= 1 {
					return st.Locale.R("common.add")
				}
				return st.Locale.R("commits.action.addRepositories", i18n.P("count", n))
			}).Disabled(func() bool {
				return len(addQueue.Get()) == 0 && strings.TrimSpace(addPathInput.Get()) == ""
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				if st.Ctx == nil || ws == nil {
					return
				}
				if t := strings.TrimSpace(addPathInput.Peek()); t != "" {
					queueAddPath(t)
					addPathInput.Set("")
				}
				paths := append([]string(nil), addQueue.Peek()...)
				if len(paths) == 0 {
					return
				}
				state.RunTask(st, "repo-add", func(ctx context.Context) ([]domain.RepoRef, error) {
					return st.Ctx.AddLocalRepos(ctx, ws.ID, paths)
				}, func(added []domain.RepoRef, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					addQueue.Set(nil)
					st.CloseDialog()
					if len(added) > 0 {
						if cur := st.ActiveWorkspace.Peek(); cur != nil && cur.ID == ws.ID {
							st.SidebarRepoFilter.Set("")
							st.SelectWorkspaceRepo(ws.ID, added[len(added)-1].ID)
						}
					}
				})
			})
		})
	})

	// 2. Init Repo
	ui.Dialog(initOpen, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("commits.repo.initTitle")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.TextInput(initPath).Placeholder(st.Locale.TR("repo.setup.chooseDestination")).Style(s.Grow(1))
			ui.Button(st.Locale.TR("common.browse")).OnClick(func() {
				paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
					Title:             st.Locale.T("repo.setup.destination"),
					Directory:         true,
					CreateDirectories: true,
				})
				if err == nil && len(paths) > 0 {
					initPath.Set(paths[0])
				}
			})
		})
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("menu.repository.init.label")).Disabled(func() bool { return strings.TrimSpace(initPath.Get()) == "" }).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				p := strings.TrimSpace(initPath.Peek())
				if st.Ctx == nil || ws == nil || p == "" {
					return
				}
				state.RunTask(st, "repo-init", func(ctx context.Context) (domain.RepoRef, error) {
					return st.Ctx.InitRepo(ctx, ws.ID, p)
				}, func(r domain.RepoRef, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					initPath.Set("")
					st.CloseDialog()
					if cur := st.ActiveWorkspace.Peek(); cur != nil && cur.ID == ws.ID {
						if r.ID != "" {
							st.SidebarRepoFilter.Set("")
							st.SelectWorkspaceRepo(ws.ID, r.ID)
						} else {
							st.SelectWorkspace(ws.ID)
						}
					}
				})
			})
		})
	})

	// 3. Clone Repo (live protocol badge + cancel support)
	ui.Dialog(cloneOpen, func(panel ui.Element) {
		panel.Style(s.Width(520), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(st.Locale.TR("commits.repo.cloneTitle")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			ui.Show(func() bool { return detectCloneProtocol(st, cloneURL.Get()) != "" }, func() {
				ui.Badge(func() string { return detectCloneProtocol(st, cloneURL.Get()) })
			})
		})
		ui.TextInput(cloneURL).Placeholder(st.Locale.TR("commits.repo.cloneUrlPlaceholder"))
		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.TextInput(cloneDest).Placeholder(st.Locale.TR("commits.repo.destinationPath")).Style(s.Grow(1))
			ui.Button(st.Locale.TR("common.browse")).OnClick(func() {
				paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
					Title:             st.Locale.T("repo.setup.destination"),
					Directory:         true,
					CreateDirectories: true,
				})
				if err == nil && len(paths) > 0 {
					cloneDest.Set(paths[0])
				}
			})
		})
		ui.Show(func() bool { return cloneStage.Get() != "" }, func() {
			ui.Row().Style(s.Gap(6), s.Align(s.Center)).Children(func() {
				if cloneRunning.Get() {
					ui.Spinner()
				}
				ui.Text(cloneStage).Style(kit.MutedSmall)
			})
		})
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() {
				if cloneCancel != nil {
					cloneCancel()
					cloneCancel = nil
				}
				cloneRunning.Set(false)
				cloneStage.Set("")
				st.CloseDialog()
			})
			ui.PrimaryButton(st.Locale.TR("commits.action.clone")).Disabled(func() bool {
				return cloneRunning.Get() || strings.TrimSpace(cloneURL.Get()) == "" || strings.TrimSpace(cloneDest.Get()) == ""
			}).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				if st.Ctx == nil || ws == nil {
					return
				}
				u := strings.TrimSpace(cloneURL.Peek())
				dest := strings.TrimSpace(cloneDest.Peek())
				cloneRunning.Set(true)
				cloneStage.Set(st.Locale.T("commits.repo.cloning"))
				state.RunTask(st, "repo-clone", func(ctx context.Context) (domain.RepoRef, error) {
					cCtx, cancel := context.WithCancel(ctx)
					cloneCancel = cancel
					defer cancel()
					return st.Ctx.CloneRepoStaged(cCtx, ws.ID, u, dest, gitcli.CloneOptions{
						AskPass: st.HandleAskPass,
						Progress: func(phase string, pct int, _ string) {
							st.Post(func() { cloneStage.Set(fmt.Sprintf("%s (%d%%)", phase, pct)) })
						},
					})
				}, func(r domain.RepoRef, err error) {
					cloneRunning.Set(false)
					cloneCancel = nil
					cloneStage.Set("")
					if err != nil {
						st.ShowError(err)
						return
					}
					cloneURL.Set("")
					cloneDest.Set("")
					st.CloseDialog()
					if cur := st.ActiveWorkspace.Peek(); cur != nil && cur.ID == ws.ID {
						st.SidebarRepoFilter.Set("")
						st.SelectWorkspaceRepo(ws.ID, r.ID)
					}
				})
			})
		})
	})

	// 4. Relink Missing Repo
	ui.Dialog(relinkOpen, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(func() string {
			p := ""
			if tgt := st.RelinkTarget.Get(); tgt != nil {
				p = tgt.Path
			}
			return st.Locale.R("workspace.relink.title", i18n.P("path", p))
		}).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Row().Style(s.Gap(8)).Children(func() {
			ui.TextInput(relinkPath).Placeholder(st.Locale.TR("workspace.relink.pathPlaceholder")).Style(s.Grow(1))
			ui.Button(st.Locale.TR("common.browse")).OnClick(func() {
				paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{Directory: true})
				if err == nil && len(paths) > 0 {
					relinkPath.Set(paths[0])
				}
			})
		})
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("workspace.relink.submit")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				target := st.RelinkTarget.Peek()
				newP := strings.TrimSpace(relinkPath.Peek())
				if st.Ctx == nil || ws == nil || target == nil || newP == "" {
					return
				}
				state.RunTask(st, "repo-relink", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.RelinkRepo(ctx, ws.ID, target.ID, newP)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					relinkPath.Set("")
					st.RelinkTarget.Set(nil)
					st.CloseDialog()
					st.SelectWorkspace(ws.ID)
				})
			})
		})
	})

	// 5. Edit Repository Nickname
	ui.Dialog(editRepoOpen, func(panel ui.Element) {
		panel.Style(s.Width(420), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("app.sidebar.editRepository")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(func() string {
			if tgt := st.EditRepoTarget.Get(); tgt != nil {
				return tgt.Path
			}
			return ""
		}).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.SingleLine(true))
		ui.TextInput(editNickname).Placeholder(st.Locale.TR("repo.setup.editNicknamePlaceholder"))
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("common.save")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				tgt := st.EditRepoTarget.Peek()
				if st.Ctx == nil || ws == nil || tgt == nil {
					return
				}
				nick := strings.TrimSpace(editNickname.Peek())
				state.RunTask(st, "repo-nick", func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.UpdateRepoNickname(ctx, ws.ID, tgt.ID, &nick)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					st.EditRepoTarget.Set(nil)
					st.CloseDialog()
					st.SelectWorkspace(ws.ID)
				})
			})
		})
	})

	// 6. Reset Commit Mode Picker (Soft / Mixed / Hard)
	ui.Dialog(resetOpen, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Dynamic(func() {
			sha := st.ResetCommitTarget.Get()
			short := sha
			if len(short) > 8 {
				short = short[:8]
			}
			repoName := ""
			if repo := st.ActiveRepoReactive(); repo != nil {
				repoName = repo.Path
			}
			_ = repoName
			ui.Text(st.Locale.TR("commits.reset.confirmTitle", i18n.P("name", "HEAD"), i18n.P("oid", short))).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			ui.RadioGroup(func() {
				ui.Radio(resetMode, "soft", st.Locale.R("commits.reset.softOption"))
				ui.Radio(resetMode, "mixed", st.Locale.R("commits.reset.mixedOption"))
				ui.Radio(resetMode, "hard", st.Locale.R("commits.reset.hardOption"))
			})
		})
		ui.Show(func() bool { return resetMode.Get() == "hard" }, func() {
			ui.Text(st.Locale.TR("commits.reset.confirmDescription")).
				Style(kit.MutedSmall, s.TextColor(s.Palette.Danger))
		})
		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("commits.reset.confirm")).OnClick(func() {
				ws := st.ActiveWorkspace.Peek()
				repo := st.ActiveRepo()
				oid := st.ResetCommitTarget.Peek()
				mode := resetMode.Peek()
				if st.Ctx == nil || ws == nil || repo == nil || oid == "" {
					return
				}
				state.RunMutation(st, repo.ID, func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.ResetCommit(ctx, ws.ID, repo.ID, oid, mode)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
						return
					}
					shortOID := oid
					if len(shortOID) > 8 {
						shortOID = shortOID[:8]
					}
					st.ResetCommitTarget.Set("")
					st.CloseDialog()
					st.RefreshActiveRepo()
					ui.Current().Toast(st.Locale.T("commits.reset.done", i18n.P("oid", shortOID)))
				})
			})
		})
	})

	for _, sig := range []*ui.Signal[bool]{addOpen, initOpen, cloneOpen, relinkOpen, editRepoOpen, resetOpen} {
		sigCopy := sig
		ui.Watch(func() bool { return sigCopy.Get() }, func(v, prev bool) {
			if prev && !v {
				st.CloseDialog()
			}
		})
	}
}

func detectCloneProtocol(st *state.AppState, raw string) string {
	u := strings.ToLower(strings.TrimSpace(raw))
	switch {
	case strings.HasPrefix(u, "https://"):
		return "HTTPS"
	case strings.HasPrefix(u, "http://"):
		return "HTTP"
	case strings.HasPrefix(u, "ssh://") || strings.Contains(u, "@") && strings.Contains(u, ":"):
		return "SSH"
	case strings.HasPrefix(u, "file://") || strings.HasPrefix(u, "/"):
		return st.Locale.R("branches.list.localGroup")
	default:
		return ""
	}
}
