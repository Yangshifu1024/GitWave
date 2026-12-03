package workbench

import (
	"time"

	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/ui"
)

func fadeDialog(dialog ui.Dialog) ui.Dialog {
	dialog.Style.Transition = core.Transition{
		Duration: 150 * time.Millisecond, Easing: core.EaseOut, Properties: core.TransitionOpacity,
	}
	return dialog
}
