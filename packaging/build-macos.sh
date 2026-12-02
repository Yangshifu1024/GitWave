#!/usr/bin/env bash
set -euo pipefail
umask 022

profile=preview
if [[ ${1:-} == --stable ]]; then
    profile=stable
    shift
fi
if [[ $# != 2 || $(uname -s) != Darwin ]]; then
    echo "Usage on macOS: $0 [--stable] PATH_TO_GITWAVE OUTPUT_DIRECTORY" >&2
    exit 2
fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd -- "$script_dir/.." && pwd)
source "$script_dir/preview-files.sh"
binary=$(realpath "$1")
if [[ ! -f "$binary" || ! -x "$binary" || $(lipo -archs "$binary") != arm64 ]]; then
    echo "Expected an executable arm64 macOS GPUI build" >&2
    exit 2
fi

version=$(preview_version "$repo_dir")
mkdir -p "$2"
output=$(realpath "$2")
work=$(mktemp -d "${TMPDIR:-/tmp}/gitwave-macos-package.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
bundle_executable=gitwave-gpui
if [[ $profile == stable ]]; then
    bundle_executable=gitwave
fi
install -m755 "$binary" "$work/$bundle_executable"
binary="$work/$bundle_executable"

python3 - "$binary" "$output" "$repo_dir" "$work" "$version" "$profile" <<'PYTHON'
import json
import os
import sys
from pathlib import Path

binary, output, repo, work = map(Path, sys.argv[1:5])
stable = sys.argv[6] == "stable"
config = {
    "name": "gitwave" if stable else "gitwave-gpui-preview",
    "productName": "GitWave" if stable else "GitWave GPUI Preview",
    "version": sys.argv[5],
    "identifier": "desktop.gitwave.work" if stable else "desktop.gitwave.work.gpui-preview",
    "formats": ["app", "dmg"],
    "targetTriple": "aarch64-apple-darwin",
    "outDir": str(output),
    "binariesDir": str(binary.parent),
    "binaries": [{"path": binary.name, "main": True}],
    "icons": [str(repo / "assets/icons/icon.icns")],
    "resources": [{"src": str(repo / "packaging/LICENSES.txt"), "target": "LICENSES.txt"}],
}
if identity := os.environ.get("APPLE_SIGNING_IDENTITY"):
    config["macos"] = {"signingIdentity": identity}
(work / "packager.json").write_text(json.dumps(config), encoding="utf-8")
PYTHON

cd "$repo_dir"
cargo packager --config "$work/packager.json"
