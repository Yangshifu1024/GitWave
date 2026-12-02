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
source "$script_dir/preview-files.sh"
binary=$(realpath -- "$1")
if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    echo "Expected a built GitWave GPUI executable: $binary" >&2
    exit 2
fi

machine=$(readelf -h -- "$binary" | awk -F ': *' '/Machine:/ {print $2}')
case "$machine" in
    'Advanced Micro Devices X86-64') arch=x86_64 ;;
    'AArch64') arch=aarch64 ;;
    *) echo "Cannot package $machine as a GitWave RPM" >&2; exit 2 ;;
esac
if [[ $(rpm --eval '%{_arch}') != "$arch" ]]; then
    echo "Build the RPM on a host that matches the GPUI executable architecture" >&2
    exit 2
fi

select_linux_profile stable
version=$(preview_version "$repo_dir")
mkdir -p -- "$2"
output=$(realpath -- "$2")
stage=$(mktemp -d -- "$output/.gitwave-rpm-XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
export GITWAVE_RPM_PAYLOAD="$stage/payload"
install_linux_files "$GITWAVE_RPM_PAYLOAD" "$binary" "$repo_dir" "$script_dir"
desktop="$GITWAVE_RPM_PAYLOAD/usr/share/applications/$desktop_id.desktop"
install -Dm644 -- "$script_dir/$desktop_id.desktop" "$desktop"
desktop-file-validate "$desktop"

export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(stat -c '%Y' -- "$binary")}
rpmbuild -bb --define "_topdir $stage/rpmbuild" --define "_tmppath $stage" \
    --define "gitwave_version $version" \
    "$script_dir/git-wave.spec"
artifact="GitWave-$version-1.$arch.rpm"
mv -fT -- "$stage/rpmbuild/RPMS/$arch/$package-$version-1.$arch.rpm" "$output/$artifact"
printf '%s\n' "$output/$artifact"
