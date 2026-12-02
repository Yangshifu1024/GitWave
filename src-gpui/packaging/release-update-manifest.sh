#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
    echo "Usage: $0 PATH_TO_SIGNED_GPUI_UPDATE" >&2
    exit 2
fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd -- "$script_dir/../.." && pwd)
source "$script_dir/preview-files.sh"
version=$(preview_version "$repo_dir")
asset=$(realpath -- "$1")
name=${asset##*/}

case "$name" in
    "GitWave-GPUI-Preview-$version-gpui1-x86_64.AppImage") target=gpui-linux-x86_64 ;;
    "GitWave-GPUI-Preview-$version-gpui1-aarch64.AppImage") target=gpui-linux-aarch64 ;;
    "GitWave_${version}_amd64.AppImage") target=linux-x86_64 ;;
    "GitWave_${version}_amd64.deb") target=linux-x86_64-deb ;;
    "GitWave-$version-1.x86_64.rpm") target=linux-x86_64-rpm ;;
    "GitWave-GPUI-Preview-$version-macos-arm64.app.tar.gz") target=gpui-darwin-aarch64 ;;
    "GitWave_${version}_aarch64.app.tar.gz") target=darwin-aarch64 ;;
    "GitWave-GPUI-Preview-$version-windows-x64-setup.exe") target=gpui-windows-x86_64 ;;
    "GitWave_${version}_x64-setup.exe") target=windows-x86_64 ;;
    *) echo "Unexpected GitWave update asset name: $name" >&2; exit 1 ;;
esac

verification=$(mktemp -d)
trap 'rm -rf -- "$verification"' EXIT
jq -er '.plugins.updater.pubkey' "$repo_dir/src-tauri/tauri.conf.json" | base64 --decode > "$verification/public.key"
base64 --decode < "$asset.sig" > "$verification/asset.sig"
minisign -Vm "$asset" -p "$verification/public.key" -x "$verification/asset.sig" >&2

# The verifier has authenticated the trusted comment. Require one matching
# value for each field, as the app does when installing an update.
awk -F '\t' -v name="$name" -v version="$version" '
    NR == 3 {
        sub(/^trusted comment: /, "")
        for (i = 1; i <= NF; i++) {
            if ($i ~ /^file:/ && (++files != 1 || $i != "file:" name)) exit 1
            if ($i ~ /^version:/ && (++versions != 1 || $i != "version:" version)) exit 1
        }
    }
    END { if (files != 1 || versions != 1) exit 1 }
' "$verification/asset.sig"

sig=$(tr -d '\r\n' < "$asset.sig")
url="https://github.com/Yangshifu1024/GitWave/releases/download/v$version/$name"
jq -n --arg version "$version" --arg target "$target" --arg url "$url" --arg signature "$sig" \
    '{version: $version, platforms: {($target): {url: $url, signature: $signature}}}'
