package askpass

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"strings"
	"sync"
	"time"
)

// Request describes a credential/passphrase prompt forwarded from a git/ssh askpass child.
type Request struct {
	Prompt   string `json:"prompt"`
	IsSecret bool   `json:"is_secret"`
}

// Handler resolves a prompt and returns the user-supplied secret/username.
type Handler func(ctx context.Context, req Request) (string, error)

type askRequestPayload struct {
	Prompt string `json:"prompt"`
}

type askResponsePayload struct {
	Answer    string `json:"answer"`
	Cancelled bool   `json:"cancelled"`
}

// Broker hosts a loopback-only authenticated HTTP endpoint for GIT_ASKPASS / SSH_ASKPASS callbacks.
type Broker struct {
	addr     string
	token    string
	listener net.Listener
	server   *http.Server
	closeMu  sync.Once
}

// StartBroker starts a loopback askpass IPC broker on 127.0.0.1:0 with a random 256-bit Bearer token.
func StartBroker(parentCtx context.Context, handler Handler) (*Broker, error) {
	if handler == nil {
		return nil, errors.New("askpass handler cannot be nil")
	}
	tokenBytes := make([]byte, 32)
	if _, err := rand.Read(tokenBytes); err != nil {
		return nil, err
	}
	token := hex.EncodeToString(tokenBytes)

	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return nil, err
	}

	mux := http.NewServeMux()
	mux.HandleFunc("/ask", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
			return
		}
		if r.Header.Get("Authorization") != "Bearer "+token {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		var payload askRequestPayload
		if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 64*1024)).Decode(&payload); err != nil {
			http.Error(w, "bad request", http.StatusBadRequest)
			return
		}

		reqCtx := parentCtx //nolint:contextcheck // The prompt inherits the operation context when present, otherwise the HTTP request.
		if reqCtx == nil {
			reqCtx = r.Context()
		}
		answer, err := handler(reqCtx, Request{
			Prompt:   payload.Prompt,
			IsSecret: isSecretPrompt(payload.Prompt),
		})

		w.Header().Set("Content-Type", "application/json")
		if err != nil {
			_ = json.NewEncoder(w).Encode(askResponsePayload{Cancelled: true})
			return
		}
		_ = json.NewEncoder(w).Encode(askResponsePayload{Answer: answer})
	})

	srv := &http.Server{
		Handler:           mux,
		ReadHeaderTimeout: 5 * time.Second,
	}

	b := &Broker{
		addr:     ln.Addr().String(),
		token:    token,
		listener: ln,
		server:   srv,
	}
	go func() {
		_ = srv.Serve(ln)
	}()
	return b, nil
}

// URL returns the broker's loopback ask endpoint URL.
func (b *Broker) URL() string {
	return fmt.Sprintf("http://%s/ask", b.addr)
}

// Token returns the random 256-bit Bearer token.
func (b *Broker) Token() string {
	return b.token
}

// Env returns environment variable overrides to attach to interactive Git/SSH commands.
func (b *Broker) Env(exePath string) []string {
	return []string{
		"GIT_ASKPASS=" + exePath,
		"SSH_ASKPASS=" + exePath,
		"SSH_ASKPASS_REQUIRE=force",
		"DISPLAY=gitwave:0",
		"GITWAVE_INTERNAL_MODE=askpass",
		"GITWAVE_ASKPASS_URL=" + b.URL(),
		"GITWAVE_ASKPASS_TOKEN=" + b.token,
	}
}

// Close shuts down the askpass HTTP listener cleanly.
func (b *Broker) Close() error {
	if b == nil {
		return nil
	}
	var err error
	b.closeMu.Do(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		defer cancel()
		err = b.server.Shutdown(ctx)
	})
	return err
}

func isSecretPrompt(prompt string) bool {
	lower := strings.ToLower(prompt)
	return !strings.Contains(lower, "username")
}
