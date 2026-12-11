package workbench

import (
	"context"
	"runtime"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/branches"
	"github.com/Yangshifu1024/GitWave/internal/ui/dialogs"
	"github.com/Yangshifu1024/GitWave/internal/ui/settings"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func isActiveRepoSyncing(st *state.AppState) bool {
	if st == nil {
		return false
	}
	if r := st.ActiveRepo(); r != nil {
		return st.RepoState(r.ID).SyncRunning.Peek()
	}
	return false
}

// ApplyAppMenu builds and installs the native desktop application menu bar via mygo.App.SetMenu.
func ApplyAppMenu(st *state.AppState) {
	if st == nil {
		return
	}
	hasWS := st.ActiveWorkspace.Peek() != nil
	hasRepo := st.ActiveRepo() != nil
	t := st.Locale.T

	openTab := func(tab state.WorkbenchTab) {
		if repo := st.ActiveRepo(); repo != nil {
			st.RepoState(repo.ID).ActiveTab.Set(tab)
		}
	}

	items := []*mygo.MenuItem{
		{
			Label: "GitWave",
			Submenu: []*mygo.MenuItem{
				{
					Label: t("menu.app.aboutGitWave"),
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { dialogs.OpenAboutWindow(st) }) },
				},
				{
					Label:    t("settings.general.checkForUpdates") + "…",
					Disabled: st.OnCheckForUpdates == nil,
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						if st.OnCheckForUpdates != nil {
							st.OnCheckForUpdates()
						}
					},
				},
				mygo.Separator(),
				{
					Label:       t("menu.app.settings"),
					Accelerator: "CmdOrCtrl+Comma",
					Click:       func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { settings.OpenSettingsTab(st, 0) }) },
				},
				mygo.Separator(),
				{Role: mygo.RoleHide},
				{Role: mygo.RoleHideOthers},
				{Role: mygo.RoleUnhide},
				mygo.Separator(),
				{Role: mygo.RoleQuit},
			},
		},
		{Label: t("menu.menus.edit"), Submenu: []*mygo.MenuItem{
			{Role: mygo.RoleUndo}, {Role: mygo.RoleRedo}, mygo.Separator(),
			{Role: mygo.RoleCut}, {Role: mygo.RoleCopy}, {Role: mygo.RolePaste}, {Role: mygo.RolePasteAndMatchStyle}, {Role: mygo.RoleDelete}, {Role: mygo.RoleSelectAll}, mygo.Separator(),
			{Label: t("menu.undo.action"), Disabled: !hasRepo, Click: func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { openUndo(st, false, nil) }) }},
			{Label: t("menu.undo.redo"), Disabled: !hasRepo, Click: func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { openUndo(st, true, nil) }) }},
		}},
		{
			Label: t("menu.menus.workspace"),
			Submenu: []*mygo.MenuItem{
				{
					Label: t("commits.workspace.createTitle") + "…",
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogCreateWorkspace) }) },
				},
				{
					Label:    t("menu.workspace.rename.text") + "…",
					Disabled: !hasWS,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogRenameWorkspace) }) },
				},
				{
					Label: t("workspace.transfer.title") + "…",
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						st.Post(func() { st.OpenDialog(state.DialogWorkspaceTransfer) })
					},
				},
				mygo.Separator(),
				{
					Label:    t("menu.workspace.delete.text") + "…",
					Disabled: !hasWS,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogDeleteWorkspace) }) },
				},
			},
		},
		{
			Label: t("menu.menus.repository"),
			Submenu: []*mygo.MenuItem{
				{
					Label:    t("commits.repo.addLocalTitle") + "…",
					Disabled: !hasWS,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogAddRepo) }) },
				},
				{
					Label:    t("commits.repo.initTitle") + "…",
					Disabled: !hasWS,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogInitRepo) }) },
				},
				{
					Label:    t("commits.repo.cloneTitle") + "…",
					Disabled: !hasWS,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogCloneRepo) }) },
				},
				mygo.Separator(),
				{
					Label:       t("common.refresh"),
					Accelerator: "CmdOrCtrl+R",
					Disabled:    !hasRepo,
					Click:       func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.RefreshActiveRepo() }) },
				},
				{
					Label:    t("menu.repository.openFolder"),
					Disabled: !hasRepo || st.Ctx == nil || !st.Ctx.HasExternalTools(),
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						if repo := st.ActiveRepo(); repo != nil && st.Ctx != nil && st.Ctx.HasExternalTools() {
							_ = st.Ctx.OpenInFileManager(repo.Path)
						}
					},
				},
				{
					Label:    t("menu.repository.openTerminal"),
					Disabled: !hasRepo || st.Ctx == nil || !st.Ctx.HasExternalTools(),
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						st.Post(func() {
							if repo := st.ActiveRepo(); repo != nil {
								openPreferredExternalTool(st, repo.Path, true)
							}
						})
					},
				},
				{
					Label:    t("menu.repository.openEditor"),
					Disabled: !hasRepo || st.Ctx == nil || !st.Ctx.HasExternalTools(),
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						st.Post(func() {
							if repo := st.ActiveRepo(); repo != nil {
								openPreferredExternalTool(st, repo.Path, false)
							}
						})
					},
				},
				mygo.Separator(),
				{
					Label:    t("app.sidebar.health") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogHealth) }) },
				},
				{
					Label:    t("repo.hooks.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogHooks) }) },
				},
				{
					Label:    t("repo.gitignore.rules") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogIgnoreRules) }) },
				},
				{
					Label:    t("repo.lfs.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogLFS) }) },
				},
				{
					Label:    t("commits.pr.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogPRDescription) }) },
				},
			},
		},
		{
			Label: t("menu.menus.branch"),
			Submenu: []*mygo.MenuItem{
				{
					Label:    t("menu.repository.fetch.label"),
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { branches.Fetch(st) }) },
				},
				{
					Label:    t("menu.branch.pull.label") + "…",
					Disabled: !hasRepo,
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						st.Post(func() {
							if !isActiveRepoSyncing(st) {
								st.OpenDialog(state.DialogPullOptions)
							}
						})
					},
				},
				{
					Label:    t("menu.branch.push.label") + "…",
					Disabled: !hasRepo,
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						st.Post(func() {
							if !isActiveRepoSyncing(st) {
								st.OpenDialog(state.DialogPushOptions)
							}
						})
					},
				},
				mygo.Separator(),
				{
					Label:    t("changes.stash.saveTitle") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogStashCreate) }) },
				},
				{
					Label:    t("changes.stash.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogStashes) }) },
				},
				{
					Label:    t("repo.tags.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogTags) }) },
				},
				{
					Label:    t("remotes.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogRemotes) }) },
				},
				{
					Label:    t("repo.worktrees.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogWorktrees) }) },
				},
				{
					Label:    t("submodules.title") + "…",
					Disabled: !hasRepo,
					Click:    func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { st.OpenDialog(state.DialogSubmodules) }) },
				},
			},
		},
		{
			Label: t("menu.menus.view"),
			Submenu: []*mygo.MenuItem{
				{
					Label:       t("app.workbench.history"),
					Accelerator: "CmdOrCtrl+1",
					Disabled:    !hasRepo,
					Click:       func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { openTab(state.TabHistory) }) },
				},
				{
					Label:       t("app.workbench.changes"),
					Accelerator: "CmdOrCtrl+2",
					Disabled:    !hasRepo,
					Click:       func(_ *mygo.MenuItem, _ *mygo.Window) { st.Post(func() { openTab(state.TabChanges) }) },
				},
				mygo.Separator(),
				{
					Label:       t("app.workbench.toggleSidebar"),
					Accelerator: "CmdOrCtrl+B",
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						st.Post(func() { st.Layout.NavigatorVisible.Update(func(v bool) bool { return !v }) })
					},
				},
				mygo.Separator(),
				{
					Label:       t("menu.view.commandPalette"),
					Accelerator: "CmdOrCtrl+K",
					Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
						st.Post(func() { st.CommandPalette.Update(func(v bool) bool { return !v }) })
					},
				},
			},
		},
	}

	mygo.App.SetMenu(mygo.NewMenu(items))
}

// TitleBarMenus renders inline File/Workspace/Repository/Branch menus on non-macOS desktops
// where the native menu bar lives in the window rather than system top bar.
func TitleBarMenus(st *state.AppState) {
	if runtime.GOOS == "darwin" {
		return
	}

	ui.Dynamic(func() {
		_ = st.Locale.Locale.Get()
		hasWS := st.ActiveWorkspace.Get() != nil
		hasRepo := st.ActiveRepoReactive() != nil
		t := st.Locale.T

		ui.Row().Style(s.Gap(2), s.Align(s.Center)).Children(func() {
			ui.MenuButton(st.Locale.R("menu.menus.edit"), func(m *ui.Menu) {
				m.Item(t("menu.undo.action")).Disabled(!hasRepo).OnClick(func() { openUndo(st, false, nil) })
				m.Item(t("menu.undo.redo")).Disabled(!hasRepo).OnClick(func() { openUndo(st, true, nil) })
			})
			ui.MenuButton(st.Locale.R("menu.menus.workspace"), func(m *ui.Menu) {
				m.Item(t("commits.workspace.createTitle") + "…").OnClick(func() { st.OpenDialog(state.DialogCreateWorkspace) })
				m.Item(t("menu.workspace.rename.text") + "…").Disabled(!hasWS).OnClick(func() { st.OpenDialog(state.DialogRenameWorkspace) })
				m.Item(t("workspace.transfer.title") + "…").OnClick(func() { st.OpenDialog(state.DialogWorkspaceTransfer) })
				m.Separator()
				m.Item(t("menu.file.settings.label") + "…").OnClick(func() { settings.OpenSettingsTab(st, 0) })
				m.Item(t("menu.app.aboutGitWave")).OnClick(func() { dialogs.OpenAboutWindow(st) })
			})
			ui.MenuButton(st.Locale.R("menu.menus.repository"), func(m *ui.Menu) {
				m.Item(t("commits.repo.addLocalTitle") + "…").Disabled(!hasWS).OnClick(func() { st.OpenDialog(state.DialogAddRepo) })
				m.Item(t("commits.repo.initTitle") + "…").Disabled(!hasWS).OnClick(func() { st.OpenDialog(state.DialogInitRepo) })
				m.Item(t("commits.repo.cloneTitle") + "…").Disabled(!hasWS).OnClick(func() { st.OpenDialog(state.DialogCloneRepo) })
				m.Separator()
				m.Item(t("app.sidebar.health") + "…").Disabled(!hasRepo).OnClick(func() { st.OpenDialog(state.DialogHealth) })
				m.Item(t("repo.hooks.title") + "…").Disabled(!hasRepo).OnClick(func() { st.OpenDialog(state.DialogHooks) })
				m.Item(t("repo.gitignore.rules") + "…").Disabled(!hasRepo).OnClick(func() { st.OpenDialog(state.DialogIgnoreRules) })
				m.Item(t("repo.lfs.title") + "…").Disabled(!hasRepo).OnClick(func() { st.OpenDialog(state.DialogLFS) })
				m.Item(t("commits.pr.title") + "…").Disabled(!hasRepo).OnClick(func() { st.OpenDialog(state.DialogPRDescription) })
			})
			ui.MenuButton(st.Locale.R("menu.menus.branch"), func(m *ui.Menu) {
				syncing := isActiveRepoSyncing(st)
				m.Item(t("menu.repository.fetch.label")).Disabled(!hasRepo || syncing).OnClick(func() { branches.Fetch(st) })
				m.Item(t("menu.branch.pull.label") + "…").Disabled(!hasRepo || syncing).OnClick(func() { st.OpenDialog(state.DialogPullOptions) })
				m.Item(t("menu.branch.push.label") + "…").Disabled(!hasRepo || syncing).OnClick(func() { st.OpenDialog(state.DialogPushOptions) })
				m.Separator()
				m.Item(t("menu.view.commandPalette")).OnClick(func() { st.CommandPalette.Set(true) })
			})
		})
	})
	_ = context.Background()
}
