package keychain

import (
	"errors"
	"fmt"
	"sync"

	"github.com/zalando/go-keyring"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

const (
	// ServiceAI stores user BYOK API keys for AI providers.
	ServiceAI = "gitwave.ai"
	// ServiceRemote stores fallback HTTPS remote credentials.
	ServiceRemote = "gitwave.remote"
)

// Store abstracts OS keychain secret storage for production and in-memory test doubles.
type Store interface {
	Get(service, account string) (string, bool, error)
	Set(service, account, secret string) error
	Delete(service, account string) error
}

// SystemStore stores secrets in the OS keychain via pure-Go zalando/go-keyring.
type SystemStore struct{}

// NewSystemStore returns a production OS keychain Store.
func NewSystemStore() *SystemStore {
	return &SystemStore{}
}

func (s *SystemStore) Get(service, account string) (string, bool, error) {
	val, err := keyring.Get(service, account)
	if err != nil {
		if errors.Is(err, keyring.ErrNotFound) {
			return "", false, nil
		}
		return "", false, domain.NewPermissionErrorWith(
			errcodes.AIKeychainGet,
			fmt.Sprintf("keychain get failed: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return val, true, nil
}

func (s *SystemStore) Set(service, account, secret string) error {
	if err := keyring.Set(service, account, secret); err != nil {
		return domain.NewPermissionErrorWith(
			errcodes.AIKeychainSet,
			fmt.Sprintf("keychain set failed: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return nil
}

func (s *SystemStore) Delete(service, account string) error {
	err := keyring.Delete(service, account)
	if err != nil && !errors.Is(err, keyring.ErrNotFound) {
		return domain.NewPermissionErrorWith(
			errcodes.AIKeychainDelete,
			fmt.Sprintf("keychain delete failed: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return nil
}

// MemoryStore is a thread-safe in-memory Store for tests.
type MemoryStore struct {
	mu      sync.RWMutex
	entries map[string]string
}

// NewMemoryStore creates an empty MemoryStore.
func NewMemoryStore() *MemoryStore {
	return &MemoryStore{entries: make(map[string]string)}
}

func memKey(service, account string) string {
	return service + "\x00" + account
}

func (m *MemoryStore) Get(service, account string) (string, bool, error) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	val, ok := m.entries[memKey(service, account)]
	return val, ok, nil
}

func (m *MemoryStore) Set(service, account, secret string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.entries[memKey(service, account)] = secret
	return nil
}

func (m *MemoryStore) Delete(service, account string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	delete(m.entries, memKey(service, account))
	return nil
}
