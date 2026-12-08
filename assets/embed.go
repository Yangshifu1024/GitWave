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

// AppIconPNG holds the embedded application icon PNG displayed in AboutDialog.
//
//go:embed icons/app-icon.png
var AppIconPNG []byte
