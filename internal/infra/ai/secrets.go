package ai

import (
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/infra/keychain"
)

// AccountName formats the keychain account identifier for a provider.
func AccountName(provider string) string {
	return "provider:" + strings.ToLower(strings.TrimSpace(provider))
}

// GetAPIKey retrieves the stored API key for provider from the keychain.
func GetAPIKey(store keychain.Store, provider string) (string, bool, error) {
	if store == nil {
		return "", false, nil
	}
	return store.Get(keychain.ServiceAI, AccountName(provider))
}

// SetAPIKey validates and stores a non-empty API key in the keychain.
func SetAPIKey(store keychain.Store, provider, key string) error {
	trimmed := strings.TrimSpace(key)
	if trimmed == "" {
		return domain.NewProtocolError(errcodes.AIKeyEmpty, "API key cannot be empty")
	}
	if store == nil {
		return domain.NewPermissionError(errcodes.AIKeychainError, "keychain store unavailable")
	}
	return store.Set(keychain.ServiceAI, AccountName(provider), trimmed)
}

// DeleteAPIKey removes the stored API key for provider.
func DeleteAPIKey(store keychain.Store, provider string) error {
	if store == nil {
		return nil
	}
	return store.Delete(keychain.ServiceAI, AccountName(provider))
}

// HasAPIKey reports whether a non-empty API key is configured for provider.
func HasAPIKey(store keychain.Store, provider string) (bool, error) {
	val, ok, err := GetAPIKey(store, provider)
	if err != nil {
		return false, err
	}
	return ok && strings.TrimSpace(val) != "", nil
}
