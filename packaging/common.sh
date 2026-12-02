#!/usr/bin/env bash

# Shared files and metadata for the release packagers.
release_version() {
    python3 - "$1/release.json" <<'PYTHON'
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

install_linux_files() {
    local root=$1 binary=$2 repo_dir=$3 script_dir=$4

    install -Dm755 -- "$binary" "$root/usr/bin/gitwave"
    strip --strip-debug "$root/usr/bin/gitwave"
    install -Dm644 -- "$repo_dir/assets/icons/app-icon.png" "$root/usr/share/icons/hicolor/128x128/apps/gitwave.png"
    install -Dm644 -- "$script_dir/LICENSES.txt" "$root/usr/share/doc/git-wave/copyright"
}
