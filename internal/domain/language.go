package domain

import "slices"

// AILanguages lists the reply language tags offered by Settings UI.
var AILanguages = [4]string{"en", "zh", "ja", "ko"}

// SanitizeAILanguage validates an AI reply language tag, returning ("", false) for unknown values.
func SanitizeAILanguage(value *string) (string, bool) {
	if value == nil {
		return "", false
	}
	if slices.Contains(AILanguages[:], *value) {
		return *value, true
	}
	return "", false
}
