#!/usr/bin/env bash

# Sourced by the Linux preview packagers.
preview_version() {
    python3 - "$1/src-tauri/tauri.conf.json" <<'PYTHON'
import json
import re
import sys

with open(sys.argv[1], encoding="utf-8") as config:
    version = json.load(config)["version"]
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
    sys.exit("Expected a three-component GitWave release version")
print(version)
PYTHON
}

install_preview_files() {
    local root=$1 binary=$2 repo_dir=$3 script_dir=$4
    local package=gitwave-gpui-preview
    local desktop_id=desktop.gitwave.work.gpui-preview

    install -Dm755 -- "$binary" "$root/usr/bin/gitwave-gpui"
    strip --strip-debug "$root/usr/bin/gitwave-gpui"
    install -Dm644 -- "$repo_dir/public/app-icon.png" "$root/usr/share/icons/hicolor/128x128/apps/$desktop_id.png"
    install_preview_licenses "$root/usr/share/doc/$package" "$repo_dir" "$script_dir"
}

install_preview_licenses() {
    local destination=$1 repo_dir=$2 script_dir=$3

    mkdir -p "$destination"
    install -m644 "$repo_dir/LICENSE" "$destination/copyright"
    install -m644 "$repo_dir/src-gpui/assets/roboto-mono/OFL.txt" "$destination/Roboto-Mono-OFL.txt"
    install -m644 "$repo_dir/src-gpui/assets/history-dates/LICENSE" "$destination/CLDR-LICENSE.txt"
    install -m644 "$repo_dir/src-tauri/vendor/libgit2-sys/libgit2/COPYING" "$destination/libgit2-COPYING.txt"
    install -m644 "$repo_dir/src-tauri/vendor/libgit2-sys/LICENSE-APACHE" "$destination/libgit2-sys-APACHE.txt"
    install -m644 "$repo_dir/src-tauri/vendor/libgit2-sys/LICENSE-MIT" "$destination/libgit2-sys-MIT.txt"
    install -m644 "$repo_dir/src-tauri/vendor/libgit2-sys/libgit2/deps/llhttp/LICENSE-MIT" "$destination/llhttp-MIT.txt"
    install -m644 "$script_dir"/licenses/*.txt "$destination/"
}
