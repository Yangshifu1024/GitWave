package ui

import (
	"context"
	"runtime"
	"sync"
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/plugins/updater"
	mygoui "github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/assets"
	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/infra/sysmon"
	"github.com/Yangshifu1024/GitWave/internal/ui/dialogs"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/settings"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
	"github.com/Yangshifu1024/GitWave/internal/ui/workbench"
	"github.com/Yangshifu1024/GitWave/internal/version"
)

// Run launches the native MyGo desktop application bound to appCtx.
func Run(appCtx *app.AppContext) error {
	theme.RegisterBundledFonts()

	cat := i18n.NewCatalog("en")
	th := theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12)
	st := state.NewAppState(appCtx, cat, th)
	st.BootstrapPreferences()

	var mainWin *mygo.Window
	var autoMu sync.Mutex
	var autoRefresh *app.AutoRefreshScheduler
	restartAutoRefresh := func(enabled bool, intervalSec int) {
		autoMu.Lock()
		defer autoMu.Unlock()
		if autoRefresh != nil {
			autoRefresh.Stop()
			autoRefresh = nil
		}
		if appCtx == nil || !enabled {
			return
		}
		if intervalSec <= 0 {
			intervalSec = 300
		}
		autoRefresh = app.NewAutoRefreshScheduler(appCtx)
		autoRefresh.Start(time.Duration(intervalSec)*time.Second, func() string {
			if ws := st.ActiveWorkspace.Peek(); ws != nil {
				return ws.ID
			}
			return ""
		}, func(_ domain.WorkspaceFetchSummary) {
			st.Post(func() { st.RefreshActiveRepo() })
		})
	}
	st.OnAutoRefreshChanged = restartAutoRefresh

	mygo.App.SetName("GitWave")
	mygo.App.SetVersion(version.Version)
	mygo.Theme.SetSource(theme.ThemeSourceFor(th.Mode.Peek()))
	mygo.Use(updater.New(updater.Options{
		Icon:                   assets.AppIconPNG,
		DisableAutomaticChecks: !st.AutoUpdateEnabled.Peek(),
	}))
	st.OnCheckForUpdates = updater.CheckForUpdates
	st.OnAutoUpdateChanged = updater.SetAutomaticChecks
	cat.ApplyToApp()

	mygo.App.WhenReady(func() {
		workbench.ApplyAppMenu(st)
		view := func() {
			c := mygoui.Current()
			st.BindUI(c, mainWin)
			mygoui.Effect(func() {
				th.ApplyToWindow(c, mainWin)
			})
			workbench.View(st)()
		}

		mainWin = mygo.NewWindow(mygo.WindowOptions{
			Title:                "GitWave",
			Width:                1200,
			Height:               800,
			MinWidth:             900,
			MinHeight:            600,
			StateKey:             "main",
			TitleBarStyle:        mygo.TitleBarHiddenInset,
			TitleBarHeight:       38,
			TrafficLightPosition: &mygo.Point{X: 13, Y: 13},
			Vibrancy:             theme.VibrancyFor(th.Style.Peek(), runtime.GOOS),
			VibrancyTint:         theme.VibrancyTintFor(th.Style.Peek()),
			Content:              mygoui.View(view),
		})
		st.BindUI(nil, mainWin)
		dialogs.InstallQuitGuard(mainWin, st)
		mainWin.OnClosed(func() {
			dialogs.CloseAboutWindow(st)
			settings.CloseSettingsWindow(st)
		})

		st.CheckGitVersion()
		st.LoadWorkspaces("")

		if appCtx != nil && appCtx.Sysmon != nil {
			appCtx.Sysmon.Start(2*time.Second, func(snap sysmon.Snapshot) {
				st.Post(func() {
					st.ResourceUsage.Set(snap)
				})
			})
		}
		if appCtx != nil {
			if cfg, err := appCtx.GetAutoRefreshConfig(context.Background()); err == nil && cfg.Enabled {
				restartAutoRefresh(true, cfg.IntervalSeconds)
			}
		}
	})

	mygo.App.OnQuit(func() {
		dialogs.CloseAboutWindow(st)
		settings.CloseSettingsWindow(st)
		autoMu.Lock()
		if autoRefresh != nil {
			autoRefresh.Stop()
		}
		autoMu.Unlock()
	})

	return mygo.App.Run()
}
