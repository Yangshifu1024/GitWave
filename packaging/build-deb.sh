#!/usr/bin/env bash
set -euo pipefail
umask 022

if [[ $# != 2 ]]; then
    echo "Usage: $0 PATH_TO_GITWAVE OUTPUT_DIRECTORY" >&2
    exit 2
fi

export LC_ALL=C
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd -- "$script_dir/.." && pwd)
source "$script_dir/common.sh"
binary=$(realpath -- "$1")
if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    echo "Expected a built GitWave executable: $binary" >&2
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

package=git-wave
version=$(release_version "$repo_dir")
dpkg --validate-version "$version"

maintainer='Yangzhenbiao <yangshifu1024@qq.com>'
mkdir -p -- "$2"
output=$(realpath -- "$2")
stage=$(mktemp -d -- "$output/.$package-XXXXXX")
trap 'rm -rf -- "$stage"' EXIT

root="$stage/debian/$package"
install_linux_files "$root" "$binary" "$repo_dir" "$script_dir"
install -Dm644 -- "$script_dir/GitWave.desktop" "$root/usr/share/applications/GitWave.desktop"
desktop-file-validate "$root/usr/share/applications/GitWave.desktop"

mkdir -p -- "$stage/debian" "$root/DEBIAN"
cat > "$stage/debian/control" <<CONTROL
Source: $package
Section: vcs
Priority: optional
Maintainer: $maintainer

Package: $package
Architecture: any
Description: GitWave desktop workbench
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
Description: GitWave desktop workbench
 Native desktop workbench for Git repository workspaces and change review.
CONTROL

# Let dpkg use its symbols database for versioned ELF dependencies.
shlibdeps=$(cd -- "$stage" && dpkg-shlibdeps -O -e "debian/$package/usr/bin/gitwave")
shlibdeps=${shlibdeps#shlibs:Depends=}
if [[ -z "$shlibdeps" ]]; then
    echo "Could not determine the GitWave shared-library dependencies" >&2
    exit 1
fi

printf 'Depends: %s, ca-certificates, git, libfontconfig1, libvulkan1, libwayland-client0\n' \
    "$shlibdeps" >> "$root/DEBIAN/control"

# Use the binary timestamp when the caller does not supply a build epoch.
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(stat -c '%Y' -- "$binary")}
artifact="GitWave_${version}_${arch}.deb"
dpkg-deb --root-owner-group -Zzstd --build "$root" "$stage/$artifact"
mv -fT -- "$stage/$artifact" "$output/$artifact"
printf '%s\n' "$output/$artifact"
