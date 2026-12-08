package version

// Version is the semantic application version, overridable via -ldflags -X at build time.
var Version = "2.0.0"

// Display formats Version with a leading "v" prefix for UI presentation.
func Display() string {
	return "v" + Version
}
