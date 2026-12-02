CARGO := cargo
CARGO_MANIFEST := --manifest-path src-tauri/Cargo.toml
GPUI_MANIFEST := --manifest-path src-gpui/Cargo.toml

.DEFAULT_GOAL := help
.PHONY: test format fmt-check lint check build dev help

format: ## 格式化前端 + Rust(会改文件)
	pnpm format
	$(CARGO) fmt $(CARGO_MANIFEST)
	$(CARGO) fmt $(GPUI_MANIFEST)

fmt-check: ## 只校验格式,不改文件(对齐 CI)
	pnpm exec prettier --check .
	$(CARGO) fmt $(CARGO_MANIFEST) -- --check
	$(CARGO) fmt $(GPUI_MANIFEST) -- --check

test: ## 前端 + Rust 全部测试
	pnpm test
	$(CARGO) test $(CARGO_MANIFEST) --all-targets
	$(CARGO) test $(GPUI_MANIFEST) --locked

lint: ## Tauri version compatibility + eslint + clippy + typecheck + cargo check
	pnpm check:tauri-versions
	pnpm lint
	$(CARGO) clippy $(CARGO_MANIFEST) --all-targets -- -D warnings
	pnpm typecheck
	$(CARGO) check $(CARGO_MANIFEST) --all-targets
	$(CARGO) clippy $(GPUI_MANIFEST) --locked --all-targets -- -D warnings

check: fmt-check lint test ## 提交前自查:只校验不改文件,等价 CI

build: format lint test ## 全量检查后构建 GPUI 稳定版
	$(CARGO) build $(GPUI_MANIFEST) --release --locked --features stable-bundle

dev: ## 启动 GPUI 工作台开发模式
	$(CARGO) run $(GPUI_MANIFEST) --locked

help: ## 显示可用命令
	@grep -E '^[a-zA-Z_-]+:.*?##' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-10s\033[0m %s\n", $$1, $$2}'
