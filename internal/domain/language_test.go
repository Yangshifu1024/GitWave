package domain_test

import "testing"

import "github.com/Yangshifu1024/GitWave/internal/domain"

func TestSanitizeAcceptsSupportedLanguages(t *testing.T) {
	for _, tag := range []string{"en", "zh", "ja", "ko"} {
		v := tag
		got, ok := domain.SanitizeAILanguage(&v)
		if !ok || got != tag {
			t.Fatalf("SanitizeAILanguage(%q) = (%q, %v), want (%q, true)", tag, got, ok, tag)
		}
	}
}

func TestSanitizeRejectsUnknownAndAbsent(t *testing.T) {
	if got, ok := domain.SanitizeAILanguage(nil); ok || got != "" {
		t.Fatalf("expected (\"\", false), got (%q, %v)", got, ok)
	}
	for _, bad := range []string{"fr", "zh-CN", ""} {
		v := bad
		if got, ok := domain.SanitizeAILanguage(&v); ok || got != "" {
			t.Fatalf("SanitizeAILanguage(%q) = (%q, %v), want (\"\", false)", bad, got, ok)
		}
	}
}
