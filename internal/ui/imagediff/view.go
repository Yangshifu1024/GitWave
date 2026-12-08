package imagediff

import (
	"fmt"
	"path/filepath"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
)

// CompareMode selects how before/after images are presented.
type CompareMode int

const (
	ModeSideBySide CompareMode = iota
	ModeSwipe
	ModeOnionSkin
)

var supportedImageExts = map[string]bool{
	".png":  true,
	".jpg":  true,
	".jpeg": true,
	".gif":  true,
	".webp": true,
	".bmp":  true,
	".ico":  true,
	".svg":  true,
}

// IsImagePath reports whether relPath has a supported image file extension.
func IsImagePath(relPath string) bool {
	ext := strings.ToLower(filepath.Ext(strings.TrimSpace(relPath)))
	return supportedImageExts[ext]
}

// ImageMeta summarizes decoded dimensions and encoded byte size.
type ImageMeta struct {
	Src    ui.ImageSource
	Width  int
	Height int
	Bytes  int64
}

// DecodeBytes decodes raw image bytes using MyGo's image decoder and captures dimensions.
func DecodeBytes(data []byte) ImageMeta {
	if len(data) == 0 {
		return ImageMeta{}
	}
	src, err := ui.DecodeImage(data)
	if err != nil || src == nil {
		return ImageMeta{Bytes: int64(len(data))}
	}
	w, h := ui.ImageSize(src)
	return ImageMeta{
		Src:    src,
		Width:  int(w),
		Height: int(h),
		Bytes:  int64(len(data)),
	}
}

// FormatSizeDelta formats the byte-size difference and percentage delta between old and new images.
func FormatSizeDelta(oldBytes, newBytes int64) string {
	switch {
	case oldBytes <= 0 && newBytes <= 0:
		return "0 B"
	case oldBytes <= 0:
		return fmt.Sprintf("0 B → %s (+100%%)", humanBytes(newBytes))
	case newBytes <= 0:
		return fmt.Sprintf("%s → 0 B (-100%%)", humanBytes(oldBytes))
	default:
		pct := float64(newBytes-oldBytes) / float64(oldBytes) * 100.0
		return fmt.Sprintf("%s → %s (%+.1f%%)", humanBytes(oldBytes), humanBytes(newBytes), pct)
	}
}

func humanBytes(n int64) string {
	switch {
	case n < 1024:
		return fmt.Sprintf("%d B", n)
	case n < 1024*1024:
		return fmt.Sprintf("%.1f KiB", float64(n)/1024.0)
	default:
		return fmt.Sprintf("%.2f MiB", float64(n)/(1024.0*1024.0))
	}
}

// ViewState holds reactive state for an interactive image diff comparison view.
type ViewState struct {
	Path     *ui.Signal[string]
	OldMeta  *ui.Signal[ImageMeta]
	NewMeta  *ui.Signal[ImageMeta]
	Mode     *ui.Signal[int]
	SplitPct *ui.Signal[float64]
	Opacity  *ui.Signal[float64]
}

// NewViewState initializes a ViewState for comparing oldData and newData.
func NewViewState(relPath string, oldData, newData []byte) *ViewState {
	return &ViewState{
		Path:     ui.NewSignal(relPath),
		OldMeta:  ui.NewSignalFunc(DecodeBytes(oldData), nil),
		NewMeta:  ui.NewSignalFunc(DecodeBytes(newData), nil),
		Mode:     ui.NewSignal(int(ModeSideBySide)),
		SplitPct: ui.NewSignal(50.0),
		Opacity:  ui.NewSignal(0.5),
	}
}

// Render mounts the interactive image comparison view inside the current MyGo parent.
func Render(vs *ViewState, cat *i18n.Catalog) {
	t := func(k string, fallback string) func() string {
		if cat == nil {
			return func() string { return fallback }
		}
		return func() string {
			v := cat.R(k)
			if v == k {
				return fallback
			}
			return v
		}
	}

	ui.Column().Style(kit.FillAll, s.Padding(12), s.Gap(10)).Children(func() {
		ui.Row().Style(s.Gap(8), s.Align(s.Center), s.Wrap(true)).Children(func() {
			ui.Text(vs.Path).Style(s.FontWeight(s.Semibold), s.Grow(1))
			ui.Text(func() string {
				o := vs.OldMeta.Get()
				n := vs.NewMeta.Get()
				return fmt.Sprintf("%dx%d → %dx%d · %s", o.Width, o.Height, n.Width, n.Height, FormatSizeDelta(o.Bytes, n.Bytes))
			}).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted))
			ui.Dynamic(func() {
				ui.Segmented(
					vs.Mode,
					t("diff.image.sideBySide", "Side by Side")(),
					t("diff.image.swipe", "Swipe")(),
					t("diff.image.onionSkin", "Onion Skin")(),
				)
			})
		})

		ui.DynamicOn(func() int { return vs.Mode.Get() }, func(mode int) {
			oldLabel := t("diff.image.old", "Before")
			newLabel := t("diff.image.new", "After")
			emptyLabel := t("diff.image.empty", "Empty")
			noImageLabel := t("diff.image.cannotDisplay", "No image")
			switch CompareMode(mode) {
			case ModeSwipe:
				renderSwipeView(vs, oldLabel, newLabel)
			case ModeOnionSkin:
				renderOnionView(vs, t("diff.image.opacity", "Opacity"))
			default:
				renderSideBySide(vs, oldLabel, newLabel, emptyLabel, noImageLabel)
			}
		})
	})
}

func renderSideBySide(vs *ViewState, oldLabel, newLabel, emptyLabel, noImageLabel func() string) {
	ui.Row().Style(s.Grow(1), s.Width(s.Fill), s.Gap(12), s.Align(s.Stretch)).Children(func() {
		imagePanel(oldLabel, emptyLabel, noImageLabel, vs.OldMeta)
		imagePanel(newLabel, emptyLabel, noImageLabel, vs.NewMeta)
	})
}

func imagePanel(title, emptyLabel, noImageLabel func() string, meta *ui.Signal[ImageMeta]) {
	ui.Column().Style(s.Grow(1), s.Height(s.Fill), s.Gap(6), s.Padding(8), s.Radius(8), s.BorderWidth(1), s.BorderColor(s.Palette.Border)).Children(func() {
		ui.Row().Style(s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(title).Style(s.FontSize(12), s.FontWeight(s.Medium))
			ui.Text(func() string {
				m := meta.Get()
				if m.Bytes == 0 {
					return emptyLabel()
				}
				return fmt.Sprintf("%dx%d (%s)", m.Width, m.Height, humanBytes(m.Bytes))
			}).Style(kit.MutedSmall)
		})
		checkerboardCanvas(func() {
			ui.Show(func() bool { return meta.Get().Src != nil }, func() {
				ui.Image(func() ui.ImageSource { return meta.Get().Src }).Style(s.MaxWidth(s.Fill), s.MaxHeight(s.Fill))
			}, func() {
				ui.Text(noImageLabel).Style(kit.MutedSmall)
			})
		})
	})
}

func renderSwipeView(vs *ViewState, oldLabel, newLabel func() string) {
	ui.Column().Style(s.Grow(1), s.Width(s.Fill), s.Gap(8)).Children(func() {
		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.Text(oldLabel).Style(kit.MutedSmall)
			ui.Slider(vs.SplitPct, 0, 100).Style(s.Grow(1))
			ui.Text(newLabel).Style(kit.MutedSmall)
			ui.Textf("%.0f%%", vs.SplitPct).Style(kit.MonoSmall, s.Width(42), s.TextAlign(s.End))
		})
		checkerboardCanvas(func() {
			ui.Box().Style(s.Position(s.Absolute), s.Top(0), s.Right(0), s.Bottom(0), s.Left(0), s.Align(s.Center), s.Justify(s.Center)).Children(func() {
				ui.Show(func() bool { return vs.OldMeta.Get().Src != nil }, func() {
					ui.Image(func() ui.ImageSource { return vs.OldMeta.Get().Src }).Style(s.MaxWidth(s.Fill), s.MaxHeight(s.Fill))
				})
			})
			ui.Box().Style(
				s.Position(s.Absolute),
				s.Top(0), s.Right(0), s.Bottom(0), s.Left(0),
				s.Align(s.Center),
				s.Justify(s.Center),
				s.ClipInset(func() s.Inset {
					rightPct := float32(100.0 - vs.SplitPct.Get())
					return s.Inset{Right: rightPct, Percent: true}
				}),
			).Children(func() {
				ui.Show(func() bool { return vs.NewMeta.Get().Src != nil }, func() {
					ui.Image(func() ui.ImageSource { return vs.NewMeta.Get().Src }).Style(s.MaxWidth(s.Fill), s.MaxHeight(s.Fill))
				})
			})
		})
	})
}

func renderOnionView(vs *ViewState, opacityLabel func() string) {
	ui.Column().Style(s.Grow(1), s.Width(s.Fill), s.Gap(8)).Children(func() {
		ui.Row().Style(s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.Text(opacityLabel).Style(kit.MutedSmall)
			ui.Slider(vs.Opacity, 0, 1).Style(s.Grow(1))
			ui.Text(func() string {
				return fmt.Sprintf("%.0f%%", vs.Opacity.Get()*100)
			}).Style(kit.MonoSmall, s.Width(42), s.TextAlign(s.End))
		})
		checkerboardCanvas(func() {
			ui.Box().Style(s.Position(s.Absolute), s.Top(0), s.Right(0), s.Bottom(0), s.Left(0), s.Align(s.Center), s.Justify(s.Center)).Children(func() {
				ui.Show(func() bool { return vs.OldMeta.Get().Src != nil }, func() {
					ui.Image(func() ui.ImageSource { return vs.OldMeta.Get().Src }).Style(s.MaxWidth(s.Fill), s.MaxHeight(s.Fill))
				})
			})
			ui.Box().Style(
				s.Position(s.Absolute),
				s.Top(0), s.Right(0), s.Bottom(0), s.Left(0),
				s.Align(s.Center),
				s.Justify(s.Center),
				s.Opacity(func() float32 { return float32(vs.Opacity.Get()) }),
			).Children(func() {
				ui.Show(func() bool { return vs.NewMeta.Get().Src != nil }, func() {
					ui.Image(func() ui.ImageSource { return vs.NewMeta.Get().Src }).Style(s.MaxWidth(s.Fill), s.MaxHeight(s.Fill))
				})
			})
		})
	})
}

func checkerboardCanvas(content func()) {
	ui.Box().Style(
		s.Grow(1),
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.Radius(6),
		s.Overflow(s.Clip),
		s.Align(s.Center),
		s.Justify(s.Center),
	).Draw(func(p *ui.Painter, r ui.Rect) {
		lightTile := s.RGBA(235, 238, 242, 1)
		darkTile := s.RGBA(212, 217, 224, 1)
		if p.Theme() != nil && p.Theme().Dark {
			lightTile = s.RGBA(42, 46, 52, 1)
			darkTile = s.RGBA(30, 33, 38, 1)
		}
		const size float32 = 12
		p.Fill(r, lightTile, 6)
		cols := int(r.W/size) + 1
		rows := int(r.H/size) + 1
		for y := 0; y < rows; y++ {
			for x := 0; x < cols; x++ {
				if (x+y)%2 == 1 {
					tile := ui.Rect{
						X: r.X + float32(x)*size,
						Y: r.Y + float32(y)*size,
						W: size,
						H: size,
					}
					p.Fill(tile, darkTile, 0)
				}
			}
		}
	}).Children(content)
}
