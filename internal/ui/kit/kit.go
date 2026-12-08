package kit

import (
	"fmt"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/icons"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// Common reusable styles aligned with MyGo's native style.Palette tokens.
var (
	FillAll    = s.Of(s.Width(s.Fill), s.Height(s.Fill))
	RowCenter  = s.Of(s.Gap(6), s.Align(s.Center))
	MutedSmall = s.Of(s.FontSize(11), s.TextColor(s.Palette.TextMuted))
	MonoSmall  = s.Of(s.Font(theme.DefaultMonoFamily), s.FontSize(11))
	Card       = s.Of(
		s.Padding(12),
		s.Gap(8),
		s.Radius(8),
		s.Background(s.Palette.Surface),
		s.BorderWidth(1),
		s.BorderColor(s.Palette.Border),
	)
	BadgePill = s.Of(
		s.Padding(2, 6),
		s.Radius(6),
		s.FontSize(11),
		s.FontWeight(s.Medium),
		s.Background(s.Palette.SurfaceHover),
		s.TextColor(s.Palette.TextMuted),
	)
	BorderBottom = s.Of(s.BorderWidth(0, 0, 1, 0), s.BorderColor(s.Palette.Border))
	BorderTop    = s.Of(s.BorderWidth(1, 0, 0, 0), s.BorderColor(s.Palette.Border))
	BorderRight  = s.Of(s.BorderWidth(0, 1, 0, 0), s.BorderColor(s.Palette.Border))
)

// ApplyGlassChrome applies theme-aware native vibrancy transparency on chrome roles
// while keeping the main reading/editing panel on a crisp opaque content sheet.
func ApplyGlassChrome(el ui.Element, th *theme.Store, role string, _ float32) ui.Element {
	if th == nil {
		return el.Style(s.Background(s.Palette.Background))
	}
	var vibrant ui.Reader[bool]
	if cur := ui.Current(); cur != nil {
		vibrant = cur.Vibrancy()
	}
	return el.Style(s.Dynamic(func() s.Attr {
		pal := th.Palette.Get()
		isVibrant := vibrant != nil && vibrant.Get()
		switch role {
		case "panel":
			if pal.Style.IsLiquid() {
				return s.Of(
					s.Background(s.Palette.Background),
					s.Radius(10),
					s.BorderWidth(1),
					s.BorderColor(s.Palette.Border),
					s.Overflow(s.Clip),
				)
			}
			return s.Background(s.Palette.Background)
		case "title", "sidebar":
			if pal.Style.HasGlass() && isVibrant {
				return s.Background(theme.GlassSurfaceColor(pal.Style, role))
			}
			return s.Background(s.Palette.Surface)
		default:
			if pal.Style.HasGlass() && isVibrant {
				return s.Background(theme.GlassSurfaceColor(pal.Style, role))
			}
			return s.Background(s.Palette.Background)
		}
	}))
}

// ToolbarIconButton renders a compact icon-only button matching MyGo toolbar aesthetics.
// label accepts any ui.StringValue (e.g., string or func() string from st.Locale.TR).
func ToolbarIconButton[T ui.StringValue](svg *ui.SVG, label T, onClick func()) ui.Element {
	b := ui.Button("").Label(label).Tooltip(label).Style(
		s.Height(26),
		s.Width(28),
		s.Padding(0),
		s.Justify(s.Center),
		s.Align(s.Center),
		s.Background(s.Transparent),
		s.BorderWidth(0),
		s.Hover(s.Background(s.Palette.SurfaceHover)),
	)
	b.Children(func() {
		icons.Render(svg, 14)
	})
	if onClick != nil {
		b.OnClick(onClick)
	}
	return b
}

// GhostButton renders a quiet borderless action button inside headers or toolbars.
func GhostButton(svg *ui.SVG, textVal any, onClick func()) ui.Element {
	b := ui.Button("").Style(
		s.Height(26),
		s.Padding(0, 8),
		s.Gap(6),
		s.Align(s.Center),
		s.Background(s.Transparent),
		s.BorderWidth(0),
		s.Hover(s.Background(s.Palette.SurfaceHover)),
	)
	b.Children(func() {
		if svg != nil {
			icons.Render(svg, 14)
		}
		switch v := textVal.(type) {
		case string:
			if v != "" {
				ui.Text(v).Style(s.FontSize(12), s.SingleLine(true))
			}
		case func() string:
			ui.Text(v).Style(s.FontSize(12), s.SingleLine(true))
		}
	})
	if onClick != nil {
		b.OnClick(onClick)
	}
	return b
}

// DisclosureHeader renders a collapsible section header with a rotating chevron vector icon
// and an optional trailing action slot. The entire hovered row is clickable while inner trailing
// action buttons intercept their own clicks without bubbling.
func DisclosureHeader(title func() string, open *ui.Signal[bool], count func() int, trailing func()) {
	row := ui.Row().Style(
		s.Width(s.Fill),
		s.MinHeight(28),
		s.Padding(4, 6),
		s.Gap(4),
		s.Align(s.Center),
		s.Radius(6),
		s.Hover(s.Background(s.Palette.SurfaceHover)),
	).Children(func() {
		ui.Row().Style(s.Grow(1), s.Gap(4), s.Align(s.Center)).Children(func() {
			if open != nil {
				ui.Icon(icons.ChevronRight).Style(
					s.Width(12),
					s.Height(12),
					s.TextColor(s.Palette.TextMuted),
					s.Dynamic(func() s.Attr {
						if open.Get() {
							return s.Rotate(90)
						}
						return s.Rotate(0)
					}),
				)
			}
			ui.Text(title).Style(
				s.FontSize(11),
				s.FontWeight(s.Semibold),
				s.TextColor(s.Palette.TextMuted),
				s.SingleLine(true),
			)
			if count != nil {
				ui.Show(func() bool { return count() > 0 }, func() {
					ui.Badge(func() string { return fmt.Sprintf("%d", count()) })
				})
			}
		})
		if trailing != nil {
			trailing()
		}
	})
	if open != nil {
		row.OnClick(func() {
			open.Update(func(v bool) bool { return !v })
		})
	}
}

// SectionTitle renders a muted section header inside sidebars or lists.
func SectionTitle(label func() string) {
	ui.Text(label).Style(
		s.FontSize(11),
		s.FontWeight(s.Semibold),
		s.TextColor(s.Palette.TextMuted),
		s.Padding(6, 8, 4, 8),
	)
}

// DiffStatPill renders compact `+N -M` counts when non-zero.
func DiffStatPill(added, deleted uint32) {
	ui.Row().Style(s.Gap(4), s.Align(s.Center)).Children(func() {
		if added > 0 {
			ui.Text(fmt.Sprintf("+%d", added)).Style(
				s.Font(theme.DefaultMonoFamily),
				s.FontSize(11),
				s.TextColor(s.Palette.Success),
			)
		}
		if deleted > 0 {
			ui.Text(fmt.Sprintf("-%d", deleted)).Style(
				s.Font(theme.DefaultMonoFamily),
				s.FontSize(11),
				s.TextColor(s.Palette.Danger),
			)
		}
	})
}

// FileStatusIcon renders a crisp vector status icon colored by change kind.
func FileStatusIcon(kind string) {
	svg := icons.File
	col := s.Palette.TextMuted
	switch kind {
	case "modified":
		svg = icons.FileEdit
		col = s.Palette.Warning
	case "added":
		svg = icons.FilePlus
		col = s.Palette.Success
	case "deleted":
		svg = icons.FileMinus
		col = s.Palette.Danger
	case "renamed", "copied":
		svg = icons.File
		col = s.Palette.Accent
	case "untracked":
		svg = icons.FileQuestion
		col = s.Palette.Success
	}
	ui.Icon(svg).Style(s.Width(13), s.Height(13), s.TextColor(col))
}

// StatusLetterBadge keeps compatibility for text-letter callers while delegating to FileStatusIcon.
func StatusLetterBadge(kind string) {
	FileStatusIcon(kind)
}

// EmptyState renders a centered placeholder with title and description bindings.
func EmptyState(title, description func() string) {
	ui.Column().Style(
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.Align(s.Center),
		s.Justify(s.Center),
		s.Gap(6),
		s.Padding(24),
	).Children(func() {
		ui.Text(title).Style(s.FontSize(15), s.FontWeight(s.Semibold))
		ui.Text(description).Style(s.FontSize(12), s.TextColor(s.Palette.TextMuted), s.TextAlign(s.Center))
	})
}

// SelectOption maps an internal string value to a human-readable display label.
type SelectOption struct {
	Value string
	Label string
}

// LabeledSelect renders a dropdown matching MyGo's native Select while keeping
// stored option values separate from localized display labels.
func LabeledSelect(selected *ui.Signal[string], options []SelectOption) ui.Element {
	opts := append([]SelectOption(nil), options...)
	sel := ui.SelectBase(selected)
	el := sel.Trigger.Style(
		s.Direction(s.Horizontal),
		s.Align(s.Center),
		s.Justify(s.SpaceBetween),
		s.Gap(6),
		s.NoShrink(true),
		s.Padding(5, 10),
		s.Radius(6),
		s.MinWidth(140),
		s.Background(s.Palette.Surface),
		s.BorderWidth(1),
		s.BorderColor(s.Palette.Border),
		s.Hover(s.Background(s.Palette.SurfaceHover)),
		s.Pressed(s.Background(s.Palette.SurfacePressed)),
	)
	el.Children(func() {
		ui.Text(func() string {
			cur := selected.Get()
			for _, o := range opts {
				if o.Value == cur {
					return o.Label
				}
			}
			return cur
		}).Style(s.SingleLine(true))
		ui.Box().Style(s.Width(10), s.Height(10), s.NoShrink(true), s.AlignSelf(s.Center)).
			Draw(func(p *ui.Painter, r ui.Rect) {
				var path ui.Path
				path.MoveTo(r.X+r.W*0.1, r.Y+r.H*0.3).LineTo(r.X+r.W*0.5, r.Y+r.H*0.7).LineTo(r.X+r.W*0.9, r.Y+r.H*0.3)
				p.StrokePath(&path, 1.5, s.Palette.TextMuted)
			})
	})
	sel.Popup(func(panel ui.Element) {
		panel.Style(
			s.Padding(4),
			s.Radius(8),
			s.MinWidth(160),
			s.Overflow(s.Scroll),
			s.Background(s.Palette.Background),
			s.BorderWidth(1),
			s.BorderColor(s.Palette.Border),
			s.Shadow(s.BoxShadow{Y: 6, Blur: 20, Color: s.RGBA(0, 0, 0, 0.16)}),
		)
		for _, o := range opts {
			optCopy := o
			sel.Item(optCopy.Value).Label(optCopy.Label).Style(
				s.Direction(s.Horizontal),
				s.Align(s.Center),
				s.Gap(8),
				s.Padding(4, 8),
				s.MinHeight(24),
				s.Radius(5),
				s.Focused(s.Of(s.Background(s.Palette.Accent), s.TextColor(s.Palette.AccentText))),
			).Children(func() {
				ui.Text(func() string {
					if selected.Get() == optCopy.Value {
						return "✓"
					}
					return ""
				}).Style(s.Width(12), s.NoShrink(true))
				ui.Text(optCopy.Label).Style(s.SingleLine(true))
			})
		}
	})
	return el
}
