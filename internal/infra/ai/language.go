package ai

import (
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

// AppendLanguageDirective appends a reply language instruction when langTag is supported.
func AppendLanguageDirective(systemPrompt string, langTag *string) string {
	lang, ok := domain.SanitizeAILanguage(langTag)
	if !ok {
		return systemPrompt
	}
	var directive string
	switch lang {
	case "zh":
		directive = "Respond in Simplified Chinese."
	case "ja":
		directive = "Respond in Japanese."
	case "ko":
		directive = "Respond in Korean."
	default:
		directive = "Respond in English."
	}
	if strings.TrimSpace(systemPrompt) == "" {
		return directive
	}
	return strings.TrimRight(systemPrompt, "\n") + "\n\n" + directive
}
