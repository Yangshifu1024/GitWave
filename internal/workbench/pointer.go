package workbench

import (
	"github.com/nsgo-dev/nsgo/base"
	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/ui"
)

var pointerStyle = core.Style{Cursor: core.CursorPointer,
	Disabled: &core.Style{Cursor: core.CursorDefault}}

// NSGo styles the Select field separately from its trigger and option rows.
type pointerSelect[T comparable] ui.Select[T]

func (selectControl pointerSelect[T]) Render(cx *core.Scope) core.Node {
	node := ui.Select[T](selectControl).Render(cx)
	if picker, ok := node.(base.Select); ok {
		picker.Style = picker.Style.Merge(pointerStyle)
		picker.ItemStyle = picker.ItemStyle.Merge(pointerStyle)
		return picker
	}
	return node
}

type pointerSwitch ui.Switch

func (toggle pointerSwitch) Render(cx *core.Scope) core.Node {
	node := ui.Switch(toggle).Render(cx)
	if control, ok := node.(base.Switch); ok {
		control.Style = control.Style.Merge(pointerStyle)
		return control
	}
	return node
}
