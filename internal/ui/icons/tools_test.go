package icons

import (
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/assets"
)

func TestToolIconsCompleteAndSafe(t *testing.T) {
	ids := []string{
		// 8 Editors
		"vscode", "zed", "vscodium", "sublime", "goland", "idea", "rustrover", "neovide",
		// 13 Current Terminals + 7 Legacy/Alias Terminals
		"terminal", "iterm2", "ghostty", "warp", "kitty", "alacritty", "wezterm",
		"wt", "pwsh", "powershell", "cmd", "git-bash", "gnome-terminal", "konsole",
		"xfce4-terminal", "kgx", "ptyxis", "foot", "tilix", "xterm",
		// env: prefix resolution
		"env:kitty", "env:/usr/bin/kitty",
	}

	for _, id := range ids {
		svgIcon, _, ok := ToolIcon(id)
		if !ok || svgIcon == nil {
			t.Fatalf("expected valid brand icon for %q", id)
		}

		spec := toolIconSpecs[normalizeToolIconKey(id)]
		raw, err := assets.ToolIconsFS.ReadFile("tool-icons/" + spec.file)
		if err != nil {
			t.Fatalf("read embedded svg %q for %q: %v", spec.file, id, err)
		}
		text := string(raw)
		lower := strings.ToLower(text)
		if !strings.Contains(text, "<svg") || !strings.Contains(text, "</svg>") ||
			!strings.Contains(text, "viewBox=") || !strings.Contains(text, "currentColor") {
			t.Fatalf("svg %q for %q missing required svg/viewBox/currentColor attributes", spec.file, id)
		}
		for _, forbidden := range []string{"<script", "<foreignobject", "href=", "<!doctype"} {
			if strings.Contains(lower, forbidden) {
				t.Fatalf("svg %q for %q contains forbidden content %q", spec.file, id, forbidden)
			}
		}
	}

	for _, unknown := range []string{"", "unknown-tool", "env:", "env:/usr/bin/unknown", "cursor", "windsurf"} {
		if svgIcon, _, ok := ToolIcon(unknown); ok || svgIcon != nil {
			t.Fatalf("expected unknown/removed tool %q to return ok=false", unknown)
		}
	}
}
