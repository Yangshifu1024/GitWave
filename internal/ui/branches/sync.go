package branches

import (
	"context"
	"fmt"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func syncTaskKey(repoID string) string {
	return "sync:" + repoID
}

// Fetch runs an interactive fetch on the active repository (optionally targeting a specific remote).
func Fetch(st *state.AppState, remote ...string) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	rem := ""
	if len(remote) > 0 {
		rem = strings.TrimSpace(remote[0])
	}
	rs := st.RepoState(repo.ID)
	if rs.SyncRunning.Peek() {
		return
	}
	rs.SyncRunning.Set(true)
	rs.SyncOp.Set(state.SyncOpFetch)
	rs.SyncStage.Set(st.Locale.T("status.sync.fetching"))
	st.StatusText.Set(st.Locale.T("status.sync.fetching"))
	st.GitBusy.Set(true)

	state.RunTask(st, syncTaskKey(repo.ID), func(ctx context.Context) (struct{}, error) {
		return struct{}{}, st.Ctx.Fetch(ctx, ws.ID, repo.ID, gitcli.FetchOptions{
			Remote:  rem,
			Prune:   true,
			AskPass: st.HandleAskPass,
			Progress: func(phase string, pct int, _ string) {
				st.Post(func() {
					if !rs.SyncRunning.Peek() || rs.SyncOp.Peek() != state.SyncOpFetch {
						return
					}
					msg := fmt.Sprintf("%s (%d%%)", phase, pct)
					rs.SyncStage.Set(msg)
					st.StatusText.Set(msg)
				})
			},
		})
	}, func(_ struct{}, err error) {
		rs.SyncRunning.Set(false)
		rs.SyncOp.Set(state.SyncOpNone)
		rs.SyncStage.Set("")
		st.GitBusy.Set(false)
		if err != nil {
			st.ShowError(err)
			return
		}
		st.StatusText.Set(st.Locale.T("status.fetchComplete"))
		st.RefreshActiveRepo()
	})
}

// PullWithOptions runs an interactive pull using explicit remote/branch/rebase/auto-stash choices.
func PullWithOptions(st *state.AppState, remote, branch string, rebaseMode, autoStash bool) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	rs := st.RepoState(repo.ID)
	if rs.SyncRunning.Peek() {
		return
	}
	rs.SyncRunning.Set(true)
	rs.SyncOp.Set(state.SyncOpPull)
	rs.SyncStage.Set(st.Locale.T("status.sync.pulling"))
	st.StatusText.Set(st.Locale.T("status.sync.pulling"))
	st.GitBusy.Set(true)

	state.RunTask(st, syncTaskKey(repo.ID), func(ctx context.Context) (struct{}, error) {
		return struct{}{}, st.Ctx.Pull(ctx, ws.ID, repo.ID, gitcli.PullOptions{
			Remote:    remote,
			Branch:    branch,
			Rebase:    rebaseMode,
			AutoStash: autoStash,
			AskPass:   st.HandleAskPass,
			Progress: func(phase string, pct int, _ string) {
				st.Post(func() {
					if !rs.SyncRunning.Peek() || rs.SyncOp.Peek() != state.SyncOpPull {
						return
					}
					msg := fmt.Sprintf("%s (%d%%)", phase, pct)
					rs.SyncStage.Set(msg)
					st.StatusText.Set(msg)
				})
			},
		})
	}, func(_ struct{}, err error) {
		rs.SyncRunning.Set(false)
		rs.SyncOp.Set(state.SyncOpNone)
		rs.SyncStage.Set("")
		st.GitBusy.Set(false)
		if err != nil {
			st.ShowError(err)
			return
		}
		st.StatusText.Set(st.Locale.T("status.sync.completed", i18n.P("operation", st.Locale.T("commits.sync.pull"))))
		st.RefreshActiveRepo()
	})
}

// Pull runs an interactive pull on the active repository.
func Pull(st *state.AppState, rebaseMode, autoStash bool) {
	PullWithOptions(st, "", "", rebaseMode, autoStash)
}

// PushWithOptions runs an interactive push using explicit remote/branch/tags/force choices.
func PushWithOptions(st *state.AppState, remote, branch string, pushTags, forceWithLease bool) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil {
		return
	}
	rs := st.RepoState(repo.ID)
	if rs.SyncRunning.Peek() {
		return
	}
	rs.SyncRunning.Set(true)
	rs.SyncOp.Set(state.SyncOpPush)
	pushMsg := st.Locale.T("status.sync.pushing", i18n.P("remote", remote))
	rs.SyncStage.Set(pushMsg)
	st.StatusText.Set(pushMsg)
	st.GitBusy.Set(true)

	state.RunTask(st, syncTaskKey(repo.ID), func(ctx context.Context) (gitcli.PushOutcome, error) {
		return st.Ctx.Push(ctx, ws.ID, repo.ID, gitcli.PushOptions{
			Remote:         remote,
			Branch:         branch,
			FollowTags:     pushTags,
			ForceWithLease: forceWithLease,
			SetUpstream:    true,
			AskPass:        st.HandleAskPass,
			Progress: func(phase string, pct int, _ string) {
				st.Post(func() {
					if !rs.SyncRunning.Peek() || rs.SyncOp.Peek() != state.SyncOpPush {
						return
					}
					msg := fmt.Sprintf("%s (%d%%)", phase, pct)
					rs.SyncStage.Set(msg)
					st.StatusText.Set(msg)
				})
			},
		})
	}, func(_ gitcli.PushOutcome, err error) {
		rs.SyncRunning.Set(false)
		rs.SyncOp.Set(state.SyncOpNone)
		rs.SyncStage.Set("")
		st.GitBusy.Set(false)
		if err != nil {
			st.ShowError(err)
			return
		}
		st.StatusText.Set(st.Locale.T("status.sync.completed", i18n.P("operation", st.Locale.T("commits.sync.push"))))
		st.RefreshActiveRepo()
	})
}

// Push runs an interactive push on the active repository.
func Push(st *state.AppState, forceWithLease bool) {
	PushWithOptions(st, "", "", false, forceWithLease)
}

// PullOptionsDialog renders the 480px modal matching legacy Rust Pull options dialog.
func PullOptionsDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	remote := ui.NewSignal("origin")
	branch := ui.NewSignal("")
	rebaseMode := ui.NewSignal(false)
	autoStash := ui.NewSignal(false)

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogPullOptions }, func(v, _ bool) {
		if v {
			if repo := st.ActiveRepo(); repo != nil {
				rs := st.RepoState(repo.ID)
				rems := rs.Remotes.Peek()
				if len(rems) > 0 {
					remote.Set(rems[0].Name)
				}
				for _, b := range rs.Branches.Peek() {
					if b.IsCurrent {
						branch.Set(b.Name)
						if b.Upstream != nil {
							if parts := strings.SplitN(*b.Upstream, "/", 2); len(parts) == 2 {
								remote.Set(parts[0])
								branch.Set(parts[1])
							}
						}
						break
					}
				}
			}
		}
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("commits.sync.pullTitle")).Style(s.FontSize(15), s.FontWeight(s.Semibold))

		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return
			}
			rs := st.RepoState(repo.ID)
			var remNames []string
			for _, rem := range rs.Remotes.Get() {
				remNames = append(remNames, rem.Name)
			}
			if len(remNames) == 0 {
				remNames = []string{"origin"}
			}
			ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("commits.sync.remote")).Style(kit.MutedSmall, s.Width(80))
				ui.Select(remote, remNames).Style(s.Grow(1))
			})
		})
		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.Text(st.Locale.TR("commits.sync.branch")).Style(kit.MutedSmall, s.Width(80))
			ui.TextInput(branch).Placeholder("main").Style(s.Grow(1))
		})
		ui.Dynamic(func() {
			ui.Checkbox(rebaseMode, st.Locale.R("commits.sync.rebaseInstead"))
			ui.Checkbox(autoStash, st.Locale.R("commits.sync.stashAndReapply"))
		})

		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("commits.sync.pull")).Disabled(func() bool {
				if r := st.ActiveRepoReactive(); r != nil {
					return st.RepoState(r.ID).SyncRunning.Get()
				}
				return false
			}).OnClick(func() {
				rem := strings.TrimSpace(remote.Peek())
				br := strings.TrimSpace(branch.Peek())
				reb := rebaseMode.Peek()
				as := autoStash.Peek()
				st.CloseDialog()
				PullWithOptions(st, rem, br, reb, as)
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogPullOptions {
			st.CloseDialog()
		}
	})
}

// PushOptionsDialog renders the 480px modal matching legacy Rust Push options dialog.
func PushOptionsDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	remote := ui.NewSignal("origin")
	branch := ui.NewSignal("")
	pushTags := ui.NewSignal(false)
	forceWithLease := ui.NewSignal(false)

	ui.Watch(func() bool { return st.ActiveDialog.Get() == state.DialogPushOptions }, func(v, _ bool) {
		if v {
			forceWithLease.Set(false)
			if repo := st.ActiveRepo(); repo != nil {
				rs := st.RepoState(repo.ID)
				rems := rs.Remotes.Peek()
				if len(rems) > 0 {
					remote.Set(rems[0].Name)
				}
				for _, b := range rs.Branches.Peek() {
					if b.IsCurrent {
						branch.Set(b.Name)
						if b.Upstream != nil {
							if parts := strings.SplitN(*b.Upstream, "/", 2); len(parts) == 2 {
								remote.Set(parts[0])
							}
						}
						break
					}
				}
			}
		}
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(480), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Text(st.Locale.TR("commits.sync.pushTitle")).Style(s.FontSize(15), s.FontWeight(s.Semibold))

		ui.Dynamic(func() {
			repo := st.ActiveRepoReactive()
			if repo == nil {
				return
			}
			rs := st.RepoState(repo.ID)
			var remNames []string
			for _, rem := range rs.Remotes.Get() {
				remNames = append(remNames, rem.Name)
			}
			if len(remNames) == 0 {
				remNames = []string{"origin"}
			}
			ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
				ui.Text(st.Locale.TR("commits.sync.remote")).Style(kit.MutedSmall, s.Width(80))
				ui.Select(remote, remNames).Style(s.Grow(1))
			})
		})
		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.Text(st.Locale.TR("commits.sync.branch")).Style(kit.MutedSmall, s.Width(80))
			ui.TextInput(branch).Placeholder("main").Style(s.Grow(1))
		})
		ui.Dynamic(func() {
			ui.Checkbox(pushTags, st.Locale.R("commits.sync.pushCommitTags"))
			ui.Checkbox(forceWithLease, st.Locale.R("commits.sync.forcePush"))
		})
		ui.Show(forceWithLease, func() {
			ui.Text(st.Locale.TR("commits.sync.forcePushWarning")).
				Style(kit.MutedSmall, s.TextColor(s.Palette.Warning))
		})

		ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
			ui.Button(st.Locale.TR("common.cancel")).OnClick(func() { st.CloseDialog() })
			ui.PrimaryButton(st.Locale.TR("commits.sync.push")).Disabled(func() bool {
				if r := st.ActiveRepoReactive(); r != nil {
					return st.RepoState(r.ID).SyncRunning.Get()
				}
				return false
			}).OnClick(func() {
				rem := strings.TrimSpace(remote.Peek())
				br := strings.TrimSpace(branch.Peek())
				tags := pushTags.Peek()
				fwl := forceWithLease.Peek()
				st.CloseDialog()
				PushWithOptions(st, rem, br, tags, fwl)
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogPushOptions {
			st.CloseDialog()
		}
	})
}

// CancelSync cancels any in-flight Fetch/Pull/Push for the active repository.
func CancelSync(st *state.AppState) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st == nil || ws == nil || repo == nil {
		return
	}
	st.CancelTask(syncTaskKey(repo.ID))
	if st.Ctx != nil {
		st.Ctx.CancelSync(ws.ID, repo.ID)
	}
	rs := st.RepoState(repo.ID)
	rs.SyncRunning.Set(false)
	rs.SyncOp.Set(state.SyncOpNone)
	rs.SyncStage.Set(st.Locale.T("status.sync.cancelled"))
	st.StatusText.Set(st.Locale.T("status.sync.cancelled"))
	st.GitBusy.Set(false)
}

// AskpassDialog renders the modal prompt for GIT_ASKPASS credential/passphrase requests.
func AskpassDialog(st *state.AppState) {
	open := ui.NewSignal(false)
	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogAskpass && st.AskpassPrompt.Get() != nil
	}, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(420), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Dynamic(func() {
			req := st.AskpassPrompt.Get()
			if req == nil {
				return
			}
			ui.Text(st.Locale.TR("common.authPrompt.title")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
			if req.RemoteName != "" {
				ui.Text(st.Locale.R("commits.sync.remote") + ": " + req.RemoteName).Style(kit.MutedSmall)
			}
			ui.Text(req.Prompt).Style(s.FontSize(12))

			submit := func() {
				val := req.Secret.Peek()
				st.AskpassPrompt.Set(nil)
				st.CloseDialog()
				select {
				case req.Reply <- struct {
					Value string
					Err   error
				}{Value: val}:
				default:
				}
			}
			cancel := func() {
				st.AskpassPrompt.Set(nil)
				st.CloseDialog()
				select {
				case req.Reply <- struct {
					Value string
					Err   error
				}{Err: context.Canceled}:
				default:
				}
			}

			ui.TextInput(req.Secret).Password(req.IsSecret).OnSubmit(submit)
			ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
				ui.Button(st.Locale.TR("common.cancel")).OnClick(cancel)
				ui.PrimaryButton(st.Locale.TR("common.confirm")).OnClick(submit)
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogAskpass {
			if req := st.AskpassPrompt.Peek(); req != nil {
				st.AskpassPrompt.Set(nil)
				select {
				case req.Reply <- struct {
					Value string
					Err   error
				}{Err: context.Canceled}:
				default:
				}
			}
			st.CloseDialog()
		}
	})
}
