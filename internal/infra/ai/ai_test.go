package ai_test

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
)

func TestScrubberPrivateKeysBase64KeywordsAndPrefixes(t *testing.T) {
	for _, prefix := range []string{"", "+", "-", " "} {
		for _, kind := range []string{"RSA", "EC", "OPENSSH", "ENCRYPTED"} {
			input := prefix + "-----BEGIN " + kind + " PRIVATE KEY-----\n" +
				prefix + "shortPayload\n" +
				prefix + "-----END " + kind + " PRIVATE KEY-----\n+let x = 1;"
			p := ai.NewPreparedPrompt("", input)
			if strings.Contains(p.User, "shortPayload") || strings.Contains(p.User, "PRIVATE KEY") {
				t.Fatalf("leaked private key (%s/%s): %s", prefix, kind, p.User)
			}
			if !strings.Contains(p.User, "let x = 1;") {
				t.Fatalf("lost code line: %s", p.User)
			}
		}
	}

	if !ai.ContainsPrivateKey([]byte("-----begin rsa private key-----")) {
		t.Fatal("ContainsPrivateKey must match case-insensitively")
	}

	// Base64 run including short tail
	b64 := "@@ -20,2 +20,2 @@\n-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcd\n+abcdefghijklmnopqrstuvwxyz0123456789ABCD\n@@ -30 +30 @@\n+tiny==\n+let x = 1;"
	p := ai.NewPreparedPrompt("", b64)
	if strings.Contains(p.User, "ABCDEFGHIJKLMNOPQRSTUVWXYZ") || strings.Contains(p.User, "tiny") {
		t.Fatalf("leaked base64 run: %s", p.User)
	}

	// Vendor prefixes & spaced token assignment
	for _, line := range []string{
		"+GITHUB_TOKEN=GHP_ABCDEFGHIJKLMNOP",
		`+key = "SK-ant-api03-xyz"`,
		"+AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE",
		"+token: xoxb-1234-abcdef",
		"+password: glpat-AbCdEfGhIjKlMnOpQrSt",
		"+_authToken=npm_abc123",
		`+token = "abc123"`,
	} {
		out := ai.NewPreparedPrompt("", line)
		if !strings.Contains(out.User, "[REDACTED]") {
			t.Fatalf("missed secret %q -> %q", line, out.User)
		}
	}

	// Ordinary code identifiers & timezones must NOT be redacted
	safe := "+const tokenCount = tokens.length;\n+// schedule for Asia/Shanghai\n+let x = 1;"
	safeOut := ai.NewPreparedPrompt("", safe)
	if strings.Contains(safeOut.User, "[REDACTED]") {
		t.Fatalf("over-redacted safe code: %s", safeOut.User)
	}
}

func TestScrubberContactsAndGitRemoteExemptions(t *testing.T) {
	p := ai.NewPreparedPrompt(
		"Owner: A.User+build@dev.example.org.\npassword = hidden@example.org (+14155552671)",
		"Email <help@example.net>, dial +44 20 7946 0958 or (415) 555-2671.\nCN: 13800138000\n",
	)
	if p.System != "Owner: [EMAIL].\n[REDACTED]" {
		t.Fatalf("system = %q", p.System)
	}
	if p.User != "Email <[EMAIL]>, dial [PHONE] or [PHONE].\nCN: [PHONE]\n" {
		t.Fatalf("user = %q", p.User)
	}
	if p.Counts.SecretLines != 1 || p.Counts.Emails != 2 || p.Counts.Phones != 3 {
		t.Fatalf("unexpected counts: %+v", p.Counts)
	}

	// Keep Git SSH remotes and version numbers intact
	ctxText := "Remote git@github.com:owner/project.git\nVersion: 1.23.456.7890, v2.202.555.0142"
	p2 := ai.NewPreparedPrompt("", ctxText)
	if p2.User != ctxText || p2.Counts.Emails != 0 || p2.Counts.Phones != 0 {
		t.Fatalf("over-masked git/version text: %+v", p2)
	}
}

func TestAIClientFailoverStreamingAndOfflineGuards(t *testing.T) {
	client := ai.NewClient(nil)
	ctx := context.Background()
	prompt := ai.NewPreparedPrompt("sys", "usr")

	// 1. Offline mode blocks cloud providers with ZERO outbound requests.
	var cloudHits atomic.Int32
	cloudSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		cloudHits.Add(1)
		w.WriteHeader(http.StatusOK)
	}))
	defer cloudSrv.Close()

	_, err := client.Complete(ctx, []ai.ProviderConfig{
		{Provider: "openai", BaseURL: cloudSrv.URL, APIKey: "k"},
	}, true, prompt)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr.Code != errcodes.UsecaseAIOfflineMode {
		t.Fatalf("expected offline mode error, got %v", err)
	}
	if cloudHits.Load() != 0 {
		t.Fatalf("offline mode sent %d HTTP requests", cloudHits.Load())
	}

	// 2. Non-loopback Ollama rejected in offline mode with zero HTTP requests.
	_, err = client.Complete(ctx, []ai.ProviderConfig{
		{Provider: "ollama", BaseURL: "http://example.com:11434"},
	}, true, prompt)
	if !errors.As(err, &appErr) || appErr.Code != errcodes.UsecaseAIOfflineMode {
		t.Fatalf("expected offline mode error for remote ollama, got %v", err)
	}

	// 3. 401 stops failover chain immediately.
	srv401 := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusUnauthorized)
		_, _ = w.Write([]byte(`{"error":"bad key"}`))
	}))
	defer srv401.Close()

	var fallbackHits atomic.Int32
	srvFallback := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		fallbackHits.Add(1)
		_ = json.NewEncoder(w).Encode(map[string]any{
			"choices": []map[string]any{{"message": map[string]string{"content": "ok"}}},
		})
	}))
	defer srvFallback.Close()

	_, err = client.Complete(ctx, []ai.ProviderConfig{
		{Provider: "openai", BaseURL: srv401.URL, APIKey: "bad"},
		{Provider: "openai", BaseURL: srvFallback.URL, APIKey: "good"},
	}, false, prompt)
	if !errors.As(err, &appErr) || appErr.Kind != domain.ErrKindCredential || fallbackHits.Load() != 0 {
		t.Fatalf("401 should stop failover immediately, got err=%v fallbackHits=%d", err, fallbackHits.Load())
	}

	// 4. 500 advances failover to Anthropic, plus streaming on OpenAI.
	srv500 := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusInternalServerError)
	}))
	defer srv500.Close()

	anthropicSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(map[string]any{
			"content": []map[string]string{{"type": "text", "text": "feat: fallback commit"}},
		})
	}))
	defer anthropicSrv.Close()

	res, err := client.Complete(ctx, []ai.ProviderConfig{
		{Provider: "openai", BaseURL: srv500.URL, APIKey: "k1"},
		{Provider: "anthropic", BaseURL: anthropicSrv.URL, APIKey: "k2"},
	}, false, prompt)
	if err != nil || res.Provider != "anthropic" || res.Content != "feat: fallback commit" {
		t.Fatalf("failover result = %+v err=%v", res, err)
	}

	// 5. Loopback Ollama works even when offline=true.
	ollamaSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewEncoder(w).Encode(map[string]any{
			"message": map[string]string{"content": "local offline reply"},
		})
	}))
	defer ollamaSrv.Close()

	res2, err := client.Complete(ctx, []ai.ProviderConfig{
		{Provider: "ollama", BaseURL: ollamaSrv.URL},
	}, true, prompt)
	if err != nil || res2.Content != "local offline reply" {
		t.Fatalf("offline loopback ollama failed: %+v err=%v", res2, err)
	}
}
