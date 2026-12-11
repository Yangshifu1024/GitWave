package icons

import (
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

func svg(paths string) *ui.SVG {
	return ui.MustParseSVG([]byte(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">` + paths + `</svg>`))
}

// Crisp vector icons aligned with MyGo's ui.Icon (inherits TextColor and font height).
var (
	Branch        = svg(`<line x1="5" y1="3" x2="5" y2="11"/><circle cx="5" cy="12.5" r="1.5"/><circle cx="5" cy="3" r="1.5"/><circle cx="11.5" cy="5.5" r="1.5"/><path d="M5 10.5c0-2.5 6.5-1.5 6.5-3.5"/>`)
	Lock          = svg(`<rect x="3" y="7" width="10" height="7" rx="1"/><path d="M5 7V5a3 3 0 0 1 6 0v2"/>`)
	GitCommit     = svg(`<circle cx="8" cy="8" r="2.2"/><line x1="2" y1="8" x2="5.8" y2="8"/><line x1="10.2" y1="8" x2="14" y2="8"/>`)
	GitMerge      = svg(`<circle cx="4.5" cy="3.5" r="1.5"/><circle cx="4.5" cy="12.5" r="1.5"/><circle cx="11.5" cy="10.5" r="1.5"/><line x1="4.5" y1="5" x2="4.5" y2="11"/><path d="M4.5 5.5c0 2.5 2 3.5 5.5 4.2"/>`)
	Archive       = svg(`<rect x="2" y="3" width="12" height="3" rx="0.8"/><path d="M3.2 6v6.5a1 1 0 0 0 1 1h7.6a1 1 0 0 0 1-1V6"/><line x1="6.5" y1="9" x2="9.5" y2="9"/>`)
	Fetch         = svg(`<path d="M5 13V3"/><path d="M2.5 5.5 5 3l2.5 2.5"/><path d="M11 3v10"/><path d="M8.5 10.5 11 13l2.5-2.5"/>`)
	ArrowDown     = svg(`<line x1="8" y1="2.5" x2="8" y2="13"/><path d="M4 9l4 4 4-4"/>`)
	ArrowUp       = svg(`<line x1="8" y1="13.5" x2="8" y2="3"/><path d="M4 7l4-4 4 4"/>`)
	ChevronDown   = svg(`<path d="M4 6l4 4 4-4"/>`)
	ChevronRight  = svg(`<path d="M6 4l4 4-4 4"/>`)
	ExpandAll     = svg(`<path d="M5 6l3-3 3 3"/><path d="M5 10l3 3 3-3"/>`)
	CollapseAll   = svg(`<path d="M5 3l3 3 3-3"/><path d="M5 13l3-3 3 3"/>`)
	History       = svg(`<path d="M3 8a5 5 0 1 0 1.4-3.5L3 6"/><path d="M3 2.8V6h3.2"/><path d="M8 5.2V8l2 1.2"/>`)
	Changes       = svg(`<circle cx="4" cy="4" r="1.5"/><circle cx="12" cy="12" r="1.5"/><line x1="4" y1="5.5" x2="4" y2="13"/><path d="M8.5 3.5H11a1 1 0 0 1 1 1v6"/>`)
	Folder        = svg(`<path d="M2 4.2A1.2 1.2 0 0 1 3.2 3h3l1.3 1.5h5.3A1.2 1.2 0 0 1 14 5.7v6.6a1.2 1.2 0 0 1-1.2 1.2H3.2A1.2 1.2 0 0 1 2 12.3V4.2z"/>`)
	FolderOpen    = svg(`<path d="M2 4.2A1.2 1.2 0 0 1 3.2 3h3l1.2 1.5h5A1.2 1.2 0 0 1 13.5 5.7V7H4.2L2.5 12.5H3.2l-1.2-1V4.2z"/><path d="M3.2 13h9.6l1.3-5.2H4.5L3.2 13z"/>`)
	Workspaces    = svg(`<rect x="2" y="3" width="7" height="8" rx="1"/><path d="M6 3V2h7a1 1 0 0 1 1 1v8h-1"/>`)
	File          = svg(`<path d="M3.5 2.5h6l3 3v8a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1z"/><path d="M9.5 2.5v3h3"/>`)
	FilePlus      = svg(`<path d="M3.5 2.5h6l3 3v8a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1z"/><line x1="8" y1="8" x2="8" y2="12"/><line x1="6" y1="10" x2="10" y2="10"/>`)
	FileMinus     = svg(`<path d="M3.5 2.5h6l3 3v8a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1z"/><line x1="6" y1="10" x2="10" y2="10"/>`)
	FileEdit      = svg(`<path d="M3.5 2.5h6l3 3v8a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1z"/><path d="M6.5 11.5l3.5-3.5 1 1-3.5 3.5H6.5v-1z"/>`)
	FileQuestion  = svg(`<path d="M3.5 2.5h6l3 3v8a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-10a1 1 0 0 1 1-1z"/><path d="M6.8 8.3a1.3 1.3 0 1 1 1.7 1.2c-.4.2-.5.5-.5.9"/><circle cx="8" cy="12" r="0.5"/>`)
	Terminal      = svg(`<rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M4.8 6.5 7 8.5 4.8 10.5"/><line x1="8.2" y1="10.5" x2="11.2" y2="10.5"/>`)
	Code          = svg(`<path d="M5.5 5 2.5 8l3 3"/><path d="M10.5 5l3 3-3 3"/><line x1="9" y1="4" x2="7" y2="12"/>`)
	Sidebar       = svg(`<rect x="2" y="2.5" width="12" height="11" rx="1.5"/><line x1="6" y1="2.5" x2="6" y2="13.5"/>`)
	Columns       = svg(`<rect x="2" y="2.5" width="12" height="11" rx="1.5"/><line x1="8" y1="2.5" x2="8" y2="13.5"/>`)
	Search        = svg(`<circle cx="7" cy="7" r="4.2"/><line x1="10.2" y1="10.2" x2="13.5" y2="13.5"/>`)
	Settings      = svg(`<line x1="3" y1="4.5" x2="13" y2="4.5"/><circle cx="6" cy="4.5" r="1.4"/><line x1="3" y1="8" x2="13" y2="8"/><circle cx="10.5" cy="8" r="1.4"/><line x1="3" y1="11.5" x2="13" y2="11.5"/><circle cx="7" cy="11.5" r="1.4"/>`)
	Sparkles      = svg(`<path d="M8 2l1.2 3.8L13 7l-3.8 1.2L8 12 6.8 8.2 3 7l3.8-1.2L8 2z"/><path d="M12.5 11.5l.5 1.5 1.5.5-1.5.5-.5 1.5-.5-1.5-1.5-.5 1.5-.5.5-1.5z"/>`)
	Tag           = svg(`<path d="M2.5 8.5V3.5a1 1 0 0 1 1-1h5l5 5-5 5-5-4z"/><circle cx="5.5" cy="5.5" r="0.8"/>`)
	Globe         = svg(`<circle cx="8" cy="8" r="5.5"/><ellipse cx="8" cy="8" rx="2.5" ry="5.5"/><line x1="2.5" y1="8" x2="13.5" y2="8"/>`)
	Key           = svg(`<circle cx="5.5" cy="9.5" r="2.8"/><path d="M7.6 7.4L13 2"/><path d="M11 4l1.5 1.5"/><path d="M9.5 5.5l1.2 1.2"/>`)
	Keyboard      = svg(`<rect x="2" y="4" width="12" height="8" rx="1.2"/><line x1="4.5" y1="6.8" x2="5.5" y2="6.8"/><line x1="7.5" y1="6.8" x2="8.5" y2="6.8"/><line x1="10.5" y1="6.8" x2="11.5" y2="6.8"/><line x1="5" y1="9.5" x2="11" y2="9.5"/>`)
	Monitor       = svg(`<rect x="2" y="2.8" width="12" height="8" rx="1.2"/><line x1="8" y1="10.8" x2="8" y2="13.2"/><line x1="5" y1="13.2" x2="11" y2="13.2"/>`)
	Copy          = svg(`<rect x="5.5" y="5.5" width="8" height="8" rx="1"/><path d="M10.5 5.5V3.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2"/>`)
	Trash         = svg(`<line x1="2.8" y1="4.2" x2="13.2" y2="4.2"/><path d="M5.5 4.2V2.8h5v1.4"/><path d="M4.2 4.2l.7 9h6.2l.7-9"/>`)
	Close         = svg(`<line x1="4" y1="4" x2="12" y2="12"/><line x1="12" y1="4" x2="4" y2="12"/>`)
	Plus          = svg(`<line x1="8" y1="3" x2="8" y2="13"/><line x1="3" y1="8" x2="13" y2="8"/>`)
	Minus         = svg(`<line x1="3.5" y1="8" x2="12.5" y2="8"/>`)
	Check         = svg(`<path d="M3.2 8.5 6.4 11.8 12.8 4.5"/>`)
	GripVertical  = svg(`<circle cx="6" cy="4" r="0.8"/><circle cx="10" cy="4" r="0.8"/><circle cx="6" cy="8" r="0.8"/><circle cx="10" cy="8" r="0.8"/><circle cx="6" cy="12" r="0.8"/><circle cx="10" cy="12" r="0.8"/>`)
	Refresh       = svg(`<path d="M13 4.5A5.5 5.5 0 1 0 13.5 9"/><path d="M13 2v3h-3"/>`)
	AlertTriangle = svg(`<path d="M8 2.4 1.8 13h12.4L8 2.4z"/><line x1="8" y1="6.4" x2="8" y2="9.4"/><circle cx="8" cy="11.4" r="0.5"/>`)
	Layers        = svg(`<path d="M8 2 2 5.2 8 8.4l6-3.2L8 2z"/><path d="M2 8.2 8 11.4l6-3.2"/><path d="M2 11 8 14.2 14 11"/>`)
	Box           = svg(`<path d="M8 2 2.5 5v6L8 14l5.5-3V5L8 2z"/><path d="M2.5 5 8 8l5.5-3"/><line x1="8" y1="8" x2="8" y2="14"/>`)
	More          = svg(`<circle cx="3.5" cy="8" r="1"/><circle cx="8" cy="8" r="1"/><circle cx="12.5" cy="8" r="1"/>`)
	Eye           = svg(`<path d="M1.8 8s2.4-4 6.2-4 6.2 4 6.2 4-2.4 4-6.2 4-6.2-4-6.2-4z"/><circle cx="8" cy="8" r="1.8"/>`)
	Play          = svg(`<polygon points="4.5,3 13,8 4.5,13"/>`)
	Undo          = svg(`<path d="M3.5 6.5H10a3.5 3.5 0 1 1 0 7H6"/><path d="M6 4 3.2 6.5 6 9"/>`)
	Palette       = svg(`<path d="M8 2a6 6 0 1 0 0 12h1a1.5 1.5 0 0 0 1.5-1.5c0-.6-.4-1-.4-1.5 0-.6.5-1 1.1-1H12a2 2 0 0 0 2-2 6 6 0 0 0-6-6z"/>`)
	GitHub        = ui.MustParseSVG([]byte(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12"/></svg>`))
)

// Render draws svg sized to size×size DIPs while inheriting ambient TextColor.
func Render(svgIcon *ui.SVG, size float32) ui.Element {
	if size <= 0 {
		size = 14
	}
	return ui.Icon(svgIcon).Style(s.Width(size), s.Height(size))
}
