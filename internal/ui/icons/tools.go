package icons

import (
	"path/filepath"
	"strings"
	"sync"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/assets"
)

type toolIconSpec struct {
	file     string
	lightHex string
	darkHex  string
}

var toolIconSpecs = map[string]toolIconSpec{
	// Editors
	"vscode":    {file: "vscode.svg", lightHex: "#007ACC", darkHex: "#3794FF"},
	"zed":       {file: "zed.svg", lightHex: "#084CCF", darkHex: "#5C9CFF"},
	"vscodium":  {file: "vscodium.svg", lightHex: "#2F80ED", darkHex: "#5FA4FF"},
	"sublime":   {file: "sublime.svg", lightHex: "#FF9800", darkHex: "#FFB74D"},
	"goland":    {file: "goland.svg", lightHex: "#087CFA", darkHex: "#38BDF8"},
	"idea":      {file: "idea.svg", lightHex: "#E11D48", darkHex: "#FB7185"},
	"rustrover": {file: "rustrover.svg", lightHex: "#E04F16", darkHex: "#FB923C"},
	"neovide":   {file: "neovide.svg", lightHex: "#57A143", darkHex: "#4ADE80"},

	// Terminals (light/dark adaptive brand colors aligned with v1.7.4)
	"terminal":       {file: "terminal.svg", lightHex: "#27272A", darkHex: "#E4E4E7"},
	"iterm2":         {file: "iterm2.svg", lightHex: "#18181B", darkHex: "#4ADE80"},
	"ghostty":        {file: "ghostty.svg", lightHex: "#18181B", darkHex: "#F4F4F5"},
	"warp":           {file: "warp.svg", lightHex: "#01A4FF", darkHex: "#38BDF8"},
	"kitty":          {file: "kitty.svg", lightHex: "#27272A", darkHex: "#E4E4E7"},
	"alacritty":      {file: "alacritty.svg", lightHex: "#F46D01", darkHex: "#FF8A2B"},
	"wezterm":        {file: "wezterm.svg", lightHex: "#4E49EE", darkHex: "#818CF8"},
	"wt":             {file: "wt.svg", lightHex: "#3F3F46", darkHex: "#E4E4E7"},
	"pwsh":           {file: "pwsh.svg", lightHex: "#18181B", darkHex: "#60A5FA"},
	"powershell":     {file: "pwsh.svg", lightHex: "#012456", darkHex: "#3B82F6"},
	"cmd":            {file: "cmd.svg", lightHex: "#18181B", darkHex: "#E4E4E7"},
	"git-bash":       {file: "git-bash.svg", lightHex: "#F05032", darkHex: "#F97316"},
	"gnome-terminal": {file: "gnome-terminal.svg", lightHex: "#241F31", darkHex: "#E4E4E7"},
	"konsole":        {file: "konsole.svg", lightHex: "#1D99F3", darkHex: "#38BDF8"},
	"xfce4-terminal": {file: "xfce4-terminal.svg", lightHex: "#2284F2", darkHex: "#60A5FA"},
	"kgx":            {file: "kgx.svg", lightHex: "#4A86CF", darkHex: "#60A5FA"},
	"ptyxis":         {file: "kgx.svg", lightHex: "#3584E4", darkHex: "#60A5FA"},
	"foot":           {file: "foot.svg", lightHex: "#27272A", darkHex: "#FBBF24"},
	"tilix":          {file: "tilix.svg", lightHex: "#3F3F46", darkHex: "#E4E4E7"},
	"xterm":          {file: "xterm.svg", lightHex: "#E05D24", darkHex: "#FB923C"},
}

var (
	toolSVGMu    sync.Mutex
	toolSVGCache = make(map[string]*ui.SVG)
)

func normalizeToolIconKey(id string) string {
	trimmed := strings.TrimSpace(id)
	if strings.HasPrefix(trimmed, "env:") {
		raw := strings.TrimSpace(strings.TrimPrefix(trimmed, "env:"))
		if raw == "" {
			return ""
		}
		raw = strings.ReplaceAll(raw, "\\", "/")
		return filepath.Base(raw)
	}
	return trimmed
}

func loadToolSVG(file string) *ui.SVG {
	toolSVGMu.Lock()
	defer toolSVGMu.Unlock()

	if cached, ok := toolSVGCache[file]; ok {
		return cached
	}
	data, err := assets.ToolIconsFS.ReadFile("tool-icons/" + file)
	if err != nil {
		toolSVGCache[file] = nil
		return nil
	}
	parsed := parseSVGSafe(data)
	toolSVGCache[file] = parsed
	return parsed
}

func parseSVGSafe(data []byte) (parsed *ui.SVG) {
	defer func() {
		if recover() != nil {
			parsed = nil
		}
	}()
	return ui.MustParseSVG(data)
}

// ToolIcon returns the embedded brand SVG and adaptive light/dark color for tool ID.
func ToolIcon(id string) (svgIcon *ui.SVG, color s.Color, ok bool) {
	key := normalizeToolIconKey(id)
	spec, exists := toolIconSpecs[key]
	if !exists {
		return nil, s.Color{}, false
	}
	parsed := loadToolSVG(spec.file)
	if parsed == nil {
		return nil, s.Color{}, false
	}
	return parsed, s.LightDark(s.Hex(spec.lightHex), s.Hex(spec.darkHex)), true
}

// RenderTool draws the brand icon for id sized to size×size DIPs, falling back to
// the generic Terminal or Code icon when id is empty or unrecognized.
func RenderTool(id string, isTerminal bool, size float32) ui.Element {
	if size <= 0 {
		size = 16
	}
	if svgIcon, col, ok := ToolIcon(id); ok {
		return ui.Icon(svgIcon).Style(s.Width(size), s.Height(size), s.NoShrink(true), s.TextColor(col))
	}
	fallback := Code
	if isTerminal {
		fallback = Terminal
	}
	return Render(fallback, size)
}
