#!/usr/bin/env bash
set -euo pipefail
umask 022

if [[ $# != 2 ]]; then
    echo "Usage: $0 PATH_TO_GITWAVE_GPUI OUTPUT_DIRECTORY" >&2
    exit 2
fi

export LC_ALL=C
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd -- "$script_dir/../.." && pwd)
binary=$(realpath -- "$1")
if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    echo "Expected a built GitWave GPUI executable: $binary" >&2
    exit 2
fi

arch=$(dpkg --print-architecture)
machine=$(readelf -h -- "$binary" | awk -F ': *' '/Machine:/ {print $2}')
case "$arch:$machine" in
    "amd64:Advanced Micro Devices X86-64"|"arm64:AArch64") ;;
    *)
        echo "Cannot package $machine for the host Debian architecture $arch" >&2
        exit 2
        ;;
esac

version=$(python3 - "$repo_dir/src-tauri/tauri.conf.json" <<'PY'
import json
import re
import sys

with open(sys.argv[1], encoding="utf-8") as config:
    version = json.load(config)["version"]
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
    sys.exit("Expected a three-component GitWave release version")
print(f"{version}~gpui1")
PY
)
dpkg --validate-version "$version"

package=gitwave-gpui-preview
desktop_id=desktop.gitwave.work.gpui-preview
maintainer='Yangzhenbiao <yangshifu1024@qq.com>'
mkdir -p -- "$2"
output=$(realpath -- "$2")
stage=$(mktemp -d -- "$output/.$package-XXXXXX")
trap 'rm -rf -- "$stage"' EXIT

root="$stage/debian/$package"
install -Dm755 -- "$binary" "$root/usr/bin/gitwave-gpui"
strip --strip-debug "$root/usr/bin/gitwave-gpui"
install -Dm644 -- "$script_dir/$desktop_id.desktop" "$root/usr/share/applications/$desktop_id.desktop"
install -Dm644 -- "$repo_dir/public/app-icon.png" "$root/usr/share/icons/hicolor/128x128/apps/$desktop_id.png"
install -Dm644 -- "$repo_dir/LICENSE" "$root/usr/share/doc/$package/copyright"
install -Dm644 -- "$repo_dir/src-gpui/assets/roboto-mono/OFL.txt" "$root/usr/share/doc/$package/Roboto-Mono-OFL.txt"
install -Dm644 -- "$repo_dir/src-gpui/assets/history-dates/LICENSE" "$root/usr/share/doc/$package/CLDR-LICENSE.txt"
install -Dm644 -- "$repo_dir/src-tauri/vendor/libgit2-sys/libgit2/COPYING" "$root/usr/share/doc/$package/libgit2-COPYING.txt"
install -Dm644 -- "$repo_dir/src-tauri/vendor/libgit2-sys/LICENSE-APACHE" "$root/usr/share/doc/$package/libgit2-sys-APACHE.txt"
install -Dm644 -- "$repo_dir/src-tauri/vendor/libgit2-sys/LICENSE-MIT" "$root/usr/share/doc/$package/libgit2-sys-MIT.txt"
install -Dm644 -- "$repo_dir/src-tauri/vendor/libgit2-sys/libgit2/deps/llhttp/LICENSE-MIT" "$root/usr/share/doc/$package/llhttp-MIT.txt"
install -m644 -- "$script_dir"/licenses/*.txt "$root/usr/share/doc/$package/"
desktop-file-validate "$root/usr/share/applications/$desktop_id.desktop"

mkdir -p -- "$stage/debian" "$root/DEBIAN"
cat > "$stage/debian/control" <<CONTROL
Source: $package
Section: vcs
Priority: optional
Maintainer: $maintainer

Package: $package
Architecture: any
Description: Preview of the GitWave GPUI workbench
CONTROL

cat > "$root/DEBIAN/control" <<CONTROL
Package: $package
Version: $version
Section: vcs
Priority: optional
Architecture: $arch
Maintainer: $maintainer
Recommends: mesa-vulkan-drivers | vulkan-icd, xdg-desktop-portal, xdg-utils
Homepage: https://github.com/Yangshifu1024/GitWave
Description: Preview of the GitWave GPUI workbench
 Native desktop preview for Git repository workspaces and change review.
 The desktop launcher opens a separate GPUI preview profile.
CONTROL

# Let dpkg use its symbols database for versioned ELF dependencies.
shlibdeps=$(cd -- "$stage" && dpkg-shlibdeps -O -e "debian/$package/usr/bin/gitwave-gpui")
shlibdeps=${shlibdeps#shlibs:Depends=}
if [[ -z "$shlibdeps" ]]; then
    echo "Could not determine the GPUI shared-library dependencies" >&2
    exit 1
fi

printf 'Depends: %s, ca-certificates, git, libfontconfig1, libvulkan1, libwayland-client0\n' \
    "$shlibdeps" >> "$root/DEBIAN/control"

# Use the binary timestamp when the caller does not supply a build epoch.
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(stat -c '%Y' -- "$binary")}
artifact="${package}_${version}_${arch}.deb"
dpkg-deb --root-owner-group -Zzstd --build "$root" "$stage/$artifact"
mv -fT -- "$stage/$artifact" "$output/$artifact"
printf '%s\n' "$output/$artifact"
