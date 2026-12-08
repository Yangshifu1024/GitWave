package imagediff

import (
	"bytes"
	"image"
	"image/color"
	"image/png"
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
			img.Set(x, y, c)
		}
	}
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		t.Fatalf("encode png: %v", err)
	}
	return buf.Bytes()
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

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
