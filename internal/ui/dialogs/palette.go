package dialogs

import (
	"context"
	"fmt"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/command"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/settings"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// CommandPalette mounts MyGo's searchable ui/command palette upgraded with:
// 1. Grouped Application Commands (including standalone Repo Tools)
// 2. Workspace Switcher & Active Workspace Repository Switcher entries
// 3. Inline debounced Repository Commit History Search results
// 4. "Ask AI" natural-language intent execution via Preview-Before-Send.
func CommandPalette(st *state.AppState) {
	pal := command.NewState()
	commitMatches := ui.NewSignalFunc([]domain.CommitSummary(nil), nil)

	ui.Watch(func() bool { return st.CommandPalette.Get() }, func(v, _ bool) {
		pal.Open.Set(v)
		if !v {
			commitMatches.Set(nil)
		}
	})
	ui.Watch(func() bool { return pal.Open.Get() }, func(v, _ bool) {
		if st.CommandPalette.Peek() != v {
			st.CommandPalette.Set(v)
		}
	})

	// Debounced commit history search inside the command palette
	var searchMu sync.Mutex
	var searchTimer *time.Timer
	ui.Watch(func() string { return pal.Query.Get() }, func(q, prev string) {
		if q == prev {
			return
		}
		trimmed := strings.TrimSpace(q)
		if trimmed == "" || !pal.Open.Peek() || st.Ctx == nil {
			commitMatches.Set(nil)
			return
		}
		ws := st.ActiveWorkspace.Peek()
		repo := st.ActiveRepo()
		if ws == nil || repo == nil || repo.Status != domain.RepoStatusActive {
			return
		}
		wsID, repoID := ws.ID, repo.ID
		searchMu.Lock()
		if searchTimer != nil {
			searchTimer.Stop()
		}
		searchTimer = time.AfterFunc(220*time.Millisecond, func() {
			state.RunTask(st, "pal-commits:"+repoID, func(ctx context.Context) ([]domain.CommitSummary, error) {
				return st.Ctx.GetCommitLog(ctx, wsID, repoID, 12, trimmed)
			}, func(commits []domain.CommitSummary, err error) {
				if err == nil {
					commitMatches.Set(commits)
				}
			})
		})
		searchMu.Unlock()
	})

	items := ui.NewMemoFunc(func() []command.Item {
		hasRepo := st.ActiveRepoReactive() != nil
		q := strings.TrimSpace(pal.Query.Get())
		r := st.Locale.R
		var list []command.Item

		catView := r("menu.menus.view")
		catSync := r("commits.sync.group")
		catRepo := r("menu.menus.repository")
		catRepoTools := r("palette.category.repoTools")
		catGitHubAI := r("palette.category.githubAi")
		catWS := r("menu.menus.workspace")
		catAppear := r("settings.sections.appearance")
		catApp := r("palette.category.application")

		list = append(list,
			command.Item{ID: "tab.history", Title: r("app.workbench.history"), Detail: catView, Keywords: "history commits graph", Disabled: !hasRepo},
			command.Item{ID: "tab.changes", Title: r("app.workbench.changes"), Detail: catView, Keywords: "changes diff working copy", Disabled: !hasRepo},
			command.Item{ID: "view.navigator", Title: r("app.workbench.toggleSidebar"), Detail: catView, Keywords: "sidebar navigator"},
			command.Item{ID: "git.stage_all", Title: r("changes.action.stageAll"), Detail: "Git", Keywords: "stage add all", Disabled: !hasRepo},
			command.Item{ID: "git.fetch", Title: r("palette.action.fetch_remotes"), Detail: catSync, Keywords: "fetch sync remote", Disabled: !hasRepo},
			command.Item{ID: "git.pull", Title: r("menu.branch.pull.label") + "…", Detail: catSync, Keywords: "pull sync remote", Disabled: !hasRepo},
			command.Item{ID: "git.push", Title: r("menu.branch.push.label") + "…", Detail: catSync, Keywords: "push sync remote", Disabled: !hasRepo},
			command.Item{ID: "dlg.stash_create", Title: r("changes.stash.saveTitle") + "…", Detail: "Git", Keywords: "stash save create", Disabled: !hasRepo},
			command.Item{ID: "dlg.stashes", Title: r("changes.stash.title") + "…", Detail: "Git", Keywords: "stash list apply pop", Disabled: !hasRepo},
			command.Item{ID: "dlg.tags", Title: r("repo.tags.title") + "…", Detail: "Git", Keywords: "tag release", Disabled: !hasRepo},
			command.Item{ID: "dlg.remotes", Title: r("remotes.title") + "…", Detail: "Git", Keywords: "remote origin url", Disabled: !hasRepo},
			command.Item{ID: "dlg.worktrees", Title: r("repo.worktrees.title") + "…", Detail: "Git", Keywords: "worktree", Disabled: !hasRepo},
			command.Item{ID: "dlg.submodules", Title: r("submodules.title") + "…", Detail: "Git", Keywords: "submodule", Disabled: !hasRepo},
			command.Item{ID: "dlg.hooks", Title: r("repo.hooks.title") + "…", Detail: catRepoTools, Keywords: "hooks pre-commit commit-msg", Disabled: !hasRepo},
			command.Item{ID: "dlg.gitignore", Title: r("repo.gitignore.title") + "…", Detail: catRepoTools, Keywords: "gitignore ignore rules", Disabled: !hasRepo},
			command.Item{ID: "dlg.lfs", Title: r("repo.lfs.title") + "…", Detail: catRepoTools, Keywords: "lfs large files", Disabled: !hasRepo},
			command.Item{ID: "dlg.health", Title: r("app.sidebar.health") + "…", Detail: catRepoTools, Keywords: "health loose objects stale blobs", Disabled: !hasRepo},
			command.Item{ID: "dlg.pr", Title: r("commits.pr.title") + "…", Detail: catGitHubAI, Keywords: "pr pull request", Disabled: !hasRepo},
			command.Item{ID: "ws.create", Title: r("commits.workspace.createTitle") + "…", Detail: catWS, Keywords: "workspace create"},
			command.Item{ID: "ws.transfer", Title: r("workspace.transfer.title") + "…", Detail: catWS, Keywords: "export import workspace"},
			command.Item{ID: "repo.add", Title: r("commits.repo.addLocalTitle") + "…", Detail: catRepo, Keywords: "add open repo"},
			command.Item{ID: "repo.clone", Title: r("commits.repo.cloneTitle") + "…", Detail: catRepo, Keywords: "clone git"},
			command.Item{ID: "repo.init", Title: r("commits.repo.initTitle") + "…", Detail: catRepo, Keywords: "init git"},
			command.Item{ID: "theme.default", Title: r("palette.material.default"), Detail: catAppear, Keywords: "theme default neutral"},
			command.Item{ID: "theme.glass", Title: r("palette.material.glass"), Detail: catAppear, Keywords: "theme glass vibrancy"},
			command.Item{ID: "theme.liquid_glass", Title: r("palette.material.liquidGlass"), Detail: catAppear, Keywords: "theme glass liquid"},
			command.Item{ID: "app.settings", Title: r("palette.command.openSettings") + "…", Detail: r("settings.title"), Keywords: "settings preferences"},
			command.Item{ID: "app.about", Title: r("menu.app.aboutGitWave"), Detail: catApp, Keywords: "about version"},
		)

		for _, ws := range st.Workspaces.Get() {
			list = append(list, command.Item{
				ID:       "switch-ws:" + ws.ID,
				Title:    r("palette.switchWorkspace", i18n.P("name", ws.Name)),
				Detail:   catWS,
				Keywords: "workspace switch " + ws.Name,
			})
		}

		if ws := st.ActiveWorkspace.Get(); ws != nil {
			activeRepoID := st.ActiveRepoID.Get()
			for _, repo := range ws.Repos {
				if repo.ID == "" {
					continue
				}
				label := filepath.Base(repo.Path)
				if repo.Nickname != nil && *repo.Nickname != "" {
					label = *repo.Nickname
				}
				detail := catRepo
				if repo.ID == activeRepoID {
					detail += " · " + r("app.sidebar.currentRepository")
				}
				if repo.Status == domain.RepoStatusMissing {
					detail += " · " + r("workspace.tabs.missing")
				}
				list = append(list, command.Item{
					ID:       "switch-repo:" + repo.ID,
					Title:    r("palette.switchRepository", i18n.P("name", label)),
					Detail:   detail,
					Keywords: strings.TrimSpace(label + " " + filepath.Base(repo.Path) + " " + repo.Path + " repository repo switch"),
				})
			}
		}

		for _, c := range commitMatches.Get() {
			short := c.SHA
			if len(short) > 8 {
				short = short[:8]
			}
			list = append(list, command.Item{
				ID:       "commit:" + c.SHA,
				Title:    c.MessageSummary,
				Detail:   fmt.Sprintf("%s %s · %s", r("app.historyColumns.commit"), short, c.Author),
				Keywords: strings.TrimSpace(q + " " + c.SHA + " " + c.MessageSummary + " " + c.Author),
			})
		}

		if hasRepo && q != "" {
			detailQuery := strings.Join(strings.Fields(q), " ")
			list = append(list, command.Item{
				ID:       "ai.ask_intent",
				Title:    r("palette.askAi"),
				Detail:   r("palette.category.aiIntent") + " · " + detailQuery,
				Keywords: "ai ask natural language " + detailQuery,
			})
		}
		return list
	}, nil)

	command.Palette(pal, items, func(id string) {
		switch id {
		case "ai.ask_intent":
			query := strings.TrimSpace(pal.Query.Peek())
			ws := st.ActiveWorkspace.Peek()
			repo := st.ActiveRepo()
			if st.Ctx == nil || ws == nil || repo == nil || query == "" {
				return
			}
			ai.OpenPreview(st, "palette_intent", func(ctx context.Context) (app.AIPreviewPayload, error) {
				return st.Ctx.BuildPaletteIntentPreview(ctx, ws.ID, repo.ID, query)
			}, st.Locale.T("palette.run"), func(resp string) {
				intent, err := app.ParsePaletteIntent(resp)
				if err != nil {
					st.ShowError(err)
					return
				}
				executePaletteIntent(st, ws.ID, repo.ID, intent)
			})
		case "tab.changes":
			if repo := st.ActiveRepo(); repo != nil {
				st.RepoState(repo.ID).ActiveTab.Set(state.TabChanges)
			}
		case "tab.history":
			if repo := st.ActiveRepo(); repo != nil {
				st.RepoState(repo.ID).ActiveTab.Set(state.TabHistory)
			}
		case "view.navigator":
			st.Layout.NavigatorVisible.Update(func(v bool) bool { return !v })
		case "git.stage_all":
			ws := st.ActiveWorkspace.Peek()
			repo := st.ActiveRepo()
			if st.Ctx != nil && ws != nil && repo != nil {
				state.RunMutation(st, repo.ID, func(ctx context.Context) (struct{}, error) {
					return struct{}{}, st.Ctx.StageAll(ctx, ws.ID, repo.ID)
				}, func(_ struct{}, err error) {
					if err != nil {
						st.ShowError(err)
					}
					st.RefreshActiveRepo()
				})
			}
		case "git.fetch":
			branches.Fetch(st)
		case "git.pull":
			if r := st.ActiveRepo(); r == nil || !st.RepoState(r.ID).SyncRunning.Peek() {
				st.OpenDialog(state.DialogPullOptions)
			}
		case "git.push":
			if r := st.ActiveRepo(); r == nil || !st.RepoState(r.ID).SyncRunning.Peek() {
				st.OpenDialog(state.DialogPushOptions)
			}
		case "dlg.stash_create":
			st.OpenDialog(state.DialogStashCreate)
		case "dlg.stashes":
			st.OpenDialog(state.DialogStashes)
		case "dlg.tags":
			st.OpenDialog(state.DialogTags)
		case "dlg.remotes":
			st.OpenDialog(state.DialogRemotes)
		case "dlg.worktrees":
			st.OpenDialog(state.DialogWorktrees)
		case "dlg.submodules":
			st.OpenDialog(state.DialogSubmodules)
		case "dlg.hooks":
			st.OpenDialog(state.DialogHooks)
		case "dlg.gitignore":
			st.OpenDialog(state.DialogIgnoreRules)
		case "dlg.lfs":
			st.OpenDialog(state.DialogLFS)
		case "dlg.health":
			st.OpenDialog(state.DialogHealth)
		case "dlg.pr":
			st.OpenDialog(state.DialogPRDescription)
		case "ws.create":
			st.OpenDialog(state.DialogCreateWorkspace)
		case "ws.transfer":
			st.OpenDialog(state.DialogWorkspaceTransfer)
		case "repo.add":
			st.OpenDialog(state.DialogAddRepo)
		case "repo.clone":
			st.OpenDialog(state.DialogCloneRepo)
		case "repo.init":
			st.OpenDialog(state.DialogInitRepo)
		case "theme.default":
			st.Theme.Style.Set(theme.StyleDefault)
		case "theme.glass":
			st.Theme.Style.Set(theme.StyleGlass)
		case "theme.liquid_glass":
			st.Theme.Style.Set(theme.StyleLiquidGlass)
		case "app.settings":
			settings.OpenSettingsTab(st, 0)
		case "app.about":
			OpenAboutWindow(st)
		default:
			if strings.HasPrefix(id, "switch-ws:") {
				st.SelectWorkspace(strings.TrimPrefix(id, "switch-ws:"))
			} else if strings.HasPrefix(id, "switch-repo:") {
				st.SelectRepo(strings.TrimPrefix(id, "switch-repo:"))
			} else if strings.HasPrefix(id, "commit:") {
				sha := strings.TrimPrefix(id, "commit:")
				if ws := st.ActiveWorkspace.Peek(); ws != nil {
					if repo := st.ActiveRepo(); repo != nil {
						st.RepoState(repo.ID).ActiveTab.Set(state.TabHistory)
						st.LocateCommit(ws.ID, repo.ID, sha)
					}
				}
			}
		}
	})
}

func executePaletteIntent(st *state.AppState, wsID, repoID string, intent app.PaletteIntent) {
	switch intent.Action {
	case "fetch_remotes":
		branches.Fetch(st)
	case "locate_commit":
		if sha := strings.TrimSpace(intent.Params["sha"]); sha != "" {
			st.RepoState(repoID).ActiveTab.Set(state.TabHistory)
			st.LocateCommit(wsID, repoID, sha)
		}
	case "explain_commit":
		if sha := strings.TrimSpace(intent.Params["sha"]); sha != "" && st.Ctx != nil {
			ai.OpenPreview(st, "commit_explain", func(ctx context.Context) (app.AIPreviewPayload, error) {
				return st.Ctx.BuildCommitExplainPreview(ctx, wsID, repoID, sha)
			}, st.Locale.T("commits.action.copy"), func(resp string) {
				ui.Current().WriteClipboard(resp)
			})
		}
	case "create_branch":
		name := strings.TrimSpace(intent.Params["name"])
		from := strings.TrimSpace(intent.Params["from"])
		if name == "" || st.Ctx == nil {
			return
		}
		state.RunMutation(st, repoID, func(ctx context.Context) (struct{}, error) {
			return struct{}{}, st.Ctx.CreateBranch(ctx, wsID, repoID, name, from, false)
		}, func(_ struct{}, err error) {
			if err != nil {
				st.ShowError(err)
				return
			}
			st.StatusText.Set(st.Locale.T("status.createdBranch", i18n.P("name", name)))
			st.RefreshActiveRepo()
		})
	case "checkout_branch":
		name := strings.TrimSpace(intent.Params["name"])
		if name == "" || st.Ctx == nil {
			return
		}
		state.RunMutation(st, repoID, func(ctx context.Context) (struct{}, error) {
			return struct{}{}, st.Ctx.CheckoutBranch(ctx, wsID, repoID, name, false)
		}, func(_ struct{}, err error) {
			if err != nil {
				st.ShowError(err)
				return
			}
			st.StatusText.Set(st.Locale.T("status.checkedOut", i18n.P("name", name)))
			st.RefreshActiveRepo()
		})
	case "create_tag":
		name := strings.TrimSpace(intent.Params["name"])
		tgt := strings.TrimSpace(intent.Params["sha"])
		if name == "" || st.Ctx == nil {
			return
		}
		state.RunMutation(st, repoID, func(ctx context.Context) (struct{}, error) {
			return struct{}{}, st.Ctx.CreateTag(ctx, wsID, repoID, name, tgt, "", false)
		}, func(_ struct{}, err error) {
			if err != nil {
				st.ShowError(err)
				return
			}
			st.StatusText.Set(st.Locale.T("status.createdTag", i18n.P("name", name)))
			st.RefreshActiveRepo()
		})
	case "stash_changes":
		msg := strings.TrimSpace(intent.Params["message"])
		if st.Ctx == nil {
			return
		}
		state.RunMutation(st, repoID, func(ctx context.Context) (string, error) {
			return st.Ctx.SaveStash(ctx, wsID, repoID, msg, true)
		}, func(_ string, err error) {
			if err != nil {
				st.ShowError(err)
				return
			}
			st.StatusText.Set(st.Locale.T("status.changesStashed"))
			st.RefreshActiveRepo()
		})
	default:
		if intent.Summary != "" {
			ui.Current().Toast(intent.Summary)
		}
	}
}
