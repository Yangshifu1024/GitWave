package domain_test

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

const testCode = "test.boom"

func TestErrorCategoryReturnsExpectedTag(t *testing.T) {
	if got := domain.NewNetworkError(testCode, "x").Category(); got != "Network" {
		t.Fatalf("got %q, want Network", got)
	}
	if got := domain.NewCredentialError(testCode, "x").Category(); got != "Credential" {
		t.Fatalf("got %q, want Credential", got)
	}
	if got := domain.NewPermissionError(testCode, "x").Category(); got != "Permission" {
		t.Fatalf("got %q, want Permission", got)
	}
	if got := domain.NewVersionConflictError(testCode, "x").Category(); got != "VersionConflict" {
		t.Fatalf("got %q, want VersionConflict", got)
	}
	if got := domain.NewProtocolError(testCode, "x").Category(); got != "Protocol" {
		t.Fatalf("got %q, want Protocol", got)
	}
	if got := domain.NewUnknownError(testCode, "x").Category(); got != "Unknown" {
		t.Fatalf("got %q, want Unknown", got)
	}
}

func TestErrorCodeRoundTrips(t *testing.T) {
	if got := domain.NewProtocolError(testCode, "x").Code; got != testCode {
		t.Fatalf("got %q, want %q", got, testCode)
	}
	err := domain.NewProtocolErrorWith(testCode, "x", domain.ErrorParam{Key: "name", Value: "n"})
	if err.Code != testCode {
		t.Fatalf("got %q, want %q", err.Code, testCode)
	}
}

func TestErrorParamsRoundTrips(t *testing.T) {
	if got := domain.NewProtocolError(testCode, "x").Params; len(got) != 0 {
		t.Fatalf("expected empty params, got %v", got)
	}
	err := domain.NewProtocolErrorWith(testCode, "x", domain.ErrorParam{Key: "name", Value: "origin"})
	if len(err.Params) != 1 || err.Params[0].Key != "name" || err.Params[0].Value != "origin" {
		t.Fatalf("unexpected params: %+v", err.Params)
	}
}

func TestTraceIDIsStableForSamePayload(t *testing.T) {
	a := domain.NewNetworkError(testCode, "boom").TraceID()
	b := domain.NewNetworkError(testCode, "boom").TraceID()
	if a == "" || a != b {
		t.Fatalf("trace ids differ: %q vs %q", a, b)
	}
}

func TestErrorSerializesToStructuredJSON(t *testing.T) {
	err := domain.NewCredentialError(testCode, "bad token")
	raw, mErr := json.Marshal(err)
	if mErr != nil {
		t.Fatalf("marshal: %v", mErr)
	}
	s := string(raw)
	for _, want := range []string{
		`"category":"Credential"`,
		`"message":"credential error: bad token"`,
		`"trace_id":"`,
		`"code":"test.boom"`,
	} {
		if !strings.Contains(s, want) {
			t.Fatalf("expected %s in %s", want, s)
		}
	}
	if strings.Contains(s, "params") {
		t.Fatalf("expected no params key when empty: %s", s)
	}
}

func TestErrorSerializesParamsAsObject(t *testing.T) {
	err := domain.NewUnknownErrorWith(testCode, "boom", domain.ErrorParam{Key: "name", Value: "origin"})
	raw, mErr := json.Marshal(err)
	if mErr != nil {
		t.Fatalf("marshal: %v", mErr)
	}
	s := string(raw)
	if !strings.Contains(s, `"params":{"name":"origin"}`) {
		t.Fatalf("unexpected json: %s", s)
	}
}
