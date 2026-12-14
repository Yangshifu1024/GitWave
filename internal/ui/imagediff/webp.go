package imagediff

import (
	"bytes"
	"encoding/binary"
	"image"
	"image/draw"
	"io"
	"math"

	"github.com/egoist/mygo/ui"
	"golang.org/x/image/riff"
	"golang.org/x/image/webp"
)

const (
	// maxImagePixels caps decoded raster dimensions (~256 MiB RGBA) to prevent OOM from dimension bombs.
	maxImagePixels = 64 * 1024 * 1024

	webpVP8XAnimationBit = 1 << 1
	webpVP8XAlphaBit     = 1 << 4
)

var (
	fccWEBP = riff.FourCC{'W', 'E', 'B', 'P'}
	fccVP8X = riff.FourCC{'V', 'P', '8', 'X'}
	fccANMF = riff.FourCC{'A', 'N', 'M', 'F'}
	fccALPH = riff.FourCC{'A', 'L', 'P', 'H'}
)

// isAnimatedWebP reports whether data begins with a WebP VP8X header whose animation flag is set.
func isAnimatedWebP(data []byte) bool {
	return len(data) >= 30 &&
		string(data[0:4]) == "RIFF" &&
		string(data[8:12]) == "WEBP" &&
		string(data[12:16]) == "VP8X" &&
		binary.LittleEndian.Uint32(data[16:20]) == 10 &&
		(data[20]&webpVP8XAnimationBit) != 0
}

// decodeAnimatedWebPFirstFrame extracts and decodes the first ANMF frame of an animated WebP
// onto its canvas so animated WebP assets render their first frame consistently with animated GIFs.
// The second return value reports whether decoding was rejected due to exceeding maxImagePixels.
func decodeAnimatedWebPFirstFrame(data []byte) (ui.ImageSource, bool) {
	if len(data) < 12 || string(data[0:4]) != "RIFF" || string(data[8:12]) != "WEBP" {
		return nil, false
	}
	formType, r, err := riff.NewReader(bytes.NewReader(data))
	if err != nil || formType != fccWEBP {
		return nil, false
	}

	var (
		seenVP8X bool
		canvasW  int
		canvasH  int
	)
	for {
		chunkID, chunkLen, chunkData, err := r.Next()
		if err != nil {
			return nil, false
		}
		switch chunkID {
		case fccVP8X:
			if seenVP8X || chunkLen != 10 {
				return nil, false
			}
			seenVP8X = true
			var buf [10]byte
			if _, err := io.ReadFull(chunkData, buf[:]); err != nil {
				return nil, false
			}
			if (buf[0] & webpVP8XAnimationBit) == 0 {
				return nil, false
			}
			canvasW = int(readUint24LE(buf[4:7])) + 1
			canvasH = int(readUint24LE(buf[7:10])) + 1
			if canvasW <= 0 || canvasH <= 0 {
				return nil, false
			}
			if int64(canvasW) > maxImagePixels/int64(canvasH) {
				return nil, true
			}

		case fccANMF:
			if !seenVP8X || chunkLen < 16 || int64(chunkLen) > int64(len(data)) {
				return nil, false
			}
			var hdr [16]byte
			if _, err := io.ReadFull(chunkData, hdr[:]); err != nil {
				return nil, false
			}
			frameX := int(readUint24LE(hdr[0:3])) * 2
			frameY := int(readUint24LE(hdr[3:6])) * 2
			frameWMinus1 := readUint24LE(hdr[6:9])
			frameHMinus1 := readUint24LE(hdr[9:12])
			frameW, frameH := int(frameWMinus1)+1, int(frameHMinus1)+1
			if frameW <= 0 || frameH <= 0 {
				return nil, false
			}
			if int64(frameW) > maxImagePixels/int64(frameH) {
				return nil, true
			}
			payload := make([]byte, int(chunkLen)-16)
			if _, err := io.ReadFull(chunkData, payload); err != nil {
				return nil, false
			}
			singleFrame := buildSingleFrameWebP(payload, frameWMinus1, frameHMinus1)
			if len(singleFrame) == 0 {
				return nil, false
			}
			cfg, err := webp.DecodeConfig(bytes.NewReader(singleFrame))
			if err != nil || cfg.Width <= 0 || cfg.Height <= 0 {
				return nil, false
			}
			if int64(cfg.Width) > maxImagePixels/int64(cfg.Height) {
				return nil, true
			}
			if cfg.Width != frameW || cfg.Height != frameH {
				return nil, false
			}
			frameImg, err := webp.Decode(bytes.NewReader(singleFrame))
			if err != nil || frameImg == nil {
				return nil, false
			}
			b := frameImg.Bounds()
			if frameX == 0 && frameY == 0 && b.Dx() == canvasW && b.Dy() == canvasH {
				return ui.NewBitmap(frameImg), false
			}
			canvas := image.NewNRGBA(image.Rect(0, 0, canvasW, canvasH))
			dst := image.Rect(frameX, frameY, frameX+b.Dx(), frameY+b.Dy()).Intersect(canvas.Bounds())
			if !dst.Empty() {
				srcStart := b.Min.Add(dst.Min.Sub(image.Pt(frameX, frameY)))
				draw.Draw(canvas, dst, frameImg, srcStart, draw.Src)
			}
			return ui.NewBitmap(canvas), false
		}
	}
}

func buildSingleFrameWebP(payload []byte, wMinus1, hMinus1 uint32) []byte {
	hasAlpha := hasSubChunk(payload, fccALPH)
	extra := 0
	if hasAlpha {
		extra = 18
	}
	if uint64(len(payload)) > math.MaxUint32-4-uint64(extra) {
		return nil
	}
	buf := make([]byte, 0, 12+extra+len(payload))
	buf = append(buf, 'R', 'I', 'F', 'F', 0, 0, 0, 0, 'W', 'E', 'B', 'P')
	if hasAlpha {
		var vp8x [18]byte
		copy(vp8x[0:4], "VP8X")
		binary.LittleEndian.PutUint32(vp8x[4:8], 10)
		vp8x[8] = webpVP8XAlphaBit
		putUint24LE(vp8x[12:15], wMinus1)
		putUint24LE(vp8x[15:18], hMinus1)
		buf = append(buf, vp8x[:]...)
	}
	buf = append(buf, payload...)
	binary.LittleEndian.PutUint32(buf[4:8], uint32(len(buf)-8))
	return buf
}

func hasSubChunk(payload []byte, target riff.FourCC) bool {
	for pos := 0; pos+8 <= len(payload); {
		id := riff.FourCC{payload[pos], payload[pos+1], payload[pos+2], payload[pos+3]}
		sz := uint64(binary.LittleEndian.Uint32(payload[pos+4 : pos+8]))
		if id == target {
			return true
		}
		step := uint64(8) + sz + (sz & 1)
		if step > uint64(len(payload)-pos) {
			break
		}
		pos += int(step)
	}
	return false
}

func readUint24LE(b []byte) uint32 {
	return uint32(b[0]) | uint32(b[1])<<8 | uint32(b[2])<<16
}

func putUint24LE(b []byte, v uint32) {
	b[0] = byte(v)
	b[1] = byte(v >> 8)
	b[2] = byte(v >> 16)
}
