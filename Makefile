CARGO ?= cargo
PYTHON ?= python3

.DEFAULT_GOAL := help
.PHONY: test format fmt-check lint check build dev help

format: ## 格式化 Rust 源码
	$(CARGO) fmt --all

fmt-check: ## 检查 Rust 格式
	$(CARGO) fmt --all -- --check

test: ## 测试原生工作区与翻译目录
	$(CARGO) test --workspace --locked
	$(PYTHON) assets/locales/check.py
	$(PYTHON) docs/tasks/refactor-gpui-workbench/fixture_test.py

lint: ## 检查原生工作区和发行工具
	$(CARGO) clippy --workspace --locked --all-targets -- -D warnings

check: fmt-check lint test ## 提交前全量检查

build: check ## 构建 GPUI 稳定版
	$(CARGO) build --release --locked --features stable-bundle

dev: ## 启动隔离的 GPUI 开发档案
	$(CARGO) run --locked

help:
	@grep -E '^[[:alpha:]-]+:.*?##' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  %-10s %s\n", $$1, $$2}'
