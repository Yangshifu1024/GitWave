package imagediff

import (
	"bytes"
	"image"
	"image/color"
	"image/png"
	"math"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
)

func makePNG(t *testing.T, w, h int, c color.RGBA) []byte {
	t.Helper()
	img := image.NewRGBA(image.Rect(0, 0, w, h))
	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			img.SetRGBA(x, y, c)
		}
	}
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		t.Fatalf("encode png: %v", err)
	}
	return buf.Bytes()
}

func makeTransparentPNGWithCenter(t *testing.T, w, h, cw, ch int, c color.RGBA) []byte {
	t.Helper()
	img := image.NewNRGBA(image.Rect(0, 0, w, h))
	x0 := (w - cw) / 2
	y0 := (h - ch) / 2
	for y := y0; y < y0+ch; y++ {
		for x := x0; x < x0+cw; x++ {
			if x >= 0 && x < w && y >= 0 && y < h {
				img.SetNRGBA(x, y, color.NRGBA{R: c.R, G: c.G, B: c.B, A: c.A})
			}
		}
	}
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		t.Fatalf("encode transparent png: %v", err)
	}
	return buf.Bytes()
}

func findTextContaining(t *testing.T, tt *ui.Tester, substr string) (string, ui.Rect) {
	t.Helper()
	for _, txt := range tt.Texts() {
		if strings.Contains(txt, substr) {
			r, ok := tt.Find(txt)
			if !ok {
				t.Fatalf("Find(%q) failed even though Texts() contained it", txt)
			}
			return txt, r
		}
	}
	t.Fatalf("no text containing %q in %q", substr, tt.Texts())
	return "", ui.Rect{}
}

func pixelBoundsMatching(img *image.RGBA, match func(r, g, b, a uint8) bool) (image.Rectangle, int) {
	b := img.Bounds()
	var (
		rect  image.Rectangle
		count int
	)
	for y := b.Min.Y; y < b.Max.Y; y++ {
		rowOff := (y - b.Min.Y) * img.Stride
		for x := b.Min.X; x < b.Max.X; x++ {
			off := rowOff + (x-b.Min.X)*4
			r, g, bl, a := img.Pix[off], img.Pix[off+1], img.Pix[off+2], img.Pix[off+3]
			if match(r, g, bl, a) {
				if count == 0 {
					rect = image.Rect(x, y, x+1, y+1)
				} else {
					if x < rect.Min.X {
						rect.Min.X = x
					}
					if y < rect.Min.Y {
						rect.Min.Y = y
					}
					if x+1 > rect.Max.X {
						rect.Max.X = x + 1
					}
					if y+1 > rect.Max.Y {
						rect.Max.Y = y + 1
					}
				}
				count++
			}
		}
	}
	return rect, count
}

func isRedPixel(r, g, b, a uint8) bool {
	return r > 210 && g < 45 && b < 45 && a > 220
}

func isGreenPixel(r, g, b, a uint8) bool {
	return g > 210 && r < 45 && b < 45 && a > 220
}

func isMagentaPixel(r, g, b, a uint8) bool {
	return r > 210 && g < 45 && b > 210 && a > 220
}

func isBlendedRedGreenPixel(r, g, b, a uint8) bool {
	return r >= 95 && r <= 165 && g >= 95 && g <= 165 && b < 35 && a > 220
}

func assertNoSignalLeaks(t *testing.T, tt *ui.Tester) {
	t.Helper()
	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestImageDiffHelpersAndHeadlessModes(t *testing.T) {
	for _, p := range []string{"logo.PNG", "icon.svg", "banner.webp", "shot.jpeg", "a/b.ico"} {
		if !IsImagePath(p) {
			t.Fatalf("expected IsImagePath(%q) = true", p)
		}
	}
	if IsImagePath("main.go") {
		t.Fatal("main.go should not be an image path")
	}

	delta := FormatSizeDelta(100, 150)
	if !strings.Contains(delta, "+50.0%") {
		t.Fatalf("unexpected delta: %q", delta)
	}

	oldB := makePNG(t, 4, 4, color.RGBA{R: 255, A: 255})
	newB := makePNG(t, 8, 8, color.RGBA{G: 255, A: 255})
	vs := NewViewState("assets/logo.png", oldB, newB)
	cat := i18n.NewCatalog("en")

	tt := ui.NewTester(func() {
		Render(vs, cat)
	}, 720, 480)
	t.Cleanup(tt.Close)

	if !tt.HasText("assets/logo.png") {
		t.Fatalf("expected filename in image diff, texts=%q", tt.Texts())
	}
	if err := tt.Click("Swipe"); err != nil {
		t.Fatalf("switch to Swipe mode failed: %v", err)
	}
	if CompareMode(vs.Mode.Peek()) != ModeSwipe {
		t.Fatalf("expected ModeSwipe, got %v", vs.Mode.Peek())
	}
	if err := tt.Click("Onion Skin"); err != nil {
		t.Fatalf("switch to Onion Skin mode failed: %v", err)
	}
	if CompareMode(vs.Mode.Peek()) != ModeOnionSkin {
		t.Fatalf("expected ModeOnionSkin, got %v", vs.Mode.Peek())
	}

	assertNoSignalLeaks(t, tt)
}

func TestImageDiffAdded1920x1080SideBySideENAndZH(t *testing.T) {
	newPNG := makePNG(t, 1920, 1080, color.RGBA{R: 255, G: 0, B: 255, A: 255})
	for _, tc := range []struct {
		locale   string
		oldLabel string
		newLabel string
		emptyLbl string
	}{
		{locale: "en", oldLabel: "Old", newLabel: "New", emptyLbl: "Empty"},
		{locale: "zh-CN", oldLabel: "旧版本", newLabel: "新版本", emptyLbl: "空"},
	} {
		t.Run(tc.locale, func(t *testing.T) {
			vs := NewViewState("apps/client/public/assets/ui/character_bg.webp", nil, newPNG)
			cat := i18n.NewCatalog(tc.locale)
			const vpW, vpH = 900, 560

			tt := ui.NewTester(func() {
				Render(vs, cat)
			}, vpW, vpH)
			t.Cleanup(tt.Close)

			oldR, ok := tt.Find(tc.oldLabel)
			if !ok {
				t.Fatalf("missing %q header, texts=%q", tc.oldLabel, tt.Texts())
			}
			newR, ok := tt.Find(tc.newLabel)
			if !ok {
				t.Fatalf("missing %q header, texts=%q", tc.newLabel, tt.Texts())
			}
			if oldR.H >= 30 || newR.H >= 30 {
				t.Fatalf("panel header wrapped vertically: old=%+v new=%+v", oldR, newR)
			}
			if math.Abs(float64(oldR.Y-newR.Y)) > 4 {
				t.Fatalf("panel headers not aligned: old=%+v new=%+v", oldR, newR)
			}
			// 50/50 split: Left starts near padding+panel padding (~20), Right starts near 456.
			if oldR.X > 60 {
				t.Fatalf("left panel shifted right unexpectedly: old=%+v", oldR)
			}
			if newR.X < float32(vpW/2-20) || newR.X > float32(vpW/2+40) {
				t.Fatalf("right panel not split near 50/50: new=%+v vpW=%d", newR, vpW)
			}
			_, rightMetaR := findTextContaining(t, tt, "1920x1080 (")
			if rightMetaR.H >= 30 {
				t.Fatalf("right metadata wrapped vertically: %+v", rightMetaR)
			}
			if rightMetaR.X <= newR.X+newR.W || rightMetaR.X+rightMetaR.W > float32(vpW) {
				t.Fatalf("right metadata out of panel/viewport bounds: meta=%+v new=%+v", rightMetaR, newR)
			}
			if _, emptyR := findTextContaining(t, tt, tc.emptyLbl); emptyR.X > float32(vpW/2) {
				t.Fatalf("left empty placeholder crossed into right half: %+v", emptyR)
			}

			img := tt.Image()
			pxRect, count := pixelBoundsMatching(img, isMagentaPixel)
			if count < 20000 {
				t.Fatalf("expected scaled 1920x1080 image pixels in right panel, got count=%d rect=%v", count, pxRect)
			}
			if pxRect.Min.X < int(vpW/2) || pxRect.Max.X > vpW-12 {
				t.Fatalf("right image crossed split boundary or viewport edge: rect=%v vpW=%d", pxRect, vpW)
			}
			if pxRect.Max.Y > vpH-12 {
				t.Fatalf("right image clipped past bottom padding: rect=%v vpH=%d", pxRect, vpH)
			}
			gotRatio := float64(pxRect.Dx()) / float64(pxRect.Dy())
			if math.Abs(gotRatio-16.0/9.0) > 0.08 {
				t.Fatalf("scaled aspect ratio = %.3f, want ~1.778 (rect=%v)", gotRatio, pxRect)
			}
			rightPanelCenter := float64(vpW/2+6+vpW-12) / 2.0
			pxCenterX := float64(pxRect.Min.X+pxRect.Max.X) / 2.0
			if math.Abs(pxCenterX-rightPanelCenter) > 10 {
				t.Fatalf("image not centered horizontally in right panel: imgCenter=%.1f panelCenter=%.1f rect=%v", pxCenterX, rightPanelCenter, pxRect)
			}

			assertNoSignalLeaks(t, tt)
		})
	}

	// RenderWithOptions HidePath omits path text while retaining dimensions & mode switcher.
	vs := NewViewState("apps/client/public/assets/ui/character_bg.webp", nil, newPNG)
	ttHide := ui.NewTester(func() {
		RenderWithOptions(vs, i18n.NewCatalog("en"), RenderOptions{HidePath: true})
	}, 900, 560)
	t.Cleanup(ttHide.Close)
	if ttHide.HasText("character_bg.webp") {
		t.Fatalf("expected HidePath to omit duplicate path, texts=%q", ttHide.Texts())
	}
	if !ttHide.HasText("0x0 → 1920x1080") || !ttHide.HasText("Side by Side") {
		t.Fatalf("expected dimension summary and mode switcher with HidePath, texts=%q", ttHide.Texts())
	}
	assertNoSignalLeaks(t, ttHide)
}

func TestImageDiffLargeBothSidesDeletedExtremeAspectsAndSVG(t *testing.T) {
	cat := i18n.NewCatalog("en")

	t.Run("Both4000x3000", func(t *testing.T) {
		oldB := makePNG(t, 4000, 3000, color.RGBA{R: 255, A: 255})
		newB := makePNG(t, 4000, 3000, color.RGBA{G: 255, A: 255})
		vs := NewViewState("hero.png", oldB, newB)
		const vpW, vpH = 960, 560
		tt := ui.NewTester(func() { Render(vs, cat) }, vpW, vpH)
		t.Cleanup(tt.Close)

		img := tt.Image()
		redR, redN := pixelBoundsMatching(img, isRedPixel)
		greenR, greenN := pixelBoundsMatching(img, isGreenPixel)
		if redN < 20000 || greenN < 20000 {
			t.Fatalf("missing rendered pixels: red=%d green=%d", redN, greenN)
		}
		if redR.Max.X >= vpW/2 || greenR.Min.X < vpW/2 {
			t.Fatalf("4000x3000 images crossed 50/50 split: red=%v green=%v", redR, greenR)
		}
		if math.Abs(float64(redR.Dx())/float64(redR.Dy())-4.0/3.0) > 0.08 {
			t.Fatalf("left 4000x3000 aspect distorted: %v", redR)
		}
		if math.Abs(float64(greenR.Dx())/float64(greenR.Dy())-4.0/3.0) > 0.08 {
			t.Fatalf("right 4000x3000 aspect distorted: %v", greenR)
		}
		assertNoSignalLeaks(t, tt)
	})

	t.Run("Deleted1920x1080", func(t *testing.T) {
		oldB := makePNG(t, 1920, 1080, color.RGBA{R: 255, A: 255})
		vs := NewViewState("removed.png", oldB, nil)
		const vpW, vpH = 900, 560
		tt := ui.NewTester(func() { Render(vs, cat) }, vpW, vpH)
		t.Cleanup(tt.Close)

		oldHdr, ok1 := tt.Find("Old")
		newHdr, ok2 := tt.Find("New")
		if !ok1 || !ok2 || newHdr.X < float32(vpW/2-20) || oldHdr.H >= 30 || newHdr.H >= 30 {
			t.Fatalf("deleted layout headers broken: old=%+v new=%+v", oldHdr, newHdr)
		}
		redR, redN := pixelBoundsMatching(tt.Image(), isRedPixel)
		if redN < 20000 || redR.Max.X >= vpW/2 {
			t.Fatalf("deleted old image misaligned or missing: rect=%v count=%d", redR, redN)
		}
		assertNoSignalLeaks(t, tt)
	})

	t.Run("ExtremeAspectRatios", func(t *testing.T) {
		tallB := makePNG(t, 500, 3000, color.RGBA{R: 255, A: 255})
		wideB := makePNG(t, 3000, 200, color.RGBA{G: 255, A: 255})
		vs := NewViewState("sprite.png", tallB, wideB)
		const vpW, vpH = 900, 560
		tt := ui.NewTester(func() { Render(vs, cat) }, vpW, vpH)
		t.Cleanup(tt.Close)

		img := tt.Image()
		tallR, tallN := pixelBoundsMatching(img, isRedPixel)
		wideR, wideN := pixelBoundsMatching(img, isGreenPixel)
		if tallN < 500 || wideN < 500 {
			t.Fatalf("missing extreme aspect pixels: tall=%d(%v) wide=%d(%v)", tallN, tallR, wideN, wideR)
		}
		if tallR.Max.X >= vpW/2 || wideR.Min.X < vpW/2 || wideR.Max.X > vpW-12 || tallR.Max.Y > vpH-12 {
			t.Fatalf("extreme images overflowed panels: tall=%v wide=%v", tallR, wideR)
		}
		if tallR.Dy() <= tallR.Dx() {
			t.Fatalf("expected portrait box for 500x3000, got %v", tallR)
		}
		if wideR.Dx() <= wideR.Dy()*5 {
			t.Fatalf("expected wide landscape box for 3000x200, got %v", wideR)
		}
		assertNoSignalLeaks(t, tt)
	})

	t.Run("SVG1920x1080", func(t *testing.T) {
		svgDoc := `<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1920 1080"><rect width="1920" height="1080" fill="#00ff00"/></svg>`
		parsed, err := ui.ParseSVG([]byte(svgDoc))
		if err != nil {
			t.Fatalf("ParseSVG failed: %v", err)
		}
		vs := &ViewState{
			Path:     ui.NewSignal("vector/banner.svg"),
			OldMeta:  ui.NewSignalFunc(ImageMeta{}, nil),
			NewMeta:  ui.NewSignalFunc(ImageMeta{Src: parsed, Width: 1920, Height: 1080, Bytes: int64(len(svgDoc))}, nil),
			Loading:  ui.NewSignal(false),
			Mode:     ui.NewSignal(int(ModeSideBySide)),
			SplitPct: ui.NewSignal(50.0),
			Opacity:  ui.NewSignal(0.5),
		}
		const vpW, vpH = 900, 560
		tt := ui.NewTester(func() { Render(vs, cat) }, vpW, vpH)
		t.Cleanup(tt.Close)

		greenR, greenN := pixelBoundsMatching(tt.Image(), isGreenPixel)
		if greenN < 15000 || greenR.Min.X < vpW/2 || greenR.Max.X > vpW-12 {
			t.Fatalf("SVG scaled outside right panel: rect=%v count=%d", greenR, greenN)
		}
		assertNoSignalLeaks(t, tt)
	})
}

func TestImageDiffScaleDownPreservesSmallIcon1To1(t *testing.T) {
	oldB := makePNG(t, 32, 32, color.RGBA{R: 255, A: 255})
	newB := makePNG(t, 32, 32, color.RGBA{G: 255, A: 255})
	vs := NewViewState("icons/tray.png", oldB, newB)
	tt := ui.NewTester(func() { Render(vs, i18n.NewCatalog("en")) }, 800, 500)
	t.Cleanup(tt.Close)

	img := tt.Image()
	redR, _ := pixelBoundsMatching(img, isRedPixel)
	greenR, _ := pixelBoundsMatching(img, isGreenPixel)
	if redR.Dx() < 30 || redR.Dx() > 34 || redR.Dy() < 30 || redR.Dy() > 34 {
		t.Fatalf("expected 32x32 old icon without upscaling, got %v", redR)
	}
	if greenR.Dx() < 30 || greenR.Dx() > 34 || greenR.Dy() < 30 || greenR.Dy() > 34 {
		t.Fatalf("expected 32x32 new icon without upscaling, got %v", greenR)
	}
	assertNoSignalLeaks(t, tt)
}

func TestImageDiffSwipeOrientationClipAndDivider(t *testing.T) {
	oldB := makePNG(t, 1920, 1080, color.RGBA{R: 255, A: 255})
	newB := makePNG(t, 1920, 1080, color.RGBA{G: 255, A: 255})
	vs := NewViewState("swipe.png", oldB, newB)
	vs.Mode.Set(int(ModeSwipe))
	vs.SplitPct.Set(50)

	const vpW, vpH = 800, 500
	tt := ui.NewTester(func() { Render(vs, i18n.NewCatalog("en")) }, vpW, vpH)
	t.Cleanup(tt.Close)

	// 50%: Left half is Old (red), Right half is New (green), split near canvas center (~400).
	img50 := tt.Image()
	redR, redN := pixelBoundsMatching(img50, isRedPixel)
	greenR, greenN := pixelBoundsMatching(img50, isGreenPixel)
	if redN < 20000 || greenN < 20000 {
		t.Fatalf("expected both halves rendered at 50%% swipe: red=%d(%v) green=%d(%v)", redN, redR, greenN, greenR)
	}
	if redR.Max.X > vpW/2+4 {
		t.Fatalf("Old image bled into right half at 50%%: red=%v", redR)
	}
	if greenR.Min.X < vpW/2-4 {
		t.Fatalf("New image bled into left half at 50%%: green=%v", greenR)
	}
	if redR.Min.X < 12 || greenR.Max.X > vpW-12 {
		t.Fatalf("swipe image clipped outside canvas padding: red=%v green=%v", redR, greenR)
	}

	// 0%: all New (green), zero Old (red).
	vs.SplitPct.Set(0)
	tt.Frame()
	_, red0 := pixelBoundsMatching(tt.Image(), isRedPixel)
	_, green0 := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if red0 != 0 || green0 < 40000 {
		t.Fatalf("at 0%% expected only New image, got red=%d green=%d", red0, green0)
	}

	// 100%: all Old (red), zero New (green).
	vs.SplitPct.Set(100)
	tt.Frame()
	_, red100 := pixelBoundsMatching(tt.Image(), isRedPixel)
	_, green100 := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if green100 != 0 || red100 < 40000 {
		t.Fatalf("at 100%% expected only Old image, got red=%d green=%d", red100, green100)
	}

	// Round-trip back to 50% after reaching 100% -> New remounts and renders on right half cleanly.
	vs.SplitPct.Set(50)
	tt.Frame()
	redRT, redRTN := pixelBoundsMatching(tt.Image(), isRedPixel)
	greenRT, greenRTN := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if redRTN < 20000 || greenRTN < 20000 || redRT.Max.X > vpW/2+4 || greenRT.Min.X < vpW/2-4 {
		t.Fatalf("round-trip 100%% -> 50%% broke split: red=%v(%d) green=%v(%d)", redRT, redRTN, greenRT, greenRTN)
	}

	// Transparent New must NOT allow Old to bleed into right half.
	vs.SplitPct.Set(50)
	vs.OldMeta.Set(DecodeBytes(makePNG(t, 200, 200, color.RGBA{R: 255, A: 255})))
	vs.NewMeta.Set(DecodeBytes(makeTransparentPNGWithCenter(t, 200, 200, 40, 40, color.RGBA{G: 255, A: 255})))
	tt.Frame()
	redTransR, redTransN := pixelBoundsMatching(tt.Image(), isRedPixel)
	greenTransR, greenTransN := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if redTransN == 0 || redTransR.Max.X > vpW/2+2 {
		t.Fatalf("opaque Old bled into right half beneath transparent New: red=%v (n=%d)", redTransR, redTransN)
	}
	if greenTransN == 0 || greenTransR.Min.X < vpW/2-2 {
		t.Fatalf("transparent New center missing from right half: green=%v (n=%d)", greenTransR, greenTransN)
	}

	// Narrow resize keeps centered rendering intact.
	tt.Resize(320, 240)
	tt.Frame()
	redSmall, redSmallN := pixelBoundsMatching(tt.Image(), isRedPixel)
	greenSmall, greenSmallN := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if redSmallN == 0 || greenSmallN == 0 || redSmall.Max.X > 162 || greenSmall.Min.X < 158 {
		t.Fatalf("narrow 320x240 swipe layout broken: red=%v(%d) green=%v(%d)", redSmall, redSmallN, greenSmall, greenSmallN)
	}

	assertNoSignalLeaks(t, tt)
}

func TestImageDiffOnionSkinDynamicSwapAndNarrowResize(t *testing.T) {
	oldB := makePNG(t, 1920, 1080, color.RGBA{R: 255, A: 255})
	newB := makePNG(t, 1920, 1080, color.RGBA{G: 255, A: 255})
	vs := NewViewState("onion.png", oldB, newB)
	vs.Mode.Set(int(ModeOnionSkin))

	const vpW, vpH = 800, 500
	tt := ui.NewTester(func() { Render(vs, i18n.NewCatalog("en")) }, vpW, vpH)
	t.Cleanup(tt.Close)

	vs.Opacity.Set(0)
	tt.Frame()
	red0, red0N := pixelBoundsMatching(tt.Image(), isRedPixel)
	_, green0N := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if red0N < 40000 || green0N != 0 || red0.Max.X > vpW-12 {
		t.Fatalf("onion 0%% expected centered red only, got red=%v(%d) green=%d", red0, red0N, green0N)
	}

	vs.Opacity.Set(1)
	tt.Frame()
	_, red1N := pixelBoundsMatching(tt.Image(), isRedPixel)
	green1, green1N := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if green1N < 40000 || red1N != 0 || green1.Max.X > vpW-12 {
		t.Fatalf("onion 100%% expected centered green only, got red=%d green=%v(%d)", red1N, green1, green1N)
	}

	vs.Opacity.Set(0.5)
	tt.Frame()
	blendR, blendN := pixelBoundsMatching(tt.Image(), isBlendedRedGreenPixel)
	if blendN < 40000 || math.Abs(float64(blendR.Dx())/float64(blendR.Dy())-16.0/9.0) > 0.08 {
		t.Fatalf("onion 50%% expected blended 16:9 area, got rect=%v count=%d", blendR, blendN)
	}

	// Switch back to Side by Side and dynamically swap 64x64 -> 1920x1080 -> 0x0.
	vs.Mode.Set(int(ModeSideBySide))
	vs.OldMeta.Set(DecodeBytes(makePNG(t, 64, 64, color.RGBA{R: 255, A: 255})))
	vs.NewMeta.Set(DecodeBytes(makePNG(t, 64, 64, color.RGBA{G: 255, A: 255})))
	tt.Frame()

	vs.OldMeta.Set(ImageMeta{})
	vs.NewMeta.Set(DecodeBytes(newB))
	tt.Frame()
	magR, magN := pixelBoundsMatching(tt.Image(), isGreenPixel)
	if magN < 20000 || magR.Min.X < vpW/2 {
		t.Fatalf("dynamic swap to 1920x1080 broke right panel: rect=%v n=%d", magR, magN)
	}

	vs.NewMeta.Set(ImageMeta{})
	tt.Frame()
	if !tt.HasText("0x0 → 0x0") {
		t.Fatalf("expected 0x0 → 0x0 after clearing meta, texts=%q", tt.Texts())
	}

	// Narrow 320x240 Side by Side should not wrap panel headers vertically.
	vs.NewMeta.Set(DecodeBytes(newB))
	tt.Resize(320, 240)
	tt.Frame()
	beforeR, ok1 := tt.Find("Old")
	afterR, ok2 := tt.Find("New")
	if !ok1 || !ok2 || beforeR.H >= 30 || afterR.H >= 30 || afterR.X <= beforeR.X+beforeR.W {
		t.Fatalf("narrow 320x240 side-by-side headers collapsed: old=%+v new=%+v", beforeR, afterR)
	}

	assertNoSignalLeaks(t, tt)
}

func TestImageDiffCheckerboardRoundedCornerClip(t *testing.T) {
	vs := NewViewState("empty.png", nil, nil)
	const vpW, vpH = 360, 260
	tt := ui.NewTester(func() { Render(vs, i18n.NewCatalog("en")) }, vpW, vpH)
	t.Cleanup(tt.Close)

	img := tt.Image()
	isCheckerTile := func(r, g, b, a uint8) bool {
		// lightTile = (235,238,242), darkTile = (212,217,224)
		return a == 255 && ((r == 212 && g == 217 && b == 224) || (r == 235 && g == 238 && b == 242))
	}
	tileR, tileN := pixelBoundsMatching(img, isCheckerTile)
	if tileN == 0 {
		t.Fatalf("expected checkerboard tiles inside panels, found none")
	}
	// Outer window padding (12px) + panel padding (8px) = 20px border margin; tiles must stay strictly inside.
	if tileR.Min.X < 18 || tileR.Min.Y < 40 || tileR.Max.X > vpW-18 || tileR.Max.Y > vpH-18 {
		t.Fatalf("checkerboard tiles bled past panel margins: rect=%v vp=%dx%d", tileR, vpW, vpH)
	}
	// Check exact 1px outer corners of tileR bounding box: because checkerboard has Radius(6),
	// corner (Min.X, Min.Y) and (Max.X-1, Max.Y-1) must NOT be dark/light tile color.
	corners := [][2]int{
		{tileR.Min.X, tileR.Min.Y},
		{tileR.Max.X - 1, tileR.Min.Y},
		{tileR.Min.X, tileR.Max.Y - 1},
		{tileR.Max.X - 1, tileR.Max.Y - 1},
	}
	for _, pt := range corners {
		c := img.RGBAAt(pt[0], pt[1])
		if isCheckerTile(c.R, c.G, c.B, c.A) {
			t.Fatalf("checkerboard tile bled into rounded corner pixel (%d,%d) RGBA=%+v rect=%v", pt[0], pt[1], c, tileR)
		}
	}

	assertNoSignalLeaks(t, tt)
}

func TestImageDiffHidePathWrapDarkThemeAndSliderInteraction(t *testing.T) {
	oldB := makePNG(t, 1920, 1080, color.RGBA{R: 255, A: 255})
	newB := makePNG(t, 1920, 1080, color.RGBA{R: 255, G: 0, B: 255, A: 255})
	vs := NewViewState("apps/client/public/assets/ui/character_bg.webp", nil, newB)
	cat := i18n.NewCatalog("en")

	// 1. Narrow HidePath=true wraps metadata + segmented control cleanly within viewport without breaking 50/50 split.
	const narrowW, narrowH = 380, 300
	tt := ui.NewTester(func() {
		RenderWithOptions(vs, cat, RenderOptions{HidePath: true})
	}, narrowW, narrowH)
	t.Cleanup(tt.Close)

	_, metaR := findTextContaining(t, tt, "0x0 → 1920x1080")
	segR, ok := tt.Find("Side by Side")
	if !ok {
		t.Fatalf("missing Side by Side button, texts=%q", tt.Texts())
	}
	if metaR.X+metaR.W > float32(narrowW) || segR.X+segR.W > float32(narrowW) {
		t.Fatalf("HidePath header overflowed narrow %dpx viewport: meta=%+v seg=%+v", narrowW, metaR, segR)
	}
	oldR, ok1 := tt.Find("Old")
	newR, ok2 := tt.Find("New")
	if !ok1 || !ok2 || oldR.H >= 30 || newR.H >= 30 || newR.X <= oldR.X+oldR.W {
		t.Fatalf("narrow HidePath Side by Side panels collapsed: old=%+v new=%+v", oldR, newR)
	}
	magR, magN := pixelBoundsMatching(tt.Image(), isMagentaPixel)
	if magN < 2000 || magR.Min.X < narrowW/2 || magR.Max.X > narrowW-12 || magR.Max.Y > narrowH-12 {
		t.Fatalf("narrow HidePath image clipped or crossed split: rect=%v count=%d", magR, magN)
	}

	// 2. Dark theme checkerboard draws dark-palette tiles cleanly inside rounded corners.
	tt.Resize(640, 420)
	tt.SetDark(true)
	tt.Frame()
	darkImg := tt.Image()
	isDarkChecker := func(r, g, b, a uint8) bool {
		// lightTile = (42,46,52), darkTile = (30,33,38)
		return a == 255 && ((r == 42 && g == 46 && b == 52) || (r == 30 && g == 33 && b == 38))
	}
	isLightChecker := func(r, g, b, a uint8) bool {
		return a == 255 && ((r == 212 && g == 217 && b == 224) || (r == 235 && g == 238 && b == 242))
	}
	darkR, darkN := pixelBoundsMatching(darkImg, isDarkChecker)
	_, lightN := pixelBoundsMatching(darkImg, isLightChecker)
	if darkN == 0 || lightN != 0 {
		t.Fatalf("expected dark theme checkerboard tiles without light tiles, dark=%d(%v) light=%d", darkN, darkR, lightN)
	}
	for _, pt := range [][2]int{
		{darkR.Min.X, darkR.Min.Y},
		{darkR.Max.X - 1, darkR.Min.Y},
		{darkR.Min.X, darkR.Max.Y - 1},
		{darkR.Max.X - 1, darkR.Max.Y - 1},
	} {
		c := darkImg.RGBAAt(pt[0], pt[1])
		if isDarkChecker(c.R, c.G, c.B, c.A) {
			t.Fatalf("dark checkerboard bled into rounded corner (%d,%d) RGBA=%+v rect=%v", pt[0], pt[1], c, darkR)
		}
	}

	// 3. Swipe slider drag interaction + runtime locale toggle preserve mode & layout.
	tt.SetDark(false)
	vs.OldMeta.Set(DecodeBytes(oldB))
	tt.Frame()
	if err := tt.Click("Swipe"); err != nil {
		t.Fatalf("click Swipe: %v", err)
	}
	oldLblR, okOld := tt.Find("Old")
	newLblR, okNew := tt.Find("New")
	if !okOld || !okNew {
		t.Fatalf("missing swipe slider labels, texts=%q", tt.Texts())
	}
	trackStart := oldLblR.X + oldLblR.W + 12
	trackEnd := newLblR.X - 12
	trackY := oldLblR.Y + oldLblR.H/2
	tt.Drag(ui.Point{X: (trackStart + trackEnd) * 0.5, Y: trackY}, ui.Point{X: trackStart + (trackEnd-trackStart)*0.85, Y: trackY})
	if vs.SplitPct.Peek() <= 60 {
		t.Fatalf("expected slider drag to advance SplitPct past 60%%, got %.1f", vs.SplitPct.Peek())
	}

	cat.SetLocale("zh-CN")
	tt.Frame()
	if CompareMode(vs.Mode.Peek()) != ModeSwipe || !tt.HasText("旧版本") || !tt.HasText("新版本") {
		t.Fatalf("runtime locale switch to zh-CN failed in Swipe mode: mode=%v texts=%q", vs.Mode.Peek(), tt.Texts())
	}
	cat.SetLocale("en")
	tt.Frame()
	if CompareMode(vs.Mode.Peek()) != ModeSwipe || !tt.HasText("Old") || !tt.HasText("New") {
		t.Fatalf("runtime locale switch back to en failed in Swipe mode: mode=%v texts=%q", vs.Mode.Peek(), tt.Texts())
	}

	assertNoSignalLeaks(t, tt)
}
