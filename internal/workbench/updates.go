package workbench

import (
	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/ui"
	"github.com/nsgo-dev/nsgo/updater"
)

func (w *workbench) checkUpdatesFromMenu() {
	capability := updater.CapabilityOf(w.cx).Managed
	if capability == updater.ManagedSelf || capability == updater.ManagedPage {
		updater.Check(w.cx)
		return
	}
	w.cx.OpenURL(projectURL+"/releases", nil)
}

func (w *workbench) updateSettings(chrome settingsTheme) core.Node {
	label := w.tr("Automatically check for updates", "自动检查更新")
	check := chrome.action(w.tr("Check for Updates", "检查更新"), w.checkUpdatesFromMenu)
	check.TestID = "settings-check-updates"
	return core.View{Style: core.Style{Gap: 6}, Children: []core.Node{
		core.Show{When: func() bool {
			capability := updater.CapabilityOf(w.cx).Managed
			return capability == updater.ManagedSelf || capability == updater.ManagedPage
		}, Then: func(*core.Scope) core.Node {
			return ui.Switch{Label: label, Checked: func() bool { return updater.Status(w.cx).AutomaticChecks },
				OnChange: func(enabled bool) { updater.SetAutomaticChecks(w.cx, enabled) }}
		}},
		check,
	}}
}
