package assets_test

import (
	"bytes"
	"encoding/json"
	"image/png"
	"os"
	"path/filepath"
	"testing"

	"github.com/Yangshifu1024/GitWave/assets"
)

func TestAppIconPNGIsHighResSquare(t *testing.T) {
	cfg, err := png.DecodeConfig(bytes.NewReader(assets.AppIconPNG))
	if err != nil {
		t.Fatalf("decode embedded AppIconPNG: %v", err)
	}
	if cfg.Width != cfg.Height {
		t.Fatalf("AppIconPNG must be square, got %dx%d", cfg.Width, cfg.Height)
	}
	if cfg.Width < 1024 {
		t.Fatalf("AppIconPNG resolution too low (%dx%d), want >= 1024x1024", cfg.Width, cfg.Height)
	}
}

func TestMyGoManifestIconIsHighResSquare(t *testing.T) {
	data, err := os.ReadFile(filepath.Join("..", "mygo.json"))
	if err != nil {
		t.Fatalf("read mygo.json: %v", err)
	}
	var manifest struct {
		Icon string `json:"icon"`
	}
	if err := json.Unmarshal(data, &manifest); err != nil {
		t.Fatalf("parse mygo.json: %v", err)
	}
	if manifest.Icon == "" {
		t.Fatal("mygo.json icon field is empty")
	}

	raw, err := os.ReadFile(filepath.Join("..", filepath.FromSlash(manifest.Icon)))
	if err != nil {
		t.Fatalf("read icon %q: %v", manifest.Icon, err)
	}
	cfg, err := png.DecodeConfig(bytes.NewReader(raw))
	if err != nil {
		t.Fatalf("decode icon %q: %v", manifest.Icon, err)
	}
	if cfg.Width != cfg.Height {
		t.Fatalf("mygo.json icon %q must be square, got %dx%d", manifest.Icon, cfg.Width, cfg.Height)
	}
	if cfg.Width < 1024 {
		t.Fatalf("mygo.json icon %q resolution too low (%dx%d), want >= 1024x1024", manifest.Icon, cfg.Width, cfg.Height)
	}
}
