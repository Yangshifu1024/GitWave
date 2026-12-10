package domain

import (
	"encoding/json"
	"fmt"
	"hash/fnv"
	"sort"
)

// ErrorCode is a stable i18n error code ("area.name_style").
type ErrorCode = string

// ErrorKind categorizes an AppError for UI presentation and handling.
type ErrorKind string

const (
	ErrKindNetwork         ErrorKind = "Network"
	ErrKindCredential      ErrorKind = "Credential"
	ErrKindPermission      ErrorKind = "Permission"
	ErrKindVersionConflict ErrorKind = "VersionConflict"
	ErrKindProtocol        ErrorKind = "Protocol"
	ErrKindUnknown         ErrorKind = "Unknown"
)

// ErrorParam holds an interpolation key/value pair for translated error messages.
type ErrorParam struct {
	Key   string
	Value string
}

// AppError is the top-level structured error shared across GitWave layers.
type AppError struct {
	Kind    ErrorKind
	Code    ErrorCode
	Message string
	Params  []ErrorParam
	Cause   error
}

// NewNetworkError constructs a Network AppError without interpolation params.
func NewNetworkError(code ErrorCode, message string) *AppError {
	return NewNetworkErrorWith(code, message)
}

// NewNetworkErrorWith constructs a Network AppError with optional interpolation params.
func NewNetworkErrorWith(code ErrorCode, message string, params ...ErrorParam) *AppError {
	return newAppError(ErrKindNetwork, code, message, params)
}

// NewCredentialError constructs a Credential AppError without interpolation params.
func NewCredentialError(code ErrorCode, message string) *AppError {
	return NewCredentialErrorWith(code, message)
}

// NewCredentialErrorWith constructs a Credential AppError with optional interpolation params.
func NewCredentialErrorWith(code ErrorCode, message string, params ...ErrorParam) *AppError {
	return newAppError(ErrKindCredential, code, message, params)
}

// NewPermissionError constructs a Permission AppError without interpolation params.
func NewPermissionError(code ErrorCode, message string) *AppError {
	return NewPermissionErrorWith(code, message)
}

// NewPermissionErrorWith constructs a Permission AppError with optional interpolation params.
func NewPermissionErrorWith(code ErrorCode, message string, params ...ErrorParam) *AppError {
	return newAppError(ErrKindPermission, code, message, params)
}

// NewVersionConflictError constructs a VersionConflict AppError without interpolation params.
func NewVersionConflictError(code ErrorCode, message string) *AppError {
	return NewVersionConflictErrorWith(code, message)
}

// NewVersionConflictErrorWith constructs a VersionConflict AppError with optional interpolation params.
func NewVersionConflictErrorWith(code ErrorCode, message string, params ...ErrorParam) *AppError {
	return newAppError(ErrKindVersionConflict, code, message, params)
}

// NewProtocolError constructs a Protocol AppError without interpolation params.
func NewProtocolError(code ErrorCode, message string) *AppError {
	return NewProtocolErrorWith(code, message)
}

// NewProtocolErrorWith constructs a Protocol AppError with optional interpolation params.
func NewProtocolErrorWith(code ErrorCode, message string, params ...ErrorParam) *AppError {
	return newAppError(ErrKindProtocol, code, message, params)
}

// NewUnknownError constructs an Unknown AppError without interpolation params.
func NewUnknownError(code ErrorCode, message string) *AppError {
	return NewUnknownErrorWith(code, message)
}

// NewUnknownErrorWith constructs an Unknown AppError with optional interpolation params.
func NewUnknownErrorWith(code ErrorCode, message string, params ...ErrorParam) *AppError {
	return newAppError(ErrKindUnknown, code, message, params)
}

func newAppError(kind ErrorKind, code ErrorCode, message string, params []ErrorParam) *AppError {
	var copied []ErrorParam
	if len(params) > 0 {
		copied = make([]ErrorParam, len(params))
		copy(copied, params)
	}
	return &AppError{
		Kind:    kind,
		Code:    code,
		Message: message,
		Params:  copied,
	}
}

// WithCause attaches an underlying cause error and returns the receiver for chaining.
func (e *AppError) WithCause(err error) *AppError {
	e.Cause = err
	return e
}

// Category returns the short string tag matching Rust's AppError::category().
func (e *AppError) Category() string {
	return string(e.Kind)
}

// FormattedMessage returns the English category-prefixed fallback message.
func (e *AppError) FormattedMessage() string {
	if e == nil {
		return "<nil>"
	}
	switch e.Kind {
	case ErrKindNetwork:
		return "network error: " + e.Message
	case ErrKindCredential:
		return "credential error: " + e.Message
	case ErrKindPermission:
		return "permission error: " + e.Message
	case ErrKindVersionConflict:
		return "version conflict: " + e.Message
	case ErrKindProtocol:
		return "protocol error: " + e.Message
	default:
		return "unknown error: " + e.Message
	}
}

// Error implements the error interface using the category-prefixed fallback message.
func (e *AppError) Error() string {
	return e.FormattedMessage()
}

// Unwrap returns the underlying cause error for errors.Is / errors.As.
func (e *AppError) Unwrap() error {
	if e == nil {
		return nil
	}
	return e.Cause
}

// TraceID returns a deterministic short hex trace ID derived from the formatted error string.
func (e *AppError) TraceID() string {
	h := fnv.New64a()
	_, _ = h.Write([]byte(e.FormattedMessage()))
	return fmt.Sprintf("%x", h.Sum64())
}

type appErrorDTO struct {
	Category string            `json:"category"`
	Message  string            `json:"message"`
	TraceID  string            `json:"trace_id"`
	Code     *string           `json:"code,omitempty"`
	Params   map[string]string `json:"params,omitempty"`
}

// MarshalJSON serializes AppError to the structured wire shape matching Rust AppErrorDto.
func (e *AppError) MarshalJSON() ([]byte, error) {
	var codePtr *string
	if e.Code != "" {
		c := e.Code
		codePtr = &c
	}
	var paramsMap map[string]string
	if len(e.Params) > 0 {
		// Sort keys defensively before inserting into map; encoding/json also sorts map keys.
		sorted := make([]ErrorParam, len(e.Params))
		copy(sorted, e.Params)
		sort.Slice(sorted, func(i, j int) bool { return sorted[i].Key < sorted[j].Key })
		paramsMap = make(map[string]string, len(sorted))
		for _, p := range sorted {
			paramsMap[p.Key] = p.Value
		}
	}
	dto := appErrorDTO{
		Category: e.Category(),
		Message:  e.FormattedMessage(),
		TraceID:  e.TraceID(),
		Code:     codePtr,
		Params:   paramsMap,
	}
	return json.Marshal(dto)
}
