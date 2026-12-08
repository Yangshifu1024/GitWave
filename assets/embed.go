package assets

import "embed"

// LocalesFS embeds the bilingual JSON catalogs under assets/locales/.
//
//go:embed locales
var LocalesFS embed.FS

// OpenMonoRegular holds the embedded OpenMono-Regular monospace font bytes.
//
//go:embed fonts/OpenMono-Regular.ttf
var OpenMonoRegular []byte

// OpenMonoMedium holds the embedded OpenMono-Medium monospace font bytes.
//
//go:embed fonts/OpenMono-Medium.ttf
var OpenMonoMedium []byte

// AppIconPNG holds the high-resolution embedded application icon PNG displayed in AboutDialog and updater prompts.
//
//go:embed icons/app-icon-macos.png
var AppIconPNG []byte

// ToolIconsFS embeds monochrome external tool brand SVGs under assets/tool-icons/.
//
//go:embed tool-icons/*.svg
var ToolIconsFS embed.FS
