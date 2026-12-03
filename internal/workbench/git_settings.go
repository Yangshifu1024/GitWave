package workbench

import (
	"context"
	"errors"
	"time"

	"gitwave.work/internal/gittool"
	"gitwave.work/internal/workspace"

	"github.com/nsgo-dev/nsgo/core"
)

type gitStatus struct {
	path, version, problem string
}

func (w *workbench) detectGit(reload bool) {
	if w.gitChecking.Get() {
		return
	}
	repositoryContext := w.repoCtx
	w.gitChecking.Set(true)
	go func() {
		ctx, cancel := context.WithTimeout(w.appCtx, 5*time.Second)
		defer cancel()
		path, err := gittool.Git()
		status := gitStatus{path: path}
		if err == nil {
			status.version, err = gittool.GitVersion(ctx, path)
		}
		if errors.Is(err, gittool.ErrGitNotFound) {
			status.problem = w.tr("Git was not found. Install Git or choose its executable in Settings.",
				"未找到 Git。请安装 Git，或在设置中选择 Git 可执行文件。")
		} else if err != nil {
			status.problem = err.Error()
		}
		w.cx.Post(func() {
			if w.appCtx.Err() != nil {
				return
			}
			w.gitStatus.Set(status)
			w.gitChecking.Set(false)
			if path := w.path.Get(); reload && err == nil && w.repoCtx == repositoryContext &&
				w.core == nil && w.canSync() {
				w.open(path)
			}
		})
	}()
}

func (w *workbench) gitInstallURL() string {
	switch w.cx.Env().OS() {
	case core.OSWindows:
		return "https://git-scm.com/install/windows"
	case core.OSMacOS:
		return "https://git-scm.com/install/mac"
	case core.OSLinux:
		return "https://git-scm.com/install/linux"
	}
	return "https://git-scm.com/install"
}

func (w *workbench) gitSetupBanner(chrome palette) core.Node {
	return core.Show{When: func() bool { return w.gitStatus.Get().problem != "" }, Then: func(*core.Scope) core.Node {
		install := action(chrome, w.tr("Install Git", "安装 Git"), func() { w.cx.OpenURL(w.gitInstallURL(), nil) })
		setup := action(chrome, w.tr("Set up Git", "设置 Git"), w.openRefreshSettings)
		return core.View{TestID: "git-setup-banner", Style: core.Style{Direction: core.Row, Wrap: core.Wrap,
			AlignItems: core.AlignCenter, Padding: core.All(8), Gap: 8, Background: chrome.warning.Faded(.12)},
			Children: []core.Node{
				chrome.label(w.tr("Git is required to open repositories.", "打开仓库需要 Git。"), chrome.text, 12),
				install, setup,
			}}
	}}
}

func (w *workbench) gitSettings(chrome settingsTheme) core.Node {
	busy := func() bool {
		return w.gitChecking.Get() || w.desktopPrefsBusy.Get() || w.workspaceBlocked() ||
			w.currentChangesWrite().pending || w.fetch.running.Get() != nil
	}
	choose := chrome.action(w.tr("Choose Git executable…", "选择 Git 可执行文件…"), func() { w.pickGitExecutable() })
	choose.TestID, choose.Disabled = "settings-git-choose", busy
	detect := chrome.action(w.tr("Detect again", "重新检测"), func() { w.detectGit(true) })
	detect.TestID, detect.Disabled = "settings-git-detect", busy
	automatic := chrome.action(w.tr("Use automatic detection", "使用自动检测"), func() { w.saveGitPath("") })
	automatic.TestID, automatic.Disabled = "settings-git-auto", busy
	install := chrome.action(w.tr("Install Git", "安装 Git"), func() { w.cx.OpenURL(w.gitInstallURL(), nil) })
	install.TestID = "settings-git-install"
	return core.View{TestID: "settings-git", Style: core.Style{Gap: 6}, Children: []core.Node{
		chrome.label(w.tr("Git executable", "Git 可执行文件"), chrome.text, 12),
		chrome.hint(w.tr("Changes apply when opening a repository.", "更改将在打开仓库时生效。")),
		core.Text{TestID: "settings-git-version", ContentFunc: func() string {
			if w.gitChecking.Get() {
				return w.tr("Detecting Git…", "正在检测 Git…")
			}
			if version := w.gitStatus.Get().version; version != "" {
				mode := w.tr("Automatically detected", "自动检测")
				if w.desktopPrefs.Get().GitPath != "" {
					mode = w.tr("Manually selected", "手动选择")
				}
				return mode + " · Git " + version
			}
			return ""
		}, Style: core.Style{FontSize: chrome.uiSize(12)}},
		core.Text{TestID: "settings-git-path", Selectable: core.SelectableOn, ContentFunc: func() string {
			if path := w.gitStatus.Get().path; path != "" {
				return path
			}
			return w.desktopPrefs.Get().GitPath
		}, Style: core.Style{FontSize: chrome.uiSize(12)}},
		core.Show{When: func() bool { return w.gitStatus.Get().problem != "" }, Then: func(*core.Scope) core.Node {
			return core.View{Children: []core.Node{
				core.Text{Role: core.RoleAlert, ContentFunc: func() string { return w.gitStatus.Get().problem },
					Style: core.Style{FontSize: chrome.uiSize(12)}},
				core.Dynamic(func(*core.Scope) core.Node {
					switch w.cx.Env().OS() {
					case core.OSMacOS:
						return chrome.hint("xcode-select --install")
					case core.OSLinux:
						return chrome.hint(w.tr("Install Git using your distribution’s package manager.", "使用当前发行版的软件包管理器安装 Git。"))
					default:
						return core.View{}
					}
				}),
				install,
			}}
		}},
		core.View{Style: core.Style{Direction: core.Row, Wrap: core.Wrap, Gap: 6}, Children: []core.Node{
			choose, detect,
			core.Show{When: func() bool { return w.desktopPrefs.Get().GitPath != "" },
				Then: func(*core.Scope) core.Node { return automatic }},
		}},
	}}
}

func (w *workbench) pickGitExecutable() {
	w.cx.PickFiles(core.PickFilesOptions{Title: w.tr("Choose the Git executable", "选择 Git 可执行文件")}, func(files []core.File, err error) {
		if err != nil {
			w.desktopPrefsErr.Set(err.Error())
			return
		}
		if len(files) != 1 || w.gitChecking.Get() {
			return
		}
		path := files[0].Path
		w.gitChecking.Set(true)
		go func() {
			ctx, cancel := context.WithTimeout(w.appCtx, 5*time.Second)
			defer cancel()
			_, err := gittool.GitVersion(ctx, path)
			w.cx.Post(func() {
				w.gitChecking.Set(false)
				if w.appCtx.Err() != nil {
					return
				}
				if err != nil {
					w.desktopPrefsErr.Set(err.Error())
					return
				}
				w.saveGitPath(path)
			})
		}()
	})
}

func (w *workbench) saveGitPath(path string) {
	w.saveDesktopPreference(workspace.GitPathPreference, path)
}
