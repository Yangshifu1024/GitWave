CARGO ?= cargo
CARGO_GC ?= $(if $(shell command -v cargo-gc 2>/dev/null),$(CARGO) gc,$(CARGO))
PYTHON ?= python3
NSH ?= nsh
DEV_TARGET_DIR ?= $(CURDIR)/target-nsh
UNAME := $(shell uname -s)
NSH_TARGET ?= $(if $(filter Darwin,$(UNAME)),macos,$(if $(filter Linux,$(UNAME)),linux,windows))

.DEFAULT_GOAL := help
.PHONY: test format fmt-check lint check build dev gc help

format: ## 格式化 Rust 源码
	$(CARGO) fmt --all

fmt-check: ## 检查 Rust 格式
	$(CARGO) fmt --all -- --check

test: ## 测试原生工作区与翻译目录
	$(CARGO_GC) test --workspace --locked
	$(PYTHON) assets/locales/check.py

lint: ## 检查原生工作区和发行工具
	$(CARGO_GC) clippy --workspace --locked --all-targets -- -D warnings

check: fmt-check lint test ## 提交前全量检查

build: check ## 打包当前平台的 NSH 桌面应用
	$(NSH) package --target $(NSH_TARGET)

dev: ## 启动隔离的 NSH 开发档案
	CARGO_TARGET_DIR="$(DEV_TARGET_DIR)" $(NSH) run

gc: ## 清理过期的 Cargo 构建产物
	$(CARGO) gc

help:
	@grep -E '^[[:alpha:]-]+:.*?##' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  %-10s %s\n", $$1, $$2}'
