package workbench

import (
	"github.com/nsgo-dev/nsgo/core"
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

func (w *workbench) updateSettings() core.Node {
	label := w.tr("Automatically check for updates", "自动检查更新")
	return core.Show{When: func() bool {
		capability := updater.CapabilityOf(w.cx).Managed
		return capability == updater.ManagedSelf || capability == updater.ManagedPage
	}, Then: func(*core.Scope) core.Node {
		return pointerSwitch{Label: label, Checked: func() bool { return updater.Status(w.cx).AutomaticChecks },
			OnChange: func(enabled bool) { updater.SetAutomaticChecks(w.cx, enabled) }}
	}}
}
