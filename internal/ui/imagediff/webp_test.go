package imagediff

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/binary"
	"errors"
	"image/color"
	"os"
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
)

const (
	webpLossy4x3B64          = "UklGRjwAAABXRUJQVlA4IDAAAADQAQCdASoEAAMAAUAmJaACdLoB+AADsAD+8ut//NgVzXPv9//S4P0uD9Lg/9KQAAA="
	webpLosslessAlpha6x4B64  = "UklGRhwAAABXRUJQVlA4TA8AAAAvBcAAEAfQ/4gCBiKi/wEA"
	webpLossyAlpha6x4B64     = "UklGRl4AAABXRUJQVlA4WAoAAAAQAAAABQAAAwAAQUxQSAoAAAABB1DAiAhERP8DVlA4IC4AAACQAQCdASoGAAQAAUAmJaACdLoAA5gA/vtV4/+lwf/S4P/pcH/pcH8bss4bpAAA"
	webpAnimLossless8x6B64   = "UklGRoQAAABXRUJQVlA4WAoAAAACAAAABwAABQAAQU5JTQYAAAAAAAAAAABBTk1GKAAAAAAAAAAAAAcAAAUAAGQAAAJWUDhMDwAAAC8HQAEABxD9j/4HIqL/AQBBTk1GKAAAAAAAAAAAAAcAAAUAAGQAAABWUDhMDwAAAC8HQAEABxDR//4HIqL/AQA="
	webpAnimLossyAlpha8x6B64 = "UklGRugAAABXRUJQVlA4WAoAAAASAAAABwAABQAAQU5JTQYAAAAAAAAAAABBTk1GXAAAAAAAAAAAAAcAAAUAAGQAAAJBTFBICgAAAAEHUMCICERE/wNWUDggMgAAADABAJ0BKggABgABQCYloAADcAD+8ut///mwP/bz/wR6Af//0uD//pcH//S4P/SkAAAAQU5NRlgAAAAAAAAAAAAHAAAFAABkAAACQUxQSAoAAAABB1DAiAhERP8DVlA4IC4AAAAwAQCdASoIAAYAAUAmJaAAA3AA/vtV4///S4P/+lwf/9Lg/9Lg//rV5Vesq6AA"
)

func mustDecodeWebPB64(t *testing.T, b64 string) []byte {
	t.Helper()
	b, err := base64.StdEncoding.DecodeString(b64)
	if err != nil {
		t.Fatalf("decode base64: %v", err)
	}
	return b
}

func makeAnimatedWebPWithVP8X(canvasW, canvasH int, frameX, frameY, frameW, frameH int, framePayload []byte) []byte {
	var body bytes.Buffer

	var vp8x [18]byte
	copy(vp8x[0:4], "VP8X")
	binary.LittleEndian.PutUint32(vp8x[4:8], 10)
	vp8x[8] = webpVP8XAnimationBit | webpVP8XAlphaBit
	putUint24LE(vp8x[12:15], uint32(canvasW-1))
	putUint24LE(vp8x[15:18], uint32(canvasH-1))
	body.Write(vp8x[:])

	var anim [14]byte
	copy(anim[0:4], "ANIM")
	binary.LittleEndian.PutUint32(anim[4:8], 6)
	body.Write(anim[:])

	if len(framePayload) > 0 {
		var anmfHdr [24]byte
		copy(anmfHdr[0:4], "ANMF")
		binary.LittleEndian.PutUint32(anmfHdr[4:8], uint32(16+len(framePayload)))
		putUint24LE(anmfHdr[8:11], uint32(frameX/2))
		putUint24LE(anmfHdr[11:14], uint32(frameY/2))
		putUint24LE(anmfHdr[14:17], uint32(frameW-1))
		putUint24LE(anmfHdr[17:20], uint32(frameH-1))
		putUint24LE(anmfHdr[20:23], 100)
		body.Write(anmfHdr[:])
		body.Write(framePayload)
		if len(framePayload)&1 == 1 {
			body.WriteByte(0)
		}
	}

	var riffBuf bytes.Buffer
	riffBuf.WriteString("RIFF")
	var sz [4]byte
	binary.LittleEndian.PutUint32(sz[:], uint32(4+body.Len()))
	riffBuf.Write(sz[:])
	riffBuf.WriteString("WEBP")
	riffBuf.Write(body.Bytes())
	return riffBuf.Bytes()
}

func TestWebPDecodingVariants(t *testing.T) {
	cases := []struct {
		name  string
		b64   string
		wantW int
		wantH int
	}{
		{name: "lossy_vp8", b64: webpLossy4x3B64, wantW: 4, wantH: 3},
		{name: "lossless_alpha_vp8l", b64: webpLosslessAlpha6x4B64, wantW: 6, wantH: 4},
		{name: "lossy_alpha_vp8x", b64: webpLossyAlpha6x4B64, wantW: 6, wantH: 4},
		{name: "animated_lossless_first_frame", b64: webpAnimLossless8x6B64, wantW: 8, wantH: 6},
		{name: "animated_lossy_alpha_first_frame", b64: webpAnimLossyAlpha8x6B64, wantW: 8, wantH: 6},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			raw := mustDecodeWebPB64(t, tc.b64)
			meta := DecodeBytes(raw)
			if meta.Src == nil {
				t.Fatalf("expected non-nil ImageSource for %s", tc.name)
			}
			if meta.Width != tc.wantW || meta.Height != tc.wantH {
				t.Fatalf("got dimensions %dx%d, want %dx%d", meta.Width, meta.Height, tc.wantW, tc.wantH)
			}
			if meta.Bytes != int64(len(raw)) {
				t.Fatalf("got Bytes=%d, want %d", meta.Bytes, len(raw))
			}
		})
	}
}

func TestAnimatedWebPOffsetFirstFrame(t *testing.T) {
	lossless := mustDecodeWebPB64(t, webpLosslessAlpha6x4B64)
	// Strip the 12-byte RIFF/WEBP container header to obtain the standalone VP8L chunk.
	vp8lChunk := lossless[12:]

	renderCanvas := func(t *testing.T, data []byte) *ui.Tester {
		t.Helper()
		meta := DecodeBytes(data)
		if meta.Src == nil {
			t.Fatal("expected non-nil ImageSource for offset animated WebP")
		}
		if meta.Width != 10 || meta.Height != 8 {
			t.Fatalf("got dimensions %dx%d, want 10x8", meta.Width, meta.Height)
		}
		bm, ok := meta.Src.(*ui.Bitmap)
		if !ok {
			t.Fatalf("expected *ui.Bitmap, got %T", meta.Src)
		}
		tt := ui.NewTester(func() {
			ui.Box().Style(s.Width(10), s.Height(8), s.Background(s.RGB(255, 0, 0))).Children(func() {
				ui.Image(bm).Style(s.Width(10), s.Height(8))
			})
		}, 10, 8)
		t.Cleanup(tt.Close)
		return tt
	}

	t.Run("inside_canvas", func(t *testing.T) {
		tt := renderCanvas(t, makeAnimatedWebPWithVP8X(10, 8, 2, 2, 6, 4, vp8lChunk))
		rendered := tt.Image()
		if got := rendered.RGBAAt(0, 0); got != (color.RGBA{R: 255, G: 0, B: 0, A: 255}) {
			t.Fatalf("expected transparent canvas area outside offset frame at (0,0) to preserve red background, got %+v", got)
		}
		inside := rendered.RGBAAt(4, 4)
		if inside.G == 0 || inside.R == 255 {
			t.Fatalf("expected green-tinted composited pixel inside offset frame at (4,4), got %+v", inside)
		}
	})

	t.Run("partially_clipped_edge", func(t *testing.T) {
		tt := renderCanvas(t, makeAnimatedWebPWithVP8X(10, 8, 8, 6, 6, 4, vp8lChunk))
		rendered := tt.Image()
		if got := rendered.RGBAAt(0, 0); got != (color.RGBA{R: 255, G: 0, B: 0, A: 255}) {
			t.Fatalf("expected red background at (0,0), got %+v", got)
		}
		corner := rendered.RGBAAt(9, 7)
		if corner.G == 0 || corner.R == 255 {
			t.Fatalf("expected green-tinted clipped frame at (9,7), got %+v", corner)
		}
	})

	t.Run("completely_outside_canvas", func(t *testing.T) {
		tt := renderCanvas(t, makeAnimatedWebPWithVP8X(10, 8, 20, 20, 6, 4, vp8lChunk))
		rendered := tt.Image()
		if got := rendered.RGBAAt(0, 0); got != (color.RGBA{R: 255, G: 0, B: 0, A: 255}) {
			t.Fatalf("expected empty canvas preserving red at (0,0), got %+v", got)
		}
	})
}

func TestWebPMalformedAndDimensionBomb(t *testing.T) {
	lossless := mustDecodeWebPB64(t, webpLosslessAlpha6x4B64)
	vp8lChunk := lossless[12:]
	lossy := mustDecodeWebPB64(t, webpLossy4x3B64)
	vp8Chunk := lossy[12:]

	// Dimension bomb: 16384x16384 = 268,435,456 > maxImagePixels (64 MP).
	staticBomb := make([]byte, 12+18+len(vp8lChunk))
	copy(staticBomb[0:4], "RIFF")
	binary.LittleEndian.PutUint32(staticBomb[4:8], uint32(4+18+len(vp8lChunk)))
	copy(staticBomb[8:12], "WEBP")
	copy(staticBomb[12:16], "VP8X")
	binary.LittleEndian.PutUint32(staticBomb[16:20], 10)
	putUint24LE(staticBomb[24:27], 16383)
	putUint24LE(staticBomb[27:30], 16383)
	copy(staticBomb[30:], vp8lChunk)

	animBomb := makeAnimatedWebPWithVP8X(16384, 16384, 0, 0, 6, 4, vp8lChunk)
	frameBomb := makeAnimatedWebPWithVP8X(10, 10, 0, 0, 16384, 16384, vp8lChunk)
	badANMFLen := append([]byte(nil), mustDecodeWebPB64(t, webpAnimLossless8x6B64)...)
	// ANMF chunk starts at offset 44; bytes 48..52 hold ANMF chunkLen.
	binary.LittleEndian.PutUint32(badANMFLen[48:52], 9999)

	cases := []struct {
		name         string
		data         []byte
		wantTooLarge bool
	}{
		{name: "truncated_riff", data: []byte("RIFF\x10\x00\x00\x00WEBP")},
		{name: "corrupt_vp8", data: []byte("RIFF\x18\x00\x00\x00WEBPVP8 \x0c\x00\x00\x00bad-payload!")},
		{name: "truncated_anmf", data: func() []byte {
			anim := mustDecodeWebPB64(t, webpAnimLossless8x6B64)
			return anim[:75]
		}()},
		{name: "anmf_chunklen_past_eof", data: badANMFLen},
		{name: "corrupt_anmf_payload", data: makeAnimatedWebPWithVP8X(8, 6, 0, 0, 6, 4, vp8lChunk[:len(vp8lChunk)-8])},
		{name: "anmf_header_dimension_mismatch", data: makeAnimatedWebPWithVP8X(10, 10, 0, 0, 6, 4, vp8Chunk)},
		{name: "static_dimension_bomb", data: staticBomb, wantTooLarge: true},
		{name: "animated_dimension_bomb", data: animBomb, wantTooLarge: true},
		{name: "frame_dimension_bomb", data: frameBomb, wantTooLarge: true},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			meta := DecodeBytes(tc.data)
			if meta.Src != nil {
				t.Fatalf("expected nil Src for %s, got %dx%d", tc.name, meta.Width, meta.Height)
			}
			if meta.Width != 0 || meta.Height != 0 {
				t.Fatalf("expected 0x0 for %s, got %dx%d", tc.name, meta.Width, meta.Height)
			}
			if meta.Bytes != int64(len(tc.data)) {
				t.Fatalf("expected Bytes=%d for %s, got %d", len(tc.data), tc.name, meta.Bytes)
			}
			if meta.TooLarge != tc.wantTooLarge {
				t.Fatalf("expected TooLarge=%v for %s, got %v", tc.wantTooLarge, tc.name, meta.TooLarge)
			}
		})
	}
}

func TestMetaFromLoadAndStatusStatesHeadless(t *testing.T) {
	validWebP := mustDecodeWebPB64(t, webpLossy4x3B64)

	if m := MetaFromLoad(nil, false, nil, true); !m.TooLarge || m.Src != nil {
		t.Fatalf("expected TooLarge meta, got %+v", m)
	}
	if m := MetaFromLoad(nil, false, os.ErrNotExist, false); m.LoadError || m.TooLarge || m.Bytes != 0 {
		t.Fatalf("expected empty meta on ErrNotExist, got %+v", m)
	}
	if m := MetaFromLoad(nil, false, context.Canceled, false); m.LoadError || m.TooLarge || m.Bytes != 0 {
		t.Fatalf("expected empty meta on Canceled, got %+v", m)
	}
	if m := MetaFromLoad(nil, false, errors.New("read failed"), false); !m.LoadError || m.TooLarge {
		t.Fatalf("expected LoadError meta, got %+v", m)
	}
	if m := MetaFromLoad(nil, false, nil, false); m.LoadError || m.TooLarge || m.Bytes != 0 {
		t.Fatalf("expected empty meta when not found, got %+v", m)
	}
	if m := MetaFromLoad(validWebP, true, nil, false); m.Src == nil || m.Width != 4 || m.Height != 3 {
		t.Fatalf("expected 4x3 decoded meta, got %+v", m)
	}

	vs := NewViewState("assets/huge.webp", nil, nil)
	cat := i18n.NewCatalog("en")
	tt := ui.NewTester(func() {
		Render(vs, cat)
	}, 720, 480)
	t.Cleanup(tt.Close)

	vs.Loading.Set(true)
	tt.Frame()
	if !tt.HasText("Loading…") {
		t.Fatalf("expected Loading… while loading, texts=%q", tt.Texts())
	}

	vs.Loading.Set(false)
	vs.OldMeta.Set(MetaFromLoad(nil, false, nil, true))
	vs.NewMeta.Set(MetaFromLoad(nil, false, nil, false))
	tt.Frame()
	if !tt.HasText("Image too large to display") || !tt.HasText("Empty") {
		t.Fatalf("expected TooLarge and Empty labels, texts=%q", tt.Texts())
	}
	if tt.HasText("Unable to display this image") {
		t.Fatalf("unexpected Unable to display label for TooLarge+Empty, texts=%q", tt.Texts())
	}

	vs.OldMeta.Set(MetaFromLoad(nil, false, errors.New("boom"), false))
	tt.Frame()
	if !tt.HasText("Unable to display this image") {
		t.Fatalf("expected Unable to display label on LoadError, texts=%q", tt.Texts())
	}

	if err := tt.Click("Swipe"); err != nil {
		t.Fatalf("switch to Swipe failed: %v", err)
	}
	vs.NewMeta.Set(MetaFromLoad(nil, false, nil, true))
	vs.OldMeta.Set(MetaFromLoad(nil, false, nil, false))
	tt.Frame()
	if !tt.HasText("Image too large to display") {
		t.Fatalf("expected TooLarge fallback in Swipe view, texts=%q", tt.Texts())
	}
	vs.NewMeta.Set(MetaFromLoad(nil, false, errors.New("boom"), false))
	tt.Frame()
	if !tt.HasText("Unable to display this image") {
		t.Fatalf("expected Unable to display fallback in Swipe view on LoadError, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestWebPImageDiffViewHeadless(t *testing.T) {
	if !IsImagePath("assets/banner.WEBP") {
		t.Fatal("expected IsImagePath(\"assets/banner.WEBP\") = true")
	}

	oldB := mustDecodeWebPB64(t, webpLossy4x3B64)
	newB := mustDecodeWebPB64(t, webpLosslessAlpha6x4B64)
	vs := NewViewState("assets/banner.WEBP", oldB, newB)
	cat := i18n.NewCatalog("en")

	tt := ui.NewTester(func() {
		Render(vs, cat)
	}, 720, 480)
	t.Cleanup(tt.Close)

	if !tt.HasText("assets/banner.WEBP") {
		t.Fatalf("expected filename in image diff, texts=%q", tt.Texts())
	}
	if !tt.HasText("4x3 → 6x4") {
		t.Fatalf("expected WebP dimensions 4x3 → 6x4 in image diff, texts=%q", tt.Texts())
	}
	if tt.HasText("Unable to display this image") {
		t.Fatalf("unexpected decode failure placeholder, texts=%q", tt.Texts())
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
