package i18n

import (
	"errors"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

func TestCatalogLoadsAllNamespacesAndLocales(t *testing.T) {
	cat := NewCatalog("en")
	if len(Namespaces) != 23 {
		t.Fatalf("expected 23 namespaces, got %d", len(Namespaces))
	}
	enKeys := cat.Keys(LocaleEN)
	zhKeys := cat.Keys(LocaleZhCN)
	if len(enKeys) == 0 || len(zhKeys) == 0 {
		t.Fatalf("expected non-empty flattened keys, got en=%d zh=%d", len(enKeys), len(zhKeys))
	}
	if len(enKeys) != len(zhKeys) {
		t.Fatalf("locale key count mismatch: en=%d zh=%d", len(enKeys), len(zhKeys))
	}

	if got := cat.T("app.workbench.changes"); got != "Changes" {
		t.Fatalf("en workbench.changes = %q, want Changes", got)
	}
	cat.SetLocale("zh-CN")
	if got := cat.T("app.workbench.changes"); got == "Changes" || got == "app.workbench.changes" {
		t.Fatalf("expected localized zh-CN translation for app.workbench.changes, got %q", got)
	}
	if got := cat.R("app.workbench.changes"); got == "Changes" || got == "app.workbench.changes" {
		t.Fatalf("expected reactive R zh-CN translation for app.workbench.changes, got %q", got)
	}
	if got := cat.T("app.workbench.conflicts", P("count", 3)); !strings.Contains(got, "3") {
		t.Fatalf("expected count interpolation in %q", got)
	}
	if got := cat.T("missing.key.example"); got != "missing.key.example" {
		t.Fatalf("missing key fallback = %q", got)
	}
}

func TestTranslateErrorAndCLINewCodes(t *testing.T) {
	cat := NewCatalog("en")
	err := domain.NewVersionConflictErrorWith(
		errcodes.GitDeleteRemoteChanged,
		"raw fallback message",
		domain.ErrorParam{Key: "remote", Value: "origin"},
	)
	enMsg := cat.TranslateError(err)
	if !strings.Contains(enMsg, "origin") {
		t.Fatalf("expected interpolated remote name in %q", enMsg)
	}
	cat.SetLocale("zh-CN")
	zhMsg := cat.TranslateError(err)
	if zhMsg == enMsg || !strings.Contains(zhMsg, "origin") {
		t.Fatalf("expected localized zh-CN error with origin, got %q", zhMsg)
	}

	for _, code := range []string{
		errcodes.GitBinaryMissing,
		errcodes.GitVersionUnsupported,
		errcodes.GitIndexLocked,
	} {
		cliErr := domain.NewProtocolErrorWith(code, "fallback", domain.ErrorParam{Key: "required", Value: "2.35"}, domain.ErrorParam{Key: "found", Value: "2.20"})
		msg := cat.TranslateError(cliErr)
		if msg == "fallback" || strings.HasPrefix(msg, "errors.") {
			t.Fatalf("expected translation for %s, got %q", code, msg)
		}
	}

	notMergedErr := domain.NewProtocolErrorWith(errcodes.GitBranchDeleteNotMerged, "fallback", domain.ErrorParam{Key: "name", Value: "feat/demo"})
	cat.SetLocale("en")
	if got := cat.TranslateError(notMergedErr); got == "fallback" || !strings.Contains(got, "feat/demo") {
		t.Fatalf("expected en translation for GitBranchDeleteNotMerged with branch name, got %q", got)
	}
	cat.SetLocale("zh-CN")
	if got := cat.TranslateError(notMergedErr); got == "fallback" || !strings.Contains(got, "feat/demo") {
		t.Fatalf("expected zh-CN translation for GitBranchDeleteNotMerged with branch name, got %q", got)
	}

	unknown := domain.NewUnknownError("custom.not_in_catalog", "exact fallback message")
	if got := cat.TranslateError(unknown); got != "exact fallback message" {
		t.Fatalf("expected AppError.Message fallback, got %q", got)
	}
	plain := errors.New("plain error")
	if got := cat.TranslateError(plain); got != "plain error" {
		t.Fatalf("expected plain error string, got %q", got)
	}
}
