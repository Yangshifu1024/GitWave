package app

import (
	"context"
	"encoding/json"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

const (
	// StyleKey persists the 5-theme appearance style (`neutral`, `radix`, `neutral_glass`, `radix_glass`, `liquid_glass`).
	StyleKey = "gitwave-style"
)

// DesktopPreferences aggregates UI appearance, font, locale, shortcut, and layout settings.
type DesktopPreferences struct {
	Theme             string              `json:"theme"`
	Style             string              `json:"style"`
	FontSans          string              `json:"font_sans"`
	FontSansSize      string              `json:"font_sans_size"`
	UISize            float32             `json:"ui_size"`
	FontMono          string              `json:"font_mono"`
	FontMonoSize      string              `json:"font_mono_size"`
	Language          string              `json:"language"`
	AILanguage        string              `json:"ai_language"`
	Terminal          string              `json:"terminal"`
	Editor            string              `json:"editor"`
	Shortcuts         [4]string           `json:"shortcuts"`
	Layout            domain.LayoutRatios `json:"layout"`
	ShowResourceUsage bool                `json:"show_resource_usage"`
	AutoUpdate        bool                `json:"auto_update"`
}

// DefaultDesktopPreferences returns factory defaults for all desktop preferences.
func DefaultDesktopPreferences() DesktopPreferences {
	return DesktopPreferences{
		Theme:        "system",
		Style:        "neutral",
		FontSansSize: "16",
		UISize:       13,
		FontMonoSize: "12",
		Language:     "system",
		Shortcuts:    domain.DefaultShortcuts,
		AutoUpdate:   true,
	}
}

// GetDesktopPreferences loads desktop preferences from app_settings with v2 key fallback.
func (a *AppContext) GetDesktopPreferences(ctx context.Context) (DesktopPreferences, error) {
	prefs := DefaultDesktopPreferences()
	if a.Settings == nil {
		return prefs, nil
	}

	readStr := func(keys ...string) string {
		for _, k := range keys {
			raw, ok, err := a.Settings.Get(ctx, k)
			if err == nil && ok {
				var s string
				if json.Unmarshal([]byte(raw), &s) == nil {
					return s
				}
				return strings.Trim(raw, `"`)
			}
		}
		return ""
	}

	if v := readStr(domain.AppearanceKey); v == "system" || v == "light" || v == "dark" {
		prefs.Theme = v
	}
	if v := readStr(StyleKey); v != "" {
		switch v {
		case "neutral", "radix", "neutral_glass", "radix_glass", "liquid_glass":
			prefs.Style = v
		default:
			prefs.Style = "neutral"
		}
	}
	if v := readStr(domain.FontSans.Key()); v != "" {
		prefs.FontSans = domain.FontSans.Normalize(v)
	}
	if v := readStr(domain.FontSansSize.Key()); v != "" {
		if norm := domain.FontSansSize.Normalize(v); norm != "" {
			prefs.FontSansSize = norm
			if f, err := strconv.ParseFloat(norm, 32); err == nil {
				if uiSize, _, ok := domain.NormalizeUISize(strconv.FormatFloat(f*0.75, 'f', -1, 32)); ok {
					prefs.UISize = uiSize
				}
			}
		}
	}
	if v := readStr(domain.GoFontSansSizeKey); v != "" {
		if uiSize, _, ok := domain.NormalizeUISize(v); ok {
			prefs.UISize = uiSize
		}
	}
	if v := readStr(domain.FontMono.Key()); v != "" {
		prefs.FontMono = domain.FontMono.Normalize(v)
	}
	if v := readStr(domain.FontMonoSize.Key()); v != "" {
		if norm := domain.FontMonoSize.Normalize(v); norm != "" {
			prefs.FontMonoSize = norm
		}
	}
	if v := readStr(domain.LanguageKey); v == "en" || v == "zh-CN" || v == "system" {
		prefs.Language = v
	}
	if v := readStr(domain.ReplyLanguageKey); v != "" {
		if tag, ok := domain.SanitizeAILanguage(&v); ok {
			prefs.AILanguage = tag
		}
	}
	prefs.Terminal = readStr(domain.TerminalKey)
	prefs.Editor = readStr(domain.EditorKey)

	for _, key := range []string{domain.GoShortcutsKey, domain.ShortcutsKey} {
		if raw, ok, err := a.Settings.Get(ctx, key); err == nil && ok {
			var sc [4]string
			if json.Unmarshal([]byte(raw), &sc) == nil && sc[0] != "" {
				prefs.Shortcuts = sc
				break
			}
		}
	}
	for _, key := range []string{domain.GoLayoutKey, domain.LayoutKey} {
		if raw, ok, err := a.Settings.Get(ctx, key); err == nil && ok {
			var lr domain.LayoutRatios
			if json.Unmarshal([]byte(raw), &lr) == nil {
				prefs.Layout = lr
				break
			}
		}
	}

	if raw, ok, err := a.Settings.Get(ctx, domain.ShowResourceUsageKey); err == nil && ok {
		var b bool
		if json.Unmarshal([]byte(raw), &b) == nil {
			prefs.ShowResourceUsage = b
		}
	}
	if raw, ok, err := a.Settings.Get(ctx, domain.AutoUpdateKey); err == nil && ok {
		var b bool
		if json.Unmarshal([]byte(raw), &b) == nil {
			prefs.AutoUpdate = b
		}
	}
	return prefs, nil
}

// SavePreference saves a single JSON-encoded preference value under key.
func (a *AppContext) SavePreference(ctx context.Context, key string, val any) error {
	if a.Settings == nil {
		return nil
	}
	raw, err := json.Marshal(val)
	if err != nil {
		return domain.NewUnknownError(errcodes.PersistSerdeError, err.Error()).WithCause(err)
	}
	return a.Settings.Set(ctx, key, string(raw))
}

// SaveLayoutRatios persists workbench split ratios under gitwave.workbench_layout.
func (a *AppContext) SaveLayoutRatios(ctx context.Context, ratios domain.LayoutRatios) error {
	return a.SavePreference(ctx, domain.GoLayoutKey, ratios)
}
