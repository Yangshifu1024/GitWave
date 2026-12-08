package ai

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/infra/proxy"
)

// ProviderConfig describes one primary or fallback AI provider attempt.
type ProviderConfig struct {
	Provider string
	Model    string
	BaseURL  string
	APIKey   string
}

// CompletionResult holds generated text and the provider/model that succeeded.
type CompletionResult struct {
	Content  string `json:"content"`
	Provider string `json:"provider"`
	Model    string `json:"model"`
}

// DefaultModel returns the default model ID for provider.
func DefaultModel(provider string) string {
	switch strings.ToLower(strings.TrimSpace(provider)) {
	case "openai":
		return "gpt-4o-mini"
	case "anthropic":
		return "claude-3-5-haiku-latest"
	case "ollama":
		return "llama3.2"
	default:
		return ""
	}
}

// IsSupportedProvider reports whether provider is one of openai, anthropic, ollama.
func IsSupportedProvider(provider string) bool {
	switch strings.ToLower(strings.TrimSpace(provider)) {
	case "openai", "anthropic", "ollama":
		return true
	default:
		return false
	}
}

// IsLoopbackURL reports whether rawURL is an HTTP(S) endpoint targeting loopback without credentials.
func IsLoopbackURL(rawURL string) bool {
	_, err := normalizeOfflineOllamaBase(rawURL)
	return err == nil
}

func normalizeOfflineOllamaBase(raw string) (string, error) {
	base := strings.TrimRight(strings.TrimSpace(raw), "/")
	if base == "" {
		base = "http://127.0.0.1:11434"
	}
	invalid := func() error {
		return domain.NewProtocolError(
			errcodes.UsecaseAIOfflineMode,
			"offline mode requires an HTTP(S) Ollama endpoint on loopback",
		)
	}
	u, err := url.Parse(base)
	if err != nil ||
		(u.Scheme != "http" && u.Scheme != "https") ||
		u.User != nil ||
		u.RawQuery != "" ||
		u.Fragment != "" {
		return "", invalid()
	}
	host := u.Hostname()
	if strings.EqualFold(host, "localhost") {
		port := u.Port()
		if port != "" {
			u.Host = "127.0.0.1:" + port
		} else {
			u.Host = "127.0.0.1"
		}
	} else {
		ip := net.ParseIP(host)
		if ip == nil || !ip.IsLoopback() {
			return "", invalid()
		}
	}
	return strings.TrimRight(u.String(), "/"), nil
}

func requireHTTPSOrLoopback(raw string) (string, error) {
	trimmed := strings.TrimRight(strings.TrimSpace(raw), "/")
	u, err := url.Parse(trimmed)
	if err != nil || u.Host == "" {
		return "", domain.NewProtocolErrorWith(
			errcodes.AIUnsupportedProvider,
			fmt.Sprintf("invalid AI base_url: %v", err),
			domain.ErrorParam{Key: "base_url", Value: trimmed},
		)
	}
	host := u.Hostname()
	isLoopback := strings.EqualFold(host, "localhost") || host == "127.0.0.1" || host == "::1"
	if u.Scheme != "https" && !isLoopback {
		return "", domain.NewProtocolErrorWith(
			errcodes.AIUnsupportedProvider,
			fmt.Sprintf("AI base_url must use https (got %q)", u.Scheme),
			domain.ErrorParam{Key: "base_url", Value: trimmed},
		)
	}
	return trimmed, nil
}

func openAIEndpoint(base string) (string, error) {
	if strings.TrimSpace(base) == "" {
		base = "https://api.openai.com"
	}
	b, err := requireHTTPSOrLoopback(base)
	if err != nil {
		return "", err
	}
	if strings.HasSuffix(b, "/chat/completions") {
		return b, nil
	}
	if strings.HasSuffix(b, "/v1") {
		return b + "/chat/completions", nil
	}
	return b + "/v1/chat/completions", nil
}

func anthropicEndpoint(base string) (string, error) {
	if strings.TrimSpace(base) == "" {
		base = "https://api.anthropic.com"
	}
	b, err := requireHTTPSOrLoopback(base)
	if err != nil {
		return "", err
	}
	if strings.HasSuffix(b, "/messages") {
		return b, nil
	}
	if strings.HasSuffix(b, "/v1") {
		return b + "/messages", nil
	}
	return b + "/v1/messages", nil
}

func ollamaBaseURL(base string) string {
	b := strings.TrimRight(strings.TrimSpace(base), "/")
	if b == "" {
		return "http://127.0.0.1:11434"
	}
	return b
}

// Client calls OpenAI, Anthropic, or Ollama HTTP APIs with failover and offline guards.
type Client struct {
	httpClient    *http.Client
	offlineClient *http.Client
}

// NewClient creates an AI HTTP client wired to proxyMgr (if non-nil).
func NewClient(proxyMgr *proxy.Manager) *Client {
	transport := &http.Transport{
		DialContext: (&net.Dialer{Timeout: 15 * time.Second}).DialContext,
	}
	if proxyMgr != nil {
		transport.Proxy = proxyMgr.HTTPProxyFunc()
	} else {
		transport.Proxy = http.ProxyFromEnvironment
	}
	offlineTransport := &http.Transport{
		Proxy:       nil,
		DialContext: (&net.Dialer{Timeout: 10 * time.Second}).DialContext,
	}
	return &Client{
		httpClient:    &http.Client{Transport: transport, Timeout: 120 * time.Second},
		offlineClient: &http.Client{Transport: offlineTransport, Timeout: 120 * time.Second},
	}
}

// Complete executes the provider failover chain in non-streaming mode.
func (c *Client) Complete(ctx context.Context, chain []ProviderConfig, offline bool, prompt PreparedPrompt) (CompletionResult, error) {
	return c.executeChain(ctx, chain, offline, prompt, nil)
}

// Stream executes the provider failover chain, invoking onDelta for streamed tokens when supported.
func (c *Client) Stream(ctx context.Context, chain []ProviderConfig, offline bool, prompt PreparedPrompt, onDelta func(string)) (CompletionResult, error) {
	return c.executeChain(ctx, chain, offline, prompt, onDelta)
}

func (c *Client) executeChain(
	ctx context.Context,
	chain []ProviderConfig,
	offline bool,
	prompt PreparedPrompt,
	onDelta func(string),
) (CompletionResult, error) {
	if len(chain) == 0 {
		return CompletionResult{}, domain.NewProtocolError(
			errcodes.UsecaseAIProviderNotConfigured,
			"AI provider is not configured",
		)
	}

	var attempts []string
	for _, cfg := range chain {
		provider := strings.ToLower(strings.TrimSpace(cfg.Provider))
		if !IsSupportedProvider(provider) {
			return CompletionResult{}, domain.NewProtocolErrorWith(
				errcodes.AIUnsupportedProvider,
				fmt.Sprintf("unsupported AI provider: %s", cfg.Provider),
				domain.ErrorParam{Key: "provider", Value: cfg.Provider},
			)
		}
		if offline && provider != "ollama" {
			return CompletionResult{}, domain.NewProtocolError(
				errcodes.UsecaseAIOfflineMode,
				"offline mode disables cloud AI providers",
			)
		}

		model := strings.TrimSpace(cfg.Model)
		if model == "" {
			model = DefaultModel(provider)
		}

		content, err := c.callSingle(ctx, provider, model, cfg.BaseURL, cfg.APIKey, offline, prompt, onDelta)
		if err == nil {
			return CompletionResult{
				Content:  content,
				Provider: provider,
				Model:    model,
			}, nil
		}

		var appErr *domain.AppError
		if errors.As(err, &appErr) {
			// Credential / offline / protocol errors stop failover immediately.
			if appErr.Kind == domain.ErrKindCredential || appErr.Kind == domain.ErrKindProtocol {
				return CompletionResult{}, err
			}
		}
		attempts = append(attempts, fmt.Sprintf("%s: %v", provider, err))
	}

	return CompletionResult{}, domain.NewNetworkErrorWith(
		errcodes.AIAllAttemptsFailed,
		fmt.Sprintf("all AI providers failed: %s", strings.Join(attempts, "; ")),
		domain.ErrorParam{Key: "attempts", Value: strings.Join(attempts, "; ")},
	)
}

func (c *Client) callSingle(
	ctx context.Context,
	provider, model, baseURL, apiKey string,
	offline bool,
	prompt PreparedPrompt,
	onDelta func(string),
) (string, error) {
	switch provider {
	case "openai":
		return c.callOpenAI(ctx, model, baseURL, apiKey, prompt, onDelta)
	case "anthropic":
		return c.callAnthropic(ctx, model, baseURL, apiKey, prompt, onDelta)
	case "ollama":
		return c.callOllama(ctx, model, baseURL, offline, prompt, onDelta)
	default:
		return "", domain.NewProtocolError(errcodes.AIUnsupportedProvider, provider)
	}
}

func (c *Client) callOpenAI(
	ctx context.Context,
	model, baseURL, apiKey string,
	prompt PreparedPrompt,
	onDelta func(string),
) (string, error) {
	if strings.TrimSpace(apiKey) == "" {
		return "", domain.NewCredentialError(errcodes.AIOpenAIKeyMissing, "OpenAI API key is missing")
	}
	endpoint, err := openAIEndpoint(baseURL)
	if err != nil {
		return "", err
	}

	streaming := onDelta != nil
	payload := map[string]any{
		"model":  model,
		"stream": streaming,
		"messages": []map[string]string{
			{"role": "system", "content": prompt.System},
			{"role": "user", "content": prompt.User},
		},
	}
	rawBody, _ := json.Marshal(payload)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(rawBody))
	if err != nil {
		return "", domain.NewNetworkError(errcodes.AIOpenAIRequest, err.Error()).WithCause(err)
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+apiKey)

	resp, err := c.httpClient.Do(req)
	if err != nil {
		return "", domain.NewNetworkError(errcodes.AIOpenAIRequest, err.Error()).WithCause(err)
	}
	defer func() { _ = resp.Body.Close() }()

	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
		return "", mapHTTPStatusErr("openai", resp.StatusCode, string(body))
	}

	if streaming {
		var full strings.Builder
		scanner := bufio.NewScanner(resp.Body)
		scanner.Buffer(make([]byte, 64*1024), 1024*1024)
		for scanner.Scan() {
			line := strings.TrimSpace(scanner.Text())
			if !strings.HasPrefix(line, "data:") {
				continue
			}
			data := strings.TrimSpace(strings.TrimPrefix(line, "data:"))
			if data == "[DONE]" {
				break
			}
			var chunk struct {
				Choices []struct {
					Delta struct {
						Content string `json:"content"`
					} `json:"delta"`
				} `json:"choices"`
			}
			if err := json.Unmarshal([]byte(data), &chunk); err == nil && len(chunk.Choices) > 0 {
				delta := chunk.Choices[0].Delta.Content
				if delta != "" {
					full.WriteString(delta)
					onDelta(delta)
				}
			}
		}
		if err := scanner.Err(); err != nil {
			return "", domain.NewNetworkError(errcodes.AIOpenAIRequest, err.Error()).WithCause(err)
		}
		content := strings.TrimSpace(full.String())
		if content == "" {
			return "", domain.NewUnknownError(errcodes.AIOpenAIEmptyContent, "OpenAI returned empty content")
		}
		return content, nil
	}

	var parsed struct {
		Choices []struct {
			Message struct {
				Content string `json:"content"`
			} `json:"message"`
		} `json:"choices"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&parsed); err != nil {
		return "", domain.NewUnknownError(errcodes.AIOpenAIJSON, err.Error()).WithCause(err)
	}
	if len(parsed.Choices) == 0 || strings.TrimSpace(parsed.Choices[0].Message.Content) == "" {
		return "", domain.NewUnknownError(errcodes.AIOpenAIEmptyContent, "OpenAI returned empty content")
	}
	return strings.TrimSpace(parsed.Choices[0].Message.Content), nil
}

func (c *Client) callAnthropic(
	ctx context.Context,
	model, baseURL, apiKey string,
	prompt PreparedPrompt,
	onDelta func(string),
) (string, error) {
	if strings.TrimSpace(apiKey) == "" {
		return "", domain.NewCredentialError(errcodes.AIAnthropicKeyMissing, "Anthropic API key is missing")
	}
	endpoint, err := anthropicEndpoint(baseURL)
	if err != nil {
		return "", err
	}

	streaming := onDelta != nil
	payload := map[string]any{
		"model":      model,
		"max_tokens": 1024,
		"stream":     streaming,
		"system":     prompt.System,
		"messages": []map[string]string{
			{"role": "user", "content": prompt.User},
		},
	}
	rawBody, _ := json.Marshal(payload)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(rawBody))
	if err != nil {
		return "", domain.NewNetworkError(errcodes.AIAnthropicRequest, err.Error()).WithCause(err)
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("x-api-key", apiKey)
	req.Header.Set("anthropic-version", "2023-06-01")

	resp, err := c.httpClient.Do(req)
	if err != nil {
		return "", domain.NewNetworkError(errcodes.AIAnthropicRequest, err.Error()).WithCause(err)
	}
	defer func() { _ = resp.Body.Close() }()

	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
		return "", mapHTTPStatusErr("anthropic", resp.StatusCode, string(body))
	}

	if streaming {
		var full strings.Builder
		var stopReason string
		scanner := bufio.NewScanner(resp.Body)
		scanner.Buffer(make([]byte, 64*1024), 1024*1024)
		for scanner.Scan() {
			line := strings.TrimSpace(scanner.Text())
			if !strings.HasPrefix(line, "data:") {
				continue
			}
			data := strings.TrimSpace(strings.TrimPrefix(line, "data:"))
			var ev struct {
				Type  string `json:"type"`
				Delta struct {
					Type       string `json:"type"`
					Text       string `json:"text"`
					StopReason string `json:"stop_reason"`
				} `json:"delta"`
			}
			if err := json.Unmarshal([]byte(data), &ev); err == nil {
				if ev.Delta.Text != "" {
					full.WriteString(ev.Delta.Text)
					onDelta(ev.Delta.Text)
				}
				if ev.Delta.StopReason != "" {
					stopReason = ev.Delta.StopReason
				}
			}
		}
		if err := scanner.Err(); err != nil {
			return "", domain.NewNetworkError(errcodes.AIAnthropicRequest, err.Error()).WithCause(err)
		}
		text := strings.TrimSpace(full.String())
		if text == "" {
			if stopReason == "max_tokens" {
				return "", domain.NewUnknownError(errcodes.AIAnthropicMaxTokens, "Anthropic reached max_tokens without emitting text")
			}
			return "", domain.NewUnknownError(errcodes.AIAnthropicNoText, "Anthropic response contained no text")
		}
		return text, nil
	}

	var parsed struct {
		StopReason string `json:"stop_reason"`
		Content    []struct {
			Type string `json:"type"`
			Text string `json:"text"`
		} `json:"content"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&parsed); err != nil {
		return "", domain.NewUnknownError(errcodes.AIAnthropicJSON, err.Error()).WithCause(err)
	}
	var out strings.Builder
	for _, blk := range parsed.Content {
		if blk.Type == "text" {
			out.WriteString(blk.Text)
		}
	}
	text := strings.TrimSpace(out.String())
	if text == "" {
		if parsed.StopReason == "max_tokens" {
			return "", domain.NewUnknownError(errcodes.AIAnthropicMaxTokens, "Anthropic reached max_tokens without emitting text")
		}
		return "", domain.NewUnknownError(errcodes.AIAnthropicNoText, "Anthropic response contained no text")
	}
	return text, nil
}

func (c *Client) callOllama(
	ctx context.Context,
	model, baseURL string,
	offline bool,
	prompt PreparedPrompt,
	onDelta func(string),
) (string, error) {
	var base string
	var httpCli *http.Client
	if offline {
		var err error
		base, err = normalizeOfflineOllamaBase(baseURL)
		if err != nil {
			return "", err
		}
		httpCli = c.offlineClient
	} else {
		base = ollamaBaseURL(baseURL)
		httpCli = c.httpClient
	}

	streaming := onDelta != nil
	payload := map[string]any{
		"model":  model,
		"stream": streaming,
		"messages": []map[string]string{
			{"role": "system", "content": prompt.System},
			{"role": "user", "content": prompt.User},
		},
	}
	rawBody, _ := json.Marshal(payload)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, base+"/api/chat", bytes.NewReader(rawBody))
	if err != nil {
		return "", domain.NewNetworkError(errcodes.AIOllamaRequest, err.Error()).WithCause(err)
	}
	req.Header.Set("Content-Type", "application/json")

	resp, err := httpCli.Do(req)
	if err != nil {
		return "", domain.NewNetworkError(errcodes.AIOllamaUnreachable, err.Error()).WithCause(err)
	}
	defer func() { _ = resp.Body.Close() }()

	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
		return "", mapHTTPStatusErr("ollama", resp.StatusCode, string(body))
	}

	if streaming {
		var full strings.Builder
		scanner := bufio.NewScanner(resp.Body)
		scanner.Buffer(make([]byte, 64*1024), 1024*1024)
		for scanner.Scan() {
			var chunk struct {
				Message struct {
					Content string `json:"content"`
				} `json:"message"`
				Done bool `json:"done"`
			}
			if err := json.Unmarshal(scanner.Bytes(), &chunk); err == nil {
				if chunk.Message.Content != "" {
					full.WriteString(chunk.Message.Content)
					onDelta(chunk.Message.Content)
				}
				if chunk.Done {
					break
				}
			}
		}
		if err := scanner.Err(); err != nil {
			return "", domain.NewNetworkError(errcodes.AIOllamaRequest, err.Error()).WithCause(err)
		}
		text := strings.TrimSpace(full.String())
		if text == "" {
			return "", domain.NewUnknownError(errcodes.AIOllamaEmptyContent, "Ollama returned empty content")
		}
		return text, nil
	}

	var parsed struct {
		Message struct {
			Content string `json:"content"`
		} `json:"message"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&parsed); err != nil {
		return "", domain.NewUnknownError(errcodes.AIOllamaJSON, err.Error()).WithCause(err)
	}
	text := strings.TrimSpace(parsed.Message.Content)
	if text == "" {
		return "", domain.NewUnknownError(errcodes.AIOllamaEmptyContent, "Ollama returned empty content")
	}
	return text, nil
}

// ProbeOllamaModels queries GET <base>/api/tags to list locally installed Ollama models.
func (c *Client) ProbeOllamaModels(ctx context.Context, baseURL string, offline bool) ([]string, error) {
	var base string
	var httpCli *http.Client
	if offline {
		var err error
		base, err = normalizeOfflineOllamaBase(baseURL)
		if err != nil {
			return nil, err
		}
		httpCli = c.offlineClient
	} else {
		base = ollamaBaseURL(baseURL)
		httpCli = c.httpClient
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, base+"/api/tags", nil)
	if err != nil {
		return nil, domain.NewNetworkError(errcodes.AIOllamaProbeFailed, err.Error()).WithCause(err)
	}
	resp, err := httpCli.Do(req)
	if err != nil {
		return nil, domain.NewNetworkError(errcodes.AIOllamaUnreachable, err.Error()).WithCause(err)
	}
	defer func() { _ = resp.Body.Close() }()

	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
		return nil, mapHTTPStatusErr("ollama", resp.StatusCode, string(body))
	}

	var parsed struct {
		Models []struct {
			Name string `json:"name"`
		} `json:"models"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&parsed); err != nil {
		return nil, domain.NewUnknownError(errcodes.AIOllamaJSON, err.Error()).WithCause(err)
	}
	names := make([]string, 0, len(parsed.Models))
	for _, m := range parsed.Models {
		if m.Name != "" {
			names = append(names, m.Name)
		}
	}
	return names, nil
}

func mapHTTPStatusErr(provider string, status int, detail string) error {
	short := detail
	if len(short) > 200 {
		short = short[:200]
	}
	msg := fmt.Sprintf("%s HTTP %d: %s", provider, status, strings.TrimSpace(short))
	params := []domain.ErrorParam{
		{Key: "provider", Value: provider},
		{Key: "status", Value: fmt.Sprintf("%d", status)},
		{Key: "detail", Value: detail},
	}
	if status == http.StatusUnauthorized || status == http.StatusForbidden {
		return domain.NewCredentialErrorWith(errcodes.AIProviderHTTP, msg, params...)
	}
	if status == http.StatusBadRequest || status == http.StatusUnprocessableEntity {
		return domain.NewProtocolErrorWith(errcodes.AIProviderHTTP, msg, params...)
	}
	return domain.NewNetworkErrorWith(errcodes.AIProviderHTTP, msg, params...)
}
