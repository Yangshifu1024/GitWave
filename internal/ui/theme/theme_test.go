package theme

import (
	"math"
	"testing"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

func TestFontPreferencesAndLegacyMapping(t *testing.T) {
	for _, style := range AllStyles {
		def := BuildPalette(style, true, "", "")
		sys := BuildPalette(style, true, "system-ui", "")
		if def.FontMono != DefaultMonoFamily {
			t.Fatalf("%s default FontMono = %q, want %q", style, def.FontMono, DefaultMonoFamily)
		}
		if sys.FontSans != def.FontSans || sys.FontMono != def.FontMono {
			t.Fatalf("%s system-ui sans changed fonts: got (%q,%q) want (%q,%q)", style, sys.FontSans, sys.FontMono, def.FontSans, def.FontMono)
		}
		for _, mono := range []string{"monospace", "system-ui", "monospace, 'Other Mono'"} {
			p := BuildPalette(style, true, "", mono)
			if p.FontMono != "monospace" {
				t.Fatalf("%s mono %q -> %q, want monospace", style, mono, p.FontMono)
			}
		}
		for _, legacy := range []string{
			"GitWave Roboto Mono",
			"GitWave Roboto Mono Regular",
			"'GitWave Roboto Mono Medium', monospace",
		} {
			p := BuildPalette(style, true, "", legacy)
			if p.FontMono != def.FontMono {
				t.Fatalf("%s legacy %q -> %q, want %q", style, legacy, p.FontMono, def.FontMono)
			}
		}
		custom := BuildPalette(style, true, "Inter, sans-serif", "'JetBrains Mono', monospace")
		if custom.FontSans != "Inter" || custom.FontMono != "JetBrains Mono" {
			t.Fatalf("%s custom fonts = (%q, %q)", style, custom.FontSans, custom.FontMono)
		}
	}
}

func TestParseStyleSupportsThreeMaterialsAndLegacyAliases(t *testing.T) {
	cases := []struct {
		raw  string
		want Style
	}{
		{`"default"`, StyleDefault},
		{`"neutral"`, StyleDefault},
		{`"radix"`, StyleDefault},
		{`default`, StyleDefault},
		{`"glass"`, StyleGlass},
		{`"neutral_glass"`, StyleGlass},
		{`"radix_glass"`, StyleGlass},
		{`"liquid_glass"`, StyleLiquidGlass},
		{`liquid_glass`, StyleLiquidGlass},
		{`""`, StyleDefault},
		{`"unknown"`, StyleDefault},
	}
	for _, tc := range cases {
		if got := ParseStyle(tc.raw); got != tc.want {
			t.Fatalf("ParseStyle(%s) = %q, want %q", tc.raw, got, tc.want)
		}
	}
}

func TestToMyGoThemesPreserveNativeTokensAndContrast(t *testing.T) {
	pal := BuildPalette(StyleDefault, true, "Inter", "")
	light, dark := pal.ToMyGoThemes(14)

	defLight := ui.LightTheme()
	defDark := ui.DarkTheme()

	if light.Background == light.Surface {
		t.Fatalf("native light theme Background (%v) should differ from Surface (%v)", light.Background, light.Surface)
	}
	if dark.Background == dark.Surface {
		t.Fatalf("native dark theme Background (%v) should differ from Surface (%v)", dark.Background, dark.Surface)
	}
	if light.Accent != defLight.Accent || dark.Accent != defDark.Accent {
		t.Fatalf("native accents mutated: light=%v dark=%v", light.Accent, dark.Accent)
	}
	if light.Font != "Inter" || light.FontSize != 14 {
		t.Fatalf("font overrides not applied: Font=%q Size=%v", light.Font, light.FontSize)
	}
	if light.TextMuted != defLight.TextMuted || dark.TextMuted != defDark.TextMuted {
		t.Fatalf("StyleDefault should preserve MyGo TextMuted: light=%v dark=%v", light.TextMuted, dark.TextMuted)
	}

	glassLight, glassDark := BuildPalette(StyleLiquidGlass, true, "", "").ToMyGoThemes(13)
	if glassLight.TextMuted == defLight.TextMuted {
		t.Fatalf("glass light theme should tighten TextMuted contrast beyond %v", defLight.TextMuted)
	}
	if glassDark.TextMuted == defDark.TextMuted {
		t.Fatalf("glass dark theme should tighten TextMuted contrast beyond %v", defDark.TextMuted)
	}
}

func TestVibrancyForCrossPlatform(t *testing.T) {
	if got := VibrancyFor(StyleDefault, "darwin"); got != mygo.VibrancyNone {
		t.Fatalf("StyleDefault darwin vibrancy = %v", got)
	}
	if got := VibrancyFor(StyleGlass, "darwin"); got != mygo.VibrancySidebar {
		t.Fatalf("StyleGlass darwin vibrancy = %v", got)
	}
	if got := VibrancyFor(StyleLiquidGlass, "darwin"); got != mygo.VibrancyGlass {
		t.Fatalf("StyleLiquidGlass darwin vibrancy = %v", got)
	}
	if got := VibrancyFor(StyleGlass, "windows"); got != mygo.VibrancyMica {
		t.Fatalf("StyleGlass windows vibrancy = %v", got)
	}
	if got := VibrancyFor(StyleLiquidGlass, "windows"); got != mygo.VibrancyAcrylic {
		t.Fatalf("StyleLiquidGlass windows vibrancy = %v", got)
	}
	if tint := VibrancyTintFor(StyleLiquidGlass); tint == "" {
		t.Fatal("StyleLiquidGlass should return a non-empty adaptive VibrancyTint")
	}
	if tint := VibrancyTintFor(StyleGlass); tint != "" {
		t.Fatalf("StyleGlass VibrancyTint = %q, want empty", tint)
	}
	if tint := VibrancyTintFor(StyleDefault); tint != "" {
		t.Fatalf("StyleDefault VibrancyTint = %q, want empty", tint)
	}
}

func linearizeChannel(v uint8) float64 {
	c := float64(v) / 255.0
	if c <= 0.03928 {
		return c / 12.92
	}
	return math.Pow((c+0.055)/1.055, 2.4)
}

func relativeLuminance(c s.Color) float64 {
	return 0.2126*linearizeChannel(c.R) +
		0.7152*linearizeChannel(c.G) +
		0.0722*linearizeChannel(c.B)
}

func contrastRatio(fg, bg s.Color) float64 {
	l1 := relativeLuminance(fg)
	l2 := relativeLuminance(bg)
	if l1 < l2 {
		l1, l2 = l2, l1
	}
	return (l1 + 0.05) / (l2 + 0.05)
}

func TestThemeWCAGContrastAndGlassAlpha(t *testing.T) {
	for _, style := range AllStyles {
		pal := BuildPalette(style, true, "", "")
		light, dark := pal.ToMyGoThemes(13)

		for modeName, th := range map[string]*ui.Theme{"light": light, "dark": dark} {
			if ratio := contrastRatio(th.Text, th.Background); ratio < 7.0 {
				t.Errorf("%s/%s Text on Background contrast = %.2f, want >= 7.0 (AAA)", style, modeName, ratio)
			}
			if ratio := contrastRatio(th.Text, th.Surface); ratio < 7.0 {
				t.Errorf("%s/%s Text on Surface contrast = %.2f, want >= 7.0 (AAA)", style, modeName, ratio)
			}
			if ratio := contrastRatio(th.TextMuted, th.Background); ratio < 4.5 {
				t.Errorf("%s/%s TextMuted on Background contrast = %.2f, want >= 4.5 (AA)", style, modeName, ratio)
			}
			if style.HasGlass() {
				if ratio := contrastRatio(th.TextMuted, th.Surface); ratio < 4.5 {
					t.Errorf("%s/%s glass TextMuted on Surface contrast = %.2f, want >= 4.5 (AA)", style, modeName, ratio)
				}
			}
		}

		for _, role := range []string{"title", "sidebar"} {
			lCol, dCol, ok := GlassSurfaceColor(style, role).Pair()
			if !ok {
				t.Fatalf("%s role %q did not return LightDark pair", style, role)
			}
			if lCol.A >= 128 || dCol.A >= 128 {
				t.Errorf("%s role %q expected translucent alpha < 0.50 (128), got light=%d dark=%d", style, role, lCol.A, dCol.A)
			}
		}

		popL, popD, ok := GlassSurfaceColor(style, "popover").Pair()
		if !ok {
			t.Fatalf("%s popover did not return LightDark pair", style)
		}
		if popL.A < 229 || popD.A < 229 {
			t.Errorf("%s popover expected high-opacity alpha >= 0.90 (229), got light=%d dark=%d", style, popL.A, popD.A)
		}

		if panelCol := GlassSurfaceColor(style, "panel"); panelCol != s.Palette.Background {
			t.Errorf("%s panel color = %+v, want s.Palette.Background", style, panelCol)
		}
	}
}

func TestThemeSourceFor(t *testing.T) {
	if got := ThemeSourceFor(ModeLight); got != mygo.ThemeLight {
		t.Fatalf("ThemeSourceFor(ModeLight) = %q, want %q", got, mygo.ThemeLight)
	}
	if got := ThemeSourceFor(ModeDark); got != mygo.ThemeDark {
		t.Fatalf("ThemeSourceFor(ModeDark) = %q, want %q", got, mygo.ThemeDark)
	}
	if got := ThemeSourceFor(ModeSystem); got != mygo.ThemeSystem {
		t.Fatalf("ThemeSourceFor(ModeSystem) = %q, want %q", got, mygo.ThemeSystem)
	}
	if got := ThemeSourceFor(""); got != mygo.ThemeSystem {
		t.Fatalf("ThemeSourceFor(\"\") = %q, want %q", got, mygo.ThemeSystem)
	}
}
