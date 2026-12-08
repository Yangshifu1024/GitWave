package rebase

import (
	"context"
	"fmt"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

var rebaseActions = []string{
	string(gitcli.IRebasePick),
	string(gitcli.IRebaseReword),
	string(gitcli.IRebaseEdit),
	string(gitcli.IRebaseSquash),
	string(gitcli.IRebaseFixup),
	string(gitcli.IRebaseDrop),
}

// OpenInteractiveRebase loads commits from baseSHA..HEAD and opens DialogInteractiveRebase.
func OpenInteractiveRebase(st *state.AppState, baseSHA string) {
	openRebasePlan(st, baseSHA, false)
}

// OpenApplyAllFixups locates the oldest commit targeted by a fixup!/squash! commit (or falls back
// to upstream) and opens Interactive Rebase with --autosquash enabled.
func OpenApplyAllFixups(st *state.AppState) {
	repo := st.ActiveRepo()
	if repo == nil {
		return
	}
	rs := st.RepoState(repo.ID)
	commits := rs.Commits.Peek()
	if len(commits) == 0 {
		return
	}

	// Collect subjects referenced by fixup!/squash! commits.
	targets := make(map[string]bool)
	for _, c := range commits {
		if _, subj, ok := gitcli.AutosquashPrefix(c.MessageSummary); ok {
			targets[subj] = true
		}
	}

	oldestIdx := -1
	for i := len(commits) - 1; i >= 0; i-- {
		sum := strings.TrimSpace(commits[i].MessageSummary)
		if targets[sum] {
			oldestIdx = i
			break
		}
	}
	var baseSHA string
	if oldestIdx >= 0 && len(commits[oldestIdx].Parents) > 0 {
		baseSHA = commits[oldestIdx].Parents[0]
	} else {
		// Fall back to parent of oldest loaded fixup commit
		for i := len(commits) - 1; i >= 0; i-- {
			if _, _, ok := gitcli.AutosquashPrefix(commits[i].MessageSummary); ok && len(commits[i].Parents) > 0 {
				baseSHA = commits[i].Parents[0]
				break
			}
		}
	}
	if baseSHA == "" {
		return
	}
	openRebasePlan(st, baseSHA, true)
}

func openRebasePlan(st *state.AppState, baseSHA string, defaultAutosquash bool) {
	ws := st.ActiveWorkspace.Peek()
	repo := st.ActiveRepo()
	if st.Ctx == nil || ws == nil || repo == nil || baseSHA == "" {
		return
	}
	rs := st.RepoState(repo.ID)
	dirtyCount := rs.ChangeCount()
	hasPushed := computeHasPushedWarning(rs, baseSHA)

	wsID, repoID := ws.ID, repo.ID
	type planResult struct {
		todos  []gitcli.InteractiveRebaseTodo
		pushed []string
	}
	state.RunTask(st, "irebase-plan", func(ctx context.Context) (planResult, error) {
		todos, err := st.Ctx.PlanInteractiveRebase(ctx, wsID, repoID, baseSHA)
		if err != nil {
			return planResult{}, err
		}
		pushed, _ := st.Ctx.PushedOIDsInTodos(ctx, wsID, repoID, baseSHA, todos)
		return planResult{todos: todos, pushed: pushed}, nil
	}, func(res planResult, err error) {
		if err != nil {
			st.ShowError(err)
			return
		}
		orig := append([]gitcli.InteractiveRebaseTodo(nil), res.todos...)
		shown := res.todos
		if defaultAutosquash {
			shown = gitcli.AutosquashTodos(orig)
		}
		st.RebasePlan.Set(&state.RebaseSession{
			WorkspaceID: wsID,
			RepoID:      repoID,
			UpstreamSHA: baseSHA,
			Autosquash:  ui.NewSignal(defaultAutosquash),
			OrigItems:   orig,
			Items:       ui.NewSignalFunc(shown, nil),
			Running:     ui.NewSignal(false),
			HasPushed:   len(res.pushed) > 0 || hasPushed,
			DirtyCount:  dirtyCount,
		})
		st.OpenDialog(state.DialogInteractiveRebase)
	})
}

func computeHasPushedWarning(rs *state.RepoUIState, baseSHA string) bool {
	if rs == nil {
		return false
	}
	var ahead int = -1
	for _, b := range rs.Branches.Peek() {
		if b.IsCurrent {
			if b.Upstream != nil && *b.Upstream != "" {
				ahead = int(b.Ahead)
			}
			break
		}
	}
	if ahead < 0 {
		return false
	}
	// If more commits lie in baseSHA..HEAD than ahead of upstream, at least one has been pushed.
	commits := rs.Commits.Peek()
	for idx, c := range commits {
		if c.SHA == baseSHA {
			return idx > ahead
		}
	}
	return false
}

// Dialog renders the interactive rebase editor modal with --autosquash, pushed-commit warning,
// and dirty working-tree pre-check.
func Dialog(st *state.AppState) {
	open := ui.NewSignal(false)
	ui.Watch(func() bool {
		return st.ActiveDialog.Get() == state.DialogInteractiveRebase && st.RebasePlan.Get() != nil
	}, func(v, _ bool) {
		open.Set(v)
	})

	ui.Dialog(open, func(panel ui.Element) {
		panel.Style(s.Width(680), s.MaxHeight(620), s.Padding(16), s.Gap(10), s.Radius(12))
		ui.Dynamic(func() {
			sess := st.RebasePlan.Get()
			if sess == nil {
				return
			}
			if sess.Autosquash == nil {
				sess.Autosquash = ui.NewSignal(false)
			}

			ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween), s.Width(s.Fill)).Children(func() {
				ui.Column().Style(s.Gap(2)).Children(func() {
					ui.Text(st.Locale.TR("branches.menu.interactiveRebase")).Style(s.FontSize(15), s.FontWeight(s.Semibold))
					ui.Text(func() string {
						return fmt.Sprintf("%s · %s", shortOID(sess.UpstreamSHA), st.Locale.R("branches.irebase.hint"))
					}).Style(kit.MutedSmall)
				})
				ui.Dynamic(func() {
					ui.Checkbox(sess.Autosquash, st.Locale.R("branches.irebase.autosquash"))
				})
			})

			ui.Watch(func() bool { return sess.Autosquash.Get() }, func(on, prev bool) {
				if on == prev {
					return
				}
				if on {
					sess.Items.Set(gitcli.AutosquashTodos(sess.OrigItems))
				} else {
					sess.Items.Set(append([]gitcli.InteractiveRebaseTodo(nil), sess.OrigItems...))
				}
			})

			if sess.DirtyCount > 0 {
				dirtyKey := "branches.irebase.dirtyWarning_other"
				if sess.DirtyCount == 1 {
					dirtyKey = "branches.irebase.dirtyWarning_one"
				}
				ui.Row().Style(
					s.Padding(8, 10),
					s.Gap(8),
					s.Align(s.Center),
					s.Radius(6),
					s.Background(s.Palette.Danger.Alpha(0.12)),
					s.BorderWidth(1),
					s.BorderColor(s.Palette.Danger),
				).Children(func() {
					ui.Icon(icons.AlertTriangle).Style(s.Width(14), s.Height(14), s.TextColor(s.Palette.Danger))
					ui.Text(st.Locale.TR(dirtyKey, i18n.P("count", sess.DirtyCount))).
						Style(s.FontSize(12), s.TextColor(s.Palette.Danger), s.Grow(1))
				})
			}

			if sess.HasPushed {
				ui.Row().Style(
					s.Padding(8, 10),
					s.Gap(8),
					s.Align(s.Center),
					s.Radius(6),
					s.Background(s.Palette.Warning.Alpha(0.12)),
					s.BorderWidth(1),
					s.BorderColor(s.Palette.Warning),
				).Children(func() {
					ui.Icon(icons.AlertTriangle).Style(s.Width(14), s.Height(14), s.TextColor(s.Palette.Warning))
					ui.Text(st.Locale.TR("branches.irebase.pushedWarning")).
						Style(s.FontSize(12), s.TextColor(s.Palette.Warning), s.Grow(1))
				})
			}

			ui.List(sess.Items, func(it gitcli.InteractiveRebaseTodo) string { return it.SHA }, func(it gitcli.InteractiveRebaseTodo, r ui.ListRow) {
				initMsg := it.Summary
				if it.NewMessage != nil && *it.NewMessage != "" {
					initMsg = *it.NewMessage
				}
				actionSig := ui.NewSignal(string(it.Action))
				rewordSig := ui.NewSignal(initMsg)
				ui.Watch(func() [2]string {
					return [2]string{actionSig.Get(), rewordSig.Get()}
				}, func(v, _ [2]string) {
					updateTodo(sess.Items, it.SHA, gitcli.InteractiveRebaseAction(v[0]), v[1])
				})

				ui.Row().Style(s.Gap(8), s.Padding(4, 8), s.Align(s.Center), s.Width(s.Fill)).Children(func() {
					ui.Select(actionSig, rebaseActions).Style(s.Width(100))
					ui.Text(shortOID(it.SHA)).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.Width(64))
					ui.Show(func() bool { return actionSig.Get() == string(gitcli.IRebaseReword) }, func() {
						ui.TextInput(rewordSig).Style(s.Grow(1))
					}, func() {
						ui.Text(it.Summary).Style(s.FontSize(12), s.SingleLine(true), s.Grow(1))
					})
					ui.Button("↑").Tooltip(st.Locale.TR("branches.irebase.moveEarlier")).OnClick(func() { MoveRow(sess.Items, it.SHA, -1) })
					ui.Button("↓").Tooltip(st.Locale.TR("branches.irebase.moveLater")).OnClick(func() { MoveRow(sess.Items, it.SHA, 1) })
				})
			}).RowHeight(36).Reorder(func(rows []int, to int) {
				sess.Items.Update(func(cur []gitcli.InteractiveRebaseTodo) []gitcli.InteractiveRebaseTodo {
					return ui.MoveItems(cur, rows, to)
				})
			}).Style(s.Height(300), s.Width(s.Fill), s.BorderWidth(1), s.BorderColor(s.Palette.Border), s.Radius(6))

			ui.Row().Style(s.Gap(8), s.Justify(s.End)).Children(func() {
				ui.Button(st.Locale.TR("common.cancel")).OnClick(func() {
					st.RebasePlan.Set(nil)
					st.CloseDialog()
				})
				ui.PrimaryButton(st.Locale.TR("branches.irebase.start")).Disabled(func() bool {
					return sess.Running.Get() || sess.DirtyCount > 0
				}).OnClick(func() {
					sess.Running.Set(true)
					todos := append([]gitcli.InteractiveRebaseTodo(nil), sess.Items.Peek()...)
					state.RunTask(st, "irebase-exec", func(ctx context.Context) (bool, error) {
						return st.Ctx.ExecuteInteractiveRebase(ctx, sess.WorkspaceID, sess.RepoID, sess.UpstreamSHA, todos)
					}, func(paused bool, err error) {
						sess.Running.Set(false)
						if err != nil {
							st.ShowError(err)
							return
						}
						st.RebasePlan.Set(nil)
						st.CloseDialog()
						st.RefreshActiveRepo()
						if paused {
							ui.Current().Toast(st.Locale.T("branches.irebase.pausedInChanges"))
						} else {
							ui.Current().Toast(st.Locale.T("branches.irebase.completed"))
						}
					})
				})
			})
		})
	})

	ui.Watch(func() bool { return open.Get() }, func(v, prev bool) {
		if prev && !v && st.ActiveDialog.Peek() == state.DialogInteractiveRebase {
			st.CloseDialog()
		}
	})
}

// MoveRow moves the todo item matching sha by delta (-1 up, +1 down).
func MoveRow(items *ui.Signal[[]gitcli.InteractiveRebaseTodo], sha string, delta int) {
	items.Update(func(cur []gitcli.InteractiveRebaseTodo) []gitcli.InteractiveRebaseTodo {
		idx := -1
		for i, item := range cur {
			if item.SHA == sha {
				idx = i
				break
			}
		}
		if idx < 0 {
			return cur
		}
		target := idx + delta
		if target < 0 || target >= len(cur) {
			return cur
		}
		next := append([]gitcli.InteractiveRebaseTodo(nil), cur...)
		next[idx], next[target] = next[target], next[idx]
		return next
	})
}

func updateTodo(items *ui.Signal[[]gitcli.InteractiveRebaseTodo], sha string, action gitcli.InteractiveRebaseAction, subject string) {
	items.Update(func(cur []gitcli.InteractiveRebaseTodo) []gitcli.InteractiveRebaseTodo {
		next := append([]gitcli.InteractiveRebaseTodo(nil), cur...)
		for i := range next {
			if next[i].SHA == sha {
				next[i].Action = action
				if action == gitcli.IRebaseReword {
					msg := subject
					next[i].NewMessage = &msg
				}
				break
			}
		}
		return next
	})
}

// RebaseBanner shows Continue/Skip/Abort controls whenever the active repo is paused in a rebase or merge.
func RebaseBanner(st *state.AppState) {
	ui.Dynamic(func() {
		repo := st.ActiveRepoReactive()
		if repo == nil {
			return
		}
		rs := st.RepoState(repo.ID)
		op := rs.RepoOpState.Get()
		if op != app.RepoStateRebasing && op != app.RepoStateMerging {
			return
		}
		ws := st.ActiveWorkspace.Get()
		wsID := ""
		if ws != nil {
			wsID = ws.ID
		}
		ui.Row().Style(
			s.Padding(6, 12),
			s.Gap(8),
			s.Align(s.Center),
			s.Background(s.Palette.SurfaceHover),
			kit.BorderBottom,
		).Children(func() {
			ui.Text(st.Locale.TR("branches.irebase.bannerInProgress", i18n.P("op", op))).Style(s.Font(theme.DefaultMonoFamily), s.FontSize(12), s.FontWeight(s.Medium), s.Grow(1))
			if op == app.RepoStateRebasing {
				ui.PrimaryButton(st.Locale.TR("branches.irebase.continue")).OnClick(func() {
					state.RunTask(st, "rebase-cont", func(ctx context.Context) (bool, error) {
						return st.Ctx.RebaseContinue(ctx, wsID, repo.ID)
					}, func(_ bool, err error) {
						if err != nil {
							st.ShowError(err)
						}
						st.RefreshActiveRepo()
					})
				})
				ui.Button(st.Locale.TR("branches.irebase.skip")).OnClick(func() {
					state.RunTask(st, "rebase-skip", func(ctx context.Context) (bool, error) {
						return st.Ctx.RebaseSkip(ctx, wsID, repo.ID)
					}, func(_ bool, err error) {
						if err != nil {
							st.ShowError(err)
						}
						st.RefreshActiveRepo()
					})
				})
				ui.Button(st.Locale.TR("branches.irebase.abort")).OnClick(func() {
					state.RunTask(st, "rebase-abort", func(ctx context.Context) (struct{}, error) {
						return struct{}{}, st.Ctx.RebaseAbort(ctx, wsID, repo.ID)
					}, func(_ struct{}, err error) {
						if err != nil {
							st.ShowError(err)
						}
						st.RefreshActiveRepo()
					})
				})
			} else if op == app.RepoStateMerging {
				ui.Button(st.Locale.TR("conflicts.abortMerge")).OnClick(func() {
					state.RunTask(st, "merge-abort", func(ctx context.Context) (struct{}, error) {
						return struct{}{}, st.Ctx.AbortMerge(ctx, wsID, repo.ID)
					}, func(_ struct{}, err error) {
						if err != nil {
							st.ShowError(err)
						}
						st.RefreshActiveRepo()
					})
				})
			}
		})
	})
}

func shortOID(oid string) string {
	if len(oid) > 7 {
		return oid[:7]
	}
	return oid
}
