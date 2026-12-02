#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 2 ]]; then
    echo "Usage: $0 SIGNED_RELEASE_ASSETS_DIRECTORY RELEASE_NOTES_FILE" >&2
    exit 2
fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd -- "$script_dir/../.." && pwd)
source "$script_dir/preview-files.sh"
version=$(preview_version "$repo_dir")
assets=$(realpath -- "$1")
notes=$(realpath -- "$2")

test -s "$assets/GitWave_${version}_aarch64.dmg"
fragments=$(mktemp)
trap 'rm -f -- "$fragments"' EXIT
for package in \
    "GitWave_${version}_aarch64.app.tar.gz" \
    "GitWave_${version}_amd64.AppImage" \
    "GitWave_${version}_amd64.deb" \
    "GitWave-$version-1.x86_64.rpm" \
    "GitWave_${version}_x64-setup.exe"
do
    bash "$script_dir/release-update-manifest.sh" "$assets/$package" >> "$fragments"
done

jq -s --arg version "$version" --rawfile notes "$notes" \
    --arg pub_date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" '
    (map(.platforms) | add) as $platforms
    | {
        version: $version,
        notes: $notes,
        pub_date: $pub_date,
        platforms: ($platforms + {
            "darwin-aarch64-app": $platforms["darwin-aarch64"],
            "linux-x86_64-appimage": $platforms["linux-x86_64"],
            "windows-x86_64-nsis": $platforms["windows-x86_64"]
        })
    }
' "$fragments"
