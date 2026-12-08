package exttools

import (
	"fmt"
	"os/exec"
	"runtime"
	"strings"
)

// ToolInfo describes an installed external editor or terminal application.
type ToolInfo struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	Path      string `json:"path"`
	Available bool   `json:"available"`
}

// Registry discovers external editors/terminals and launches paths/URLs safely.
type Registry struct{}

// NewRegistry returns a Registry instance.
func NewRegistry() *Registry {
	return &Registry{}
}

// OpenInFileManager reveals or opens path in the OS file manager.
func (r *Registry) OpenInFileManager(path string) error {
	switch runtime.GOOS {
	case "darwin":
		return exec.Command("open", "-R", path).Start()
	case "windows":
		return exec.Command("explorer", "/select,"+path).Start()
	default:
		return exec.Command("xdg-open", path).Start()
	}
}

// OpenURL opens an http(s) URL in the user's default web browser.
func (r *Registry) OpenURL(rawURL string) error {
	if !strings.HasPrefix(rawURL, "https://") && !strings.HasPrefix(rawURL, "http://") {
		return fmt.Errorf("refusing non-HTTP URL: %q", rawURL)
	}
	switch runtime.GOOS {
	case "darwin":
		return exec.Command("open", rawURL).Start()
	case "windows":
		return exec.Command("rundll32", "url.dll,FileProtocolHandler", rawURL).Start()
	default:
		return exec.Command("xdg-open", rawURL).Start()
	}
}
