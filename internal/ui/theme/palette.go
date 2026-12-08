package theme

import (
	"runtime"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// Palette holds resolved MyGo-native material & typography metadata for a GitWave window.
type Palette struct {
	Style       Style
	NativeGlass bool
	FontSans    string
	FontMono    string
}

// NativeGlassSupported reports whether the host OS provides native window vibrancy.
func NativeGlassSupported() bool {
	return runtime.GOOS == "darwin" || runtime.GOOS == "windows"
}

// BuildPalette constructs a Palette preserving user font preferences while delegating
// colors, contrast, and spacing directly to MyGo's native theme system.
func BuildPalette(style Style, nativeGlass bool, sansPref, monoPref string) Palette {
	if style == "" {
		style = StyleDefault
	}
	sans, mono := ResolveFontPreference(sansPref, monoPref)
	return Palette{
		Style:       style,
		NativeGlass: nativeGlass,
		FontSans:    sans,
		FontMono:    mono,
	}
}

// GlassSurfaceColor returns translucent adaptive backdrop colors used when glass
// vibrancy is active so chrome remains legible while letting OS vibrancy show through.
func GlassSurfaceColor(style Style, role string) s.Color {
	switch role {
	case "title", "sidebar":
		if style == StyleLiquidGlass {
			return s.LightDark(s.RGBA(248, 251, 255, 0.22), s.RGBA(16, 20, 30, 0.36))
		}
		return s.LightDark(s.RGBA(255, 255, 255, 0.16), s.RGBA(20, 22, 28, 0.28))
	case "popover":
		return s.LightDark(s.RGBA(255, 255, 255, 0.92), s.RGBA(32, 32, 36, 0.92))
	default: // "panel"
		return s.Palette.Background
	}
}

// ToMyGoThemes constructs Light and Dark themes using MyGo's built-in LightTheme()/DarkTheme()
// and layers GitWave font preferences plus glass muted-text contrast adjustments on top.
func (p Palette) ToMyGoThemes(uiSize float32) (light, dark *ui.Theme) {
	if uiSize <= 0 {
		uiSize = 13
	}
	build := func(base *ui.Theme) *ui.Theme {
		t := *base
		t.FontSize = uiSize
		if p.FontSans != "" {
			t.Font = p.FontSans
		}
		if p.Style.HasGlass() {
			if base.Dark {
				t.TextMuted = s.Hex("#c4c4cc")
			} else {
				t.TextMuted = s.Hex("#4b5563")
			}
		}
		return &t
	}
	return build(ui.LightTheme()), build(ui.DarkTheme())
}

// VibrancyFor returns the MyGo window vibrancy material for a style on the given GOOS.
func VibrancyFor(style Style, goos string) mygo.Vibrancy {
	switch style {
	case StyleGlass:
		switch goos {
		case "darwin":
			return mygo.VibrancySidebar
		case "windows":
			return mygo.VibrancyMica
		default:
			return mygo.VibrancyNone
		}
	case StyleLiquidGlass:
		switch goos {
		case "darwin":
			return mygo.VibrancyGlass
		case "windows":
			return mygo.VibrancyAcrylic
		default:
			return mygo.VibrancyNone
		}
	default:
		return mygo.VibrancyNone
	}
}

// VibrancyTintFor returns the adaptive OS vibrancy tint color for a material style.
func VibrancyTintFor(style Style) string {
	if style == StyleLiquidGlass {
		return "light-dark(rgba(235, 244, 255, 0.24), rgba(14, 18, 28, 0.42))"
	}
	return ""
}

// ThemeSourceFor maps GitWave's Mode to MyGo's OS-level ThemeSource.
func ThemeSourceFor(mode Mode) mygo.ThemeSource {
	switch mode {
	case ModeLight:
		return mygo.ThemeLight
	case ModeDark:
		return mygo.ThemeDark
	default:
		return mygo.ThemeSystem
	}
}

// Store holds reactive theme & typography signals for a GitWave window.
type Store struct {
	Style    *ui.Signal[Style]
	Mode     *ui.Signal[Mode]
	SansFont *ui.Signal[string]
	MonoFont *ui.Signal[string]
	UISize   *ui.Signal[float32]
	MonoSize *ui.Signal[float32]
	Palette  *ui.Memo[Palette]
}

// NewStore creates a reactive theme store with MyGo-native defaults.
func NewStore(initialStyle Style, initialMode Mode, sansFont, monoFont string, uiSize, monoSize float32) *Store {
	if initialStyle == "" {
		initialStyle = StyleDefault
	}
	if initialMode == "" {
		initialMode = ModeSystem
	}
	if uiSize <= 0 {
		uiSize = 13
	}
	if monoSize <= 0 {
		monoSize = 12
	}
	st := &Store{
		Style:    ui.NewSignal(initialStyle),
		Mode:     ui.NewSignal(initialMode),
		SansFont: ui.NewSignal(sansFont),
		MonoFont: ui.NewSignal(monoFont),
		UISize:   ui.NewSignal(uiSize),
		MonoSize: ui.NewSignal(monoSize),
	}
	st.Palette = ui.NewMemoFunc(func() Palette {
		return BuildPalette(st.Style.Get(), NativeGlassSupported(), st.SansFont.Get(), st.MonoFont.Get())
	}, func(a, b Palette) bool {
		return a.Style == b.Style && a.NativeGlass == b.NativeGlass && a.FontSans == b.FontSans && a.FontMono == b.FontMono
	})
	return st
}

// ApplyToWindow pushes MyGo native themes adapted to OS accessibility/accent preferences
// and native window vibrancy onto a MyGo window/context.
func (st *Store) ApplyToWindow(c *ui.Context, win *mygo.Window) {
	if st == nil || c == nil {
		return
	}
	pal := st.Palette.Get()
	light, dark := pal.ToMyGoThemes(st.UISize.Get())
	prefs := c.Preferences()
	light = light.WithPreferences(prefs)
	dark = dark.WithPreferences(prefs)

	mode := st.Mode.Get()
	switch mode {
	case ModeLight:
		c.SetTheme(light)
	case ModeDark:
		c.SetTheme(dark)
	default:
		c.SetThemes(light, dark)
	}
	if win != nil {
		mygo.Theme.SetSource(ThemeSourceFor(mode))
		win.SetVibrancy(VibrancyFor(pal.Style, runtime.GOOS))
		_ = win.SetVibrancyTint(VibrancyTintFor(pal.Style))
	}
}
