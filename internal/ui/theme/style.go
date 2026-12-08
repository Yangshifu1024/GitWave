package theme

import (
	"encoding/json"
	"strings"
	"sync"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/assets"
)

// StyleKey is the app_settings key used to persist the selected material style.
const StyleKey = "gitwave-style"

// DefaultMonoFamily is the registered family name for the bundled OpenMono font.
const DefaultMonoFamily = "OpenMono"

// Style selects one of GitWave's 3 MyGo-native material styles.
type Style string

const (
	StyleDefault     Style = "default"
	StyleGlass       Style = "glass"
	StyleLiquidGlass Style = "liquid_glass"

	// Backward-compatible aliases for stored settings / existing callers.
	StyleNeutral      Style = StyleDefault
	StyleRadix        Style = StyleDefault
	StyleNeutralGlass Style = StyleGlass
	StyleRadixGlass   Style = StyleGlass
)

// AllStyles lists all supported GitWave material styles in display order.
var AllStyles = []Style{
	StyleDefault,
	StyleGlass,
	StyleLiquidGlass,
}

// HasGlass reports whether the style enables frosted or liquid glass chrome.
func (s Style) HasGlass() bool {
	return s == StyleGlass || s == StyleLiquidGlass
}

// IsLiquid reports whether the style uses the Liquid Glass shader/vibrancy layer.
func (s Style) IsLiquid() bool {
	return s == StyleLiquidGlass
}

// ParseStyle decodes either a JSON-quoted string or a raw style name.
// Legacy values (`neutral`/`radix` -> StyleDefault, `neutral_glass`/`radix_glass` -> StyleGlass)
// map seamlessly to the 3 MyGo-native material styles.
func ParseStyle(raw string) Style {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" || trimmed == "null" {
		return StyleDefault
	}
	if strings.HasPrefix(trimmed, "\"") {
		var unquoted string
		if err := json.Unmarshal([]byte(trimmed), &unquoted); err != nil {
			return StyleDefault
		}
		trimmed = unquoted
	}
	switch strings.ToLower(trimmed) {
	case "default", "neutral", "radix":
		return StyleDefault
	case "glass", "neutral_glass", "radix_glass":
		return StyleGlass
	case "liquid_glass":
		return StyleLiquidGlass
	default:
		return StyleDefault
	}
}

// Mode controls light/dark appearance selection.
type Mode string

const (
	ModeSystem Mode = "system"
	ModeLight  Mode = "light"
	ModeDark   Mode = "dark"
)

// ParseMode normalizes saved theme mode values.
func ParseMode(raw string) Mode {
	trimmed := strings.TrimSpace(strings.Trim(raw, "\""))
	switch Mode(strings.ToLower(trimmed)) {
	case ModeLight:
		return ModeLight
	case ModeDark:
		return ModeDark
	default:
		return ModeSystem
	}
}

var registerFontsOnce sync.Once

// RegisterBundledFonts registers the embedded OpenMono font faces with MyGo once.
func RegisterBundledFonts() {
	registerFontsOnce.Do(func() {
		_ = ui.RegisterFont(assets.OpenMonoRegular, DefaultMonoFamily)
		_ = ui.RegisterFont(assets.OpenMonoMedium, DefaultMonoFamily)
	})
}

// ResolveFontPreference normalizes user font strings and transparently maps
// legacy "GitWave Roboto Mono*" values to the bundled OpenMono font family.
func ResolveFontPreference(sansPref, monoPref string) (resolvedSans, resolvedMono string) {
	resolvedSans = parseFirstFontFamily(sansPref)
	switch strings.ToLower(resolvedSans) {
	case "", "system-ui", "sans-serif":
		resolvedSans = ""
	}

	firstMono := parseFirstFontFamily(monoPref)
	switch firstMono {
	case "":
		resolvedMono = DefaultMonoFamily
	case "GitWave Roboto Mono", "GitWave Roboto Mono Regular", "GitWave Roboto Mono Medium":
		resolvedMono = DefaultMonoFamily
	default:
		switch strings.ToLower(firstMono) {
		case "monospace", "system-ui", "ui-monospace":
			resolvedMono = "monospace"
		default:
			resolvedMono = firstMono
		}
	}
	return resolvedSans, resolvedMono
}

func parseFirstFontFamily(list string) string {
	trimmed := strings.TrimSpace(list)
	if trimmed == "" {
		return ""
	}
	parts := strings.Split(trimmed, ",")
	if len(parts) == 0 {
		return ""
	}
	first := strings.TrimSpace(parts[0])
	if len(first) >= 2 && ((first[0] == '\'' && first[len(first)-1] == '\'') || (first[0] == '"' && first[len(first)-1] == '"')) {
		first = first[1 : len(first)-1]
	}
	return strings.TrimSpace(first)
}
