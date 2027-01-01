package domain

import (
	"math"
	"strconv"
	"strings"
)

// App-settings preference keys and defaults shared with profile migration.
const (
	AppearanceKey        = "gitwave-theme"
	AutoUpdateKey        = "auto_update"
	ShowResourceUsageKey = "gitwave.debug.showResourceUsage"
	LanguageKey          = "gitwave.language"
	ReplyLanguageKey     = "gitwave.aiLanguage"
	ShortcutsKey         = "nsh.shortcuts"
	GoShortcutsKey       = "gitwave.shortcuts"
	TerminalKey          = "gitwave.externalTool.terminal"
	EditorKey            = "gitwave.externalTool.editor"
	LayoutKey            = "nsh.workbench_layout"
	GoLayoutKey          = "gitwave.workbench_layout"
	GoFontSansSizeKey    = "gitwave.font.sansSize"
)

// DefaultShortcuts holds the four default workbench shortcuts.
var DefaultShortcuts = [4]string{"mod+1", "mod+2", "mod+shift+s", "mod+k"}

// FontPreference identifies a font family or size preference key.
type FontPreference int

const (
	FontSans FontPreference = iota
	FontSansSize
	FontMono
	FontMonoSize
)

// AllFontPreferences lists every supported font preference in deterministic order.
var AllFontPreferences = [4]FontPreference{
	FontSans,
	FontSansSize,
	FontMono,
	FontMonoSize,
}

// Key returns the app_settings key for this font preference.
func (f FontPreference) Key() string {
	switch f {
	case FontSans:
		return "gitwave-font-sans"
	case FontSansSize:
		return "gitwave-font-sans-size"
	case FontMono:
		return "gitwave-font-mono"
	case FontMonoSize:
		return "gitwave-font-mono-size"
	default:
		return ""
	}
}

// Normalize trims and clamps font preference values identically to Rust's FontPreference::normalize.
func (f FontPreference) Normalize(value string) string {
	trimmed := strings.TrimSpace(value)
	switch f {
	case FontSans, FontMono:
		return trimmed
	case FontSansSize:
		parsed, err := strconv.ParseUint(trimmed, 10, 32)
		if err != nil {
			return ""
		}
		if parsed < 12 {
			parsed = 12
		} else if parsed > 20 {
			parsed = 20
		}
		return strconv.FormatUint(parsed, 10)
	case FontMonoSize:
		parsed, err := strconv.ParseFloat(trimmed, 32)
		if err != nil || math.IsNaN(parsed) || math.IsInf(parsed, 0) {
			return ""
		}
		v := float32(parsed)
		if v < 10.0 {
			v = 10.0
		} else if v > 20.0 {
			v = 20.0
		}
		return strconv.FormatFloat(float64(v), 'f', -1, 32)
	default:
		return ""
	}
}

// NormalizeUISize trims and clamps a native UI font size in DIP (10..24).
func NormalizeUISize(value string) (float32, string, bool) {
	trimmed := strings.TrimSpace(value)
	parsed, err := strconv.ParseFloat(trimmed, 32)
	if err != nil || math.IsNaN(parsed) || math.IsInf(parsed, 0) {
		return 0, "", false
	}
	v := float32(parsed)
	if v < 10 {
		v = 10
	} else if v > 24 {
		v = 24
	}
	return v, strconv.FormatFloat(float64(v), 'f', -1, 32), true
}

// LayoutDivider identifies one of the six workbench split dividers.
type LayoutDivider int

const (
	DividerNavigator LayoutDivider = iota
	DividerHistory
	DividerHistoryFiles
	DividerChangesFiles
	DividerChangesEditor
	DividerSidebarRepos
)

// Limits returns (min, initial, max) ratios for the divider.
func (d LayoutDivider) Limits() (minRatio, initialRatio, maxRatio float32) {
	switch d {
	case DividerNavigator:
		return 0.15, 0.178, 0.32
	case DividerHistory:
		return 0.22, 0.42, 0.72
	case DividerHistoryFiles:
		return 0.16, 0.24, 0.48
	case DividerChangesFiles:
		return 0.28, 0.293, 0.58
	case DividerChangesEditor:
		return 0.25, 0.835, 0.90
	case DividerSidebarRepos:
		return 0.12, 0.38, 0.75
	default:
		return 0, 0.5, 1
	}
}

// Clamp constrains ratio to the divider's bounds, falling back to initial if non-finite.
func (d LayoutDivider) Clamp(ratio float32) float32 {
	minR, initialR, maxR := d.Limits()
	if math.IsNaN(float64(ratio)) || math.IsInf(float64(ratio), 0) {
		return initialR
	}
	if ratio < minR {
		return minR
	}
	if ratio > maxR {
		return maxR
	}
	return ratio
}

// LayoutRatios persists the six workbench divider positions.
type LayoutRatios struct {
	Navigator     *float32 `json:"navigator"`
	History       *float32 `json:"history"`
	HistoryFiles  *float32 `json:"history_files"`
	ChangesFiles  *float32 `json:"changes_files"`
	ChangesEditor *float32 `json:"changes_editor"`
	SidebarRepos  *float32 `json:"sidebar_repos,omitempty"`
}

// Get returns the clamped ratio for divider, or its initial default if unset.
func (l LayoutRatios) Get(divider LayoutDivider) float32 {
	ptr := l.entry(divider)
	if ptr == nil || *ptr == nil {
		_, initial, _ := divider.Limits()
		return divider.Clamp(initial)
	}
	return divider.Clamp(**ptr)
}

// Set stores ratio for the given divider.
func (l *LayoutRatios) Set(divider LayoutDivider, ratio float32) {
	ptr := l.entry(divider)
	if ptr == nil {
		return
	}
	v := ratio
	*ptr = &v
}

func (l *LayoutRatios) entry(divider LayoutDivider) **float32 {
	switch divider {
	case DividerNavigator:
		return &l.Navigator
	case DividerHistory:
		return &l.History
	case DividerHistoryFiles:
		return &l.HistoryFiles
	case DividerChangesFiles:
		return &l.ChangesFiles
	case DividerChangesEditor:
		return &l.ChangesEditor
	case DividerSidebarRepos:
		return &l.SidebarRepos
	default:
		return nil
	}
}
