#!/usr/bin/env bash

# Shared files and metadata for the GPUI packagers.
preview_version() {
    python3 - "$1/src-gpui/release.json" <<'PYTHON'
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

select_linux_profile() {
    if [[ $1 == stable ]]; then
        package=git-wave
        desktop_id=GitWave
        icon_name=gitwave
        executable_path=/usr/lib/gitwave/gitwave-gpui
        profile_argument=--stable-profile
        description='GitWave desktop workbench'
    else
        package=gitwave-gpui-preview
        desktop_id=desktop.gitwave.work.gpui-preview
        icon_name=$desktop_id
        executable_path=/usr/bin/gitwave-gpui
        profile_argument=--preview-profile
        description='Preview of the GitWave GPUI workbench'
    fi
}

install_linux_files() {
    local root=$1 binary=$2 repo_dir=$3 script_dir=$4

    install -Dm755 -- "$binary" "$root$executable_path"
    strip --strip-debug "$root$executable_path"
    if [[ $package == git-wave ]]; then
        mkdir -p "$root/usr/bin"
        cat > "$root/usr/bin/gitwave" <<'LAUNCHER'
#!/bin/sh
set -eu
bindir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ "$#" -eq 0 ]; then
    set -- --stable-profile
fi
exec "$bindir/../lib/gitwave/gitwave-gpui" "$@"
LAUNCHER
        chmod 755 "$root/usr/bin/gitwave"
    fi
    install -Dm644 -- "$repo_dir/src-gpui/assets/icons/app-icon.png" "$root/usr/share/icons/hicolor/128x128/apps/$icon_name.png"
    install_preview_licenses "$root/usr/share/doc/$package" "$repo_dir" "$script_dir"
}

install_preview_licenses() {
    local destination=$1 repo_dir=$2 script_dir=$3

    mkdir -p "$destination"
    install -m644 "$repo_dir/LICENSE" "$destination/copyright"
    install -m644 "$repo_dir/src-gpui/assets/roboto-mono/OFL.txt" "$destination/Roboto-Mono-OFL.txt"
    install -m644 "$repo_dir/src-gpui/assets/history-dates/LICENSE" "$destination/CLDR-LICENSE.txt"
    install -m644 "$repo_dir/src-gpui/vendor/libgit2-sys/libgit2/COPYING" "$destination/libgit2-COPYING.txt"
    install -m644 "$repo_dir/src-gpui/vendor/libgit2-sys/LICENSE-APACHE" "$destination/libgit2-sys-APACHE.txt"
    install -m644 "$repo_dir/src-gpui/vendor/libgit2-sys/LICENSE-MIT" "$destination/libgit2-sys-MIT.txt"
    install -m644 "$repo_dir/src-gpui/vendor/libgit2-sys/libgit2/deps/llhttp/LICENSE-MIT" "$destination/llhttp-MIT.txt"
    install -m644 "$script_dir"/licenses/*.txt "$destination/"
}
