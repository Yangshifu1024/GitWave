package imagediff

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"image"
	"os"
	"path/filepath"
	"strings"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/kit"
)

// MaxImageDiffBytes caps raw image blob / worktree reads for image diff previews.
const MaxImageDiffBytes int64 = 8 * 1024 * 1024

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

// ImageMeta summarizes decoded dimensions, encoded byte size, and load/size failure flags.
type ImageMeta struct {
	Src       ui.ImageSource
	Width     int
	Height    int
	Bytes     int64
	TooLarge  bool
	LoadError bool
}

// MetaFromLoad classifies a loaded image payload or read error into an ImageMeta.
func MetaFromLoad(data []byte, found bool, err error, tooLarge bool) ImageMeta {
	if tooLarge {
		return ImageMeta{TooLarge: true}
	}
	if err != nil {
		if errors.Is(err, os.ErrNotExist) || errors.Is(err, context.Canceled) {
			return ImageMeta{}
		}
		return ImageMeta{LoadError: true}
	}
	if !found || len(data) == 0 {
		return ImageMeta{}
	}
	return DecodeBytes(data)
}

// DecodeBytes decodes raw image bytes using MyGo's image decoder and captures dimensions.
func DecodeBytes(data []byte) (meta ImageMeta) {
	if len(data) == 0 {
		return ImageMeta{}
	}
	defer func() {
		if recover() != nil {
			meta = ImageMeta{Bytes: int64(len(data))}
		}
	}()
	if cfg, _, err := image.DecodeConfig(bytes.NewReader(data)); err == nil {
		if cfg.Width <= 0 || cfg.Height <= 0 {
			return ImageMeta{Bytes: int64(len(data))}
		}
		if int64(cfg.Width) > maxImagePixels/int64(cfg.Height) {
			return ImageMeta{Bytes: int64(len(data)), TooLarge: true}
		}
	}
	var (
		src      ui.ImageSource
		tooLarge bool
	)
	if isAnimatedWebP(data) {
		src, tooLarge = decodeAnimatedWebPFirstFrame(data)
	} else {
		decoded, err := ui.DecodeImage(data)
		if err == nil && decoded != nil {
			src = decoded
		} else {
			src, tooLarge = decodeAnimatedWebPFirstFrame(data)
		}
	}
	if src == nil {
		return ImageMeta{Bytes: int64(len(data)), TooLarge: tooLarge}
	}
	var w, h int
	if bm, ok := src.(*ui.Bitmap); ok {
		w, h = bm.Size()
	} else {
		fw, fh := ui.ImageSize(src)
		w, h = int(fw), int(fh)
	}
	return ImageMeta{
		Src:    src,
		Width:  w,
		Height: h,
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
	Loading  *ui.Signal[bool]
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
		Loading:  ui.NewSignal(false),
		Mode:     ui.NewSignal(int(ModeSideBySide)),
		SplitPct: ui.NewSignal(50.0),
		Opacity:  ui.NewSignal(0.5),
	}
}

// RenderOptions configures optional chrome when embedding the image comparison view.
type RenderOptions struct {
	HidePath bool
}

// Render mounts the interactive image comparison view inside the current MyGo parent.
func Render(vs *ViewState, cat *i18n.Catalog) {
	RenderWithOptions(vs, cat, RenderOptions{})
}

// RenderWithOptions mounts the interactive image comparison view with display options.
func RenderWithOptions(vs *ViewState, cat *i18n.Catalog, opts RenderOptions) {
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
	isLoading := func() bool {
		return vs.Loading != nil && vs.Loading.Get()
	}
	loadingLabel := t("diff.image.loading", "Loading…")
	tooLargeLabel := t("diff.image.tooLarge", "Image too large to display")

	ui.Column().Style(
		s.Grow(1),
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.MinWidth(0),
		s.MinHeight(0),
		s.Overflow(s.Clip),
		s.Padding(12),
		s.Gap(10),
	).Children(func() {
		headerAttrs := []s.Attr{s.Width(s.Fill), s.Gap(8), s.Align(s.Center), s.Wrap(true)}
		if opts.HidePath {
			headerAttrs = append(headerAttrs, s.Justify(s.SpaceBetween))
		}
		ui.Row().Style(headerAttrs...).Children(func() {
			if !opts.HidePath {
				ui.Text(vs.Path).
					Tooltip(vs.Path).
					Style(s.FontWeight(s.Semibold), s.SingleLine(true), s.Grow(1), s.MinWidth(0))
			}
			ui.Text(func() string {
				if isLoading() {
					return loadingLabel()
				}
				o := vs.OldMeta.Get()
				n := vs.NewMeta.Get()
				if o.TooLarge || n.TooLarge {
					return tooLargeLabel()
				}
				return fmt.Sprintf("%dx%d → %dx%d · %s", o.Width, o.Height, n.Width, n.Height, FormatSizeDelta(o.Bytes, n.Bytes))
			}).Style(kit.MonoSmall, s.TextColor(s.Palette.TextMuted), s.SingleLine(true), s.MinWidth(0))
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
			oldLabel := t("diff.image.old", "Old")
			newLabel := t("diff.image.new", "New")
			emptyLabel := t("diff.image.empty", "Empty")
			noImageLabel := t("diff.image.cannotDisplay", "Unable to display this image")
			switch CompareMode(mode) {
			case ModeSwipe:
				renderSwipeView(vs, oldLabel, newLabel, loadingLabel, tooLargeLabel, noImageLabel, isLoading)
			case ModeOnionSkin:
				renderOnionView(vs, oldLabel, newLabel, t("diff.image.opacity", "Opacity"), loadingLabel, tooLargeLabel, noImageLabel, isLoading)
			default:
				renderSideBySide(vs, oldLabel, newLabel, emptyLabel, noImageLabel, loadingLabel, tooLargeLabel, isLoading)
			}
		})
	})
}

func renderSideBySide(vs *ViewState, oldLabel, newLabel, emptyLabel, noImageLabel, loadingLabel, tooLargeLabel func() string, loading func() bool) {
	ui.Row().Style(
		s.Grow(1),
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.MinWidth(0),
		s.MinHeight(0),
		s.Gap(12),
		s.Align(s.Stretch),
	).Children(func() {
		imagePanel(oldLabel, emptyLabel, noImageLabel, loadingLabel, tooLargeLabel, loading, vs.OldMeta)
		imagePanel(newLabel, emptyLabel, noImageLabel, loadingLabel, tooLargeLabel, loading, vs.NewMeta)
	})
}

func imagePanel(title, emptyLabel, noImageLabel, loadingLabel, tooLargeLabel func() string, loading func() bool, meta *ui.Signal[ImageMeta]) {
	ui.Column().Style(
		s.Grow(1),
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.MinWidth(0),
		s.MinHeight(0),
		s.Overflow(s.Clip),
		s.Gap(6),
		s.Padding(8),
		s.Radius(8),
		s.BorderWidth(1),
		s.BorderColor(s.Palette.Border),
	).Children(func() {
		ui.Row().Style(s.Width(s.Fill), s.Gap(8), s.Align(s.Center), s.Justify(s.SpaceBetween)).Children(func() {
			ui.Text(title).Style(s.FontSize(12), s.FontWeight(s.Medium), s.SingleLine(true), s.NoShrink(true))
			ui.Text(func() string {
				if loading() {
					return loadingLabel()
				}
				m := meta.Get()
				switch {
				case m.TooLarge:
					return tooLargeLabel()
				case m.LoadError:
					return noImageLabel()
				case m.Bytes == 0:
					return emptyLabel()
				default:
					return fmt.Sprintf("%dx%d (%s)", m.Width, m.Height, humanBytes(m.Bytes))
				}
			}).Style(kit.MutedSmall, s.SingleLine(true), s.MinWidth(0))
		})
		checkerboardCanvas(func() {
			ui.Show(func() bool { return !loading() && meta.Get().Src != nil }, func() {
				ui.Image(func() ui.ImageSource { return meta.Get().Src }).
					Fit(ui.ScaleDown).
					Label(title).
					Style(s.Width(s.Fill), s.Height(s.Fill))
			}, func() {
				ui.Text(func() string {
					if loading() {
						return loadingLabel()
					}
					m := meta.Get()
					switch {
					case m.TooLarge:
						return tooLargeLabel()
					case m.Bytes == 0 && !m.LoadError:
						return emptyLabel()
					default:
						return noImageLabel()
					}
				}).Style(kit.MutedSmall)
			})
		})
	})
}

func renderSwipeView(vs *ViewState, oldLabel, newLabel, loadingLabel, tooLargeLabel, noImageLabel func() string, loading func() bool) {
	ui.Column().Style(
		s.Grow(1),
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.MinWidth(0),
		s.MinHeight(0),
		s.Gap(8),
	).Children(func() {
		ui.Row().Style(s.Width(s.Fill), s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.Text(oldLabel).Style(kit.MutedSmall)
			ui.Slider(vs.SplitPct, 0, 100).Style(s.Grow(1))
			ui.Text(newLabel).Style(kit.MutedSmall)
			ui.Textf("%.0f%%", vs.SplitPct).Style(kit.MonoSmall, s.Width(42), s.TextAlign(s.End))
		})
		checkerboardCanvas(func() {
			// Old image clipped to the left side [0 .. SplitPct%].
			// Gate on non-zero width outside the clipped Box so 0% -> 100% unmounts cleanly instead of hitting zero-width clip caching.
			ui.Show(func() bool {
				pct := max(0.0, min(100.0, vs.SplitPct.Get()))
				return !loading() && vs.OldMeta.Get().Src != nil && float32(100.0-pct) < 100
			}, func() {
				ui.Box().Style(
					s.Position(s.Absolute),
					s.Top(0), s.Right(0), s.Bottom(0), s.Left(0),
					s.Align(s.Center),
					s.Justify(s.Center),
					s.ClipInset(func() s.Inset {
						pct := max(0.0, min(100.0, vs.SplitPct.Get()))
						return s.Inset{Right: float32(100.0 - pct), Percent: true}
					}),
				).Children(func() {
					ui.Image(func() ui.ImageSource { return vs.OldMeta.Get().Src }).
						Fit(ui.ScaleDown).
						Label(oldLabel).
						Style(s.Width(s.Fill), s.Height(s.Fill))
				})
			})
			// New image clipped to the right side [SplitPct% .. 100%].
			ui.Show(func() bool {
				pct := max(0.0, min(100.0, vs.SplitPct.Get()))
				return !loading() && vs.NewMeta.Get().Src != nil && float32(pct) < 100
			}, func() {
				ui.Box().Style(
					s.Position(s.Absolute),
					s.Top(0), s.Right(0), s.Bottom(0), s.Left(0),
					s.Align(s.Center),
					s.Justify(s.Center),
					s.ClipInset(func() s.Inset {
						pct := max(0.0, min(100.0, vs.SplitPct.Get()))
						return s.Inset{Left: float32(pct), Percent: true}
					}),
				).Children(func() {
					ui.Image(func() ui.ImageSource { return vs.NewMeta.Get().Src }).
						Fit(ui.ScaleDown).
						Label(newLabel).
						Style(s.Width(s.Fill), s.Height(s.Fill))
				})
			})
			// Crisp vertical split divider centered at SplitPct%.
			ui.Box().IgnoreInput(true).AccessHidden(true).Style(
				s.Position(s.Absolute),
				s.Top(0),
				s.Bottom(0),
				s.Left(func() s.Length {
					pct := max(0.0, min(100.0, vs.SplitPct.Get()))
					return s.Percent(float32(pct))
				}),
				s.Margin(0, 0, 0, -1),
				s.Width(2),
				s.Background(s.Palette.Accent),
			)
			overlayStatusFallback(vs, loadingLabel, tooLargeLabel, noImageLabel, loading)
		})
	})
}

func renderOnionView(vs *ViewState, oldLabel, newLabel, opacityLabel, loadingLabel, tooLargeLabel, noImageLabel func() string, loading func() bool) {
	ui.Column().Style(
		s.Grow(1),
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.MinWidth(0),
		s.MinHeight(0),
		s.Gap(8),
	).Children(func() {
		ui.Row().Style(s.Width(s.Fill), s.Gap(8), s.Align(s.Center)).Children(func() {
			ui.Text(opacityLabel).Style(kit.MutedSmall)
			ui.Slider(vs.Opacity, 0, 1).Style(s.Grow(1))
			ui.Text(func() string {
				return fmt.Sprintf("%.0f%%", vs.Opacity.Get()*100)
			}).Style(kit.MonoSmall, s.Width(42), s.TextAlign(s.End))
		})
		checkerboardCanvas(func() {
			ui.Box().Style(s.Position(s.Absolute), s.Top(0), s.Right(0), s.Bottom(0), s.Left(0), s.Align(s.Center), s.Justify(s.Center)).Children(func() {
				ui.Show(func() bool { return !loading() && vs.OldMeta.Get().Src != nil }, func() {
					ui.Image(func() ui.ImageSource { return vs.OldMeta.Get().Src }).
						Fit(ui.ScaleDown).
						Label(oldLabel).
						Style(s.Width(s.Fill), s.Height(s.Fill))
				})
			})
			ui.Box().Style(
				s.Position(s.Absolute),
				s.Top(0), s.Right(0), s.Bottom(0), s.Left(0),
				s.Align(s.Center),
				s.Justify(s.Center),
				s.Opacity(func() float32 { return float32(vs.Opacity.Get()) }),
			).Children(func() {
				ui.Show(func() bool { return !loading() && vs.NewMeta.Get().Src != nil }, func() {
					ui.Image(func() ui.ImageSource { return vs.NewMeta.Get().Src }).
						Fit(ui.ScaleDown).
						Label(newLabel).
						Style(s.Width(s.Fill), s.Height(s.Fill))
				})
			})
			overlayStatusFallback(vs, loadingLabel, tooLargeLabel, noImageLabel, loading)
		})
	})
}

func overlayStatusFallback(vs *ViewState, loadingLabel, tooLargeLabel, noImageLabel func() string, loading func() bool) {
	ui.Show(loading, func() {
		ui.Text(loadingLabel).Style(kit.MutedSmall)
	}, func() {
		ui.Show(func() bool {
			o, n := vs.OldMeta.Get(), vs.NewMeta.Get()
			if o.Src != nil || n.Src != nil {
				return false
			}
			return o.TooLarge || n.TooLarge || o.LoadError || n.LoadError || o.Bytes > 0 || n.Bytes > 0
		}, func() {
			ui.Text(func() string {
				o, n := vs.OldMeta.Get(), vs.NewMeta.Get()
				if o.TooLarge || n.TooLarge {
					return tooLargeLabel()
				}
				return noImageLabel()
			}).Style(kit.MutedSmall)
		})
	})
}

func checkerboardCanvas(content func()) {
	ui.Box().Style(
		s.Grow(1),
		s.Width(s.Fill),
		s.Height(s.Fill),
		s.MinWidth(0),
		s.MinHeight(0),
		s.Radius(6),
		s.Overflow(s.Clip),
		s.Align(s.Center),
		s.Justify(s.Center),
	).Draw(func(p *ui.Painter, r ui.Rect) {
		if r.W <= 0 || r.H <= 0 {
			return
		}
		lightTile := s.RGBA(235, 238, 242, 1)
		darkTile := s.RGBA(212, 217, 224, 1)
		if p.Theme() != nil && p.Theme().Dark {
			lightTile = s.RGBA(42, 46, 52, 1)
			darkTile = s.RGBA(30, 33, 38, 1)
		}
		const size float32 = 12
		p.Clip(r, 6, func() {
			p.Fill(r, lightTile, 0)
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
		})
	}).Children(content)
}
