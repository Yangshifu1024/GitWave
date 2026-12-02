CARGO ?= cargo
PYTHON ?= python3
MANIFEST := --manifest-path src-gpui/Cargo.toml

.DEFAULT_GOAL := help
.PHONY: test format fmt-check lint check build dev help

format: ## 格式化 Rust 源码
	$(CARGO) fmt $(MANIFEST) --all

fmt-check: ## 检查 Rust 格式
	$(CARGO) fmt $(MANIFEST) --all -- --check

test: ## 测试原生工作区与翻译目录
	$(CARGO) test $(MANIFEST) --workspace --locked
	$(PYTHON) src-gpui/assets/locales/check.py

lint: ## 检查原生工作区和发行工具
	$(CARGO) clippy $(MANIFEST) --workspace --locked --all-targets -- -D warnings

check: fmt-check lint test ## 提交前全量检查

build: check ## 构建 GPUI 稳定版
	$(CARGO) build $(MANIFEST) --release --locked --features stable-bundle

dev: ## 启动隔离的 GPUI 开发档案
	$(CARGO) run $(MANIFEST) --locked

help:
	@grep -E '^[[:alpha:]-]+:.*?##' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  %-10s %s\n", $$1, $$2}'
