GO ?= go
PYTHON ?= python3
VERSION ?= $(shell $(PYTHON) -c "import json; print(json.load(open('mygo.json'))['version'])")
COMMIT ?= $(shell git rev-parse --short HEAD 2>/dev/null || echo dev)
BUILD_TIME ?= $(shell date -u +%Y-%m-%dT%H:%M:%SZ)
LDFLAGS := -X github.com/Yangshifu1024/GitWave/internal/version.Version=$(VERSION) -X github.com/Yangshifu1024/GitWave/internal/version.Commit=$(COMMIT) -X github.com/Yangshifu1024/GitWave/internal/version.BuildTime=$(BUILD_TIME)

.DEFAULT_GOAL := help
.PHONY: format fmt-check lint test race build package dev check help

format: ## Format Go sources
	gofmt -s -w main.go internal/ assets/

fmt-check: ## Check Go formatting
	@test -z "$$(gofmt -s -l main.go internal/ assets/)"

lint: ## Run Go vet (and golangci-lint when installed)
	CGO_ENABLED=0 $(GO) vet -mod=readonly ./...
	@if command -v golangci-lint >/dev/null 2>&1; then golangci-lint run ./...; fi

test: ## Run Go tests and translation catalog checks
	CGO_ENABLED=0 $(GO) test -mod=readonly -count=1 ./...
	$(PYTHON) assets/locales/check.py

race: ## Run Go race detector on core & reactive state packages
	$(GO) test -mod=readonly -race -count=1 ./internal/domain/... ./internal/storage/... ./internal/oscommands/... ./internal/gitcli/... ./internal/infra/... ./internal/app/... ./internal/ui/i18n/... ./internal/ui/theme/... ./internal/ui/state/...

build: ## Build Go GitWave desktop binary (CGO_ENABLED=0)
	CGO_ENABLED=0 $(GO) build -mod=readonly -ldflags "$(LDFLAGS)" -o build/gitwave .

package: ## Package native bundle/installer with MyGo
	CGO_ENABLED=0 MYGO_LDFLAGS="$(LDFLAGS)" $(GO) tool mygo build -version "$(VERSION)"

dev: ## Launch GitWave with isolated dev profile
	GITWAVE_PROFILE=dev CGO_ENABLED=0 $(GO) run -mod=readonly -ldflags "$(LDFLAGS)" .

check: fmt-check lint test race build ## Run full local CI-equivalent verification

help:
	@grep -E '^[[:alpha:]-]+:.*?##' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  %-10s %s\n", $$1, $$2}'
