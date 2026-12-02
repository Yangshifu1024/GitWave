#!/usr/bin/env bash
set -euo pipefail
umask 022

profile=preview
if [[ ${1:-} == --stable ]]; then
    profile=stable
    shift
fi
if [[ $# != 4 ]]; then
    echo "Usage: $0 [--stable] PATH_TO_GITWAVE_GPUI OUTPUT_DIRECTORY PATH_TO_APPIMAGETOOL PATH_TO_TYPE2_RUNTIME" >&2
    exit 2
fi

export LC_ALL=C
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd -- "$script_dir/../.." && pwd)
source "$script_dir/preview-files.sh"
binary=$(realpath -- "$1")
tool=$(realpath -- "$3")
runtime=$(realpath -- "$4")

if [[ ! -f "$binary" || ! -x "$binary" || ! -f "$tool" || ! -x "$tool" || ! -f "$runtime" ]]; then
    echo "Expected the GPUI executable, an executable appimagetool, and a Type 2 runtime file" >&2
    exit 2
fi

machine=$(readelf -h -- "$binary" | awk -F ': *' '/Machine:/ {print $2}')
runtime_header=$(readelf -h -- "$runtime")
runtime_machine=$(awk -F ': *' '/Machine:/ {print $2}' <<< "$runtime_header")
runtime_magic=$(od -An -tx1 -j 8 -N 3 -- "$runtime" | tr -d '[:space:]')
if [[ "$runtime_machine" != "$machine" || "$runtime_magic" != 414902 ]]; then
    echo "AppImage runtime must be Type 2 and match the GPUI executable architecture" >&2
    exit 2
fi
# A complete AppImage has the same ELF header followed by a SquashFS payload.
runtime_elf_size=$(awk -F ': *' '
    /Start of section headers:/ { offset = $2 }
    /Size of section headers:/ { size = $2 }
    /Number of section headers:/ { count = $2 }
    END { printf "%.0f\n", offset + size * count }
' <<< "$runtime_header")
if [[ "$(stat -c '%s' -- "$runtime")" != "$runtime_elf_size" ]]; then
    echo "Expected a standalone Type 2 runtime without an appended payload" >&2
    exit 2
fi
case "$machine" in
    "Advanced Micro Devices X86-64") arch=x86_64 ;;
    "AArch64") arch=aarch64 ;;
    *)
        echo "Cannot package an AppImage for $machine" >&2
        exit 2
        ;;
esac

version=$(preview_version "$repo_dir")
select_linux_profile "$profile"
artifact="GitWave-GPUI-Preview-${version}-gpui1-${arch}.AppImage"
if [[ $profile == stable ]]; then
    artifact="GitWave_${version}_${arch/x86_64/amd64}.AppImage"
fi
mkdir -p -- "$2"
output=$(realpath -- "$2")
stage=$(mktemp -d -- "$output/.gitwave-gpui-preview-XXXXXX")
trap 'rm -rf -- "$stage"' EXIT

appdir="$stage/GitWave.AppDir"
install_linux_files "$appdir" "$binary" "$repo_dir" "$script_dir"
sed -e "s|/usr/bin/gitwave-gpui|$executable_path|" -e "s|--preview-profile|$profile_argument|" \
    "$script_dir/AppRun" > "$appdir/AppRun"
chmod 755 "$appdir/AppRun"
install -m644 -- "$script_dir/AppImage-Type2-LICENSE.txt" \
    "$appdir/usr/share/doc/$package/AppImage-Type2-LICENSE.txt"
sed -e '/^TryExec=/d' -e 's|^Exec=/usr/bin/|Exec=|' \
    "$script_dir/$desktop_id.desktop" > "$appdir/$desktop_id.desktop"
desktop-file-validate "$appdir/$desktop_id.desktop"
ln -s -- "usr/share/icons/hicolor/128x128/apps/$icon_name.png" "$appdir/$icon_name.png"

# Invoke the tool in extraction mode so building does not require /dev/fuse.
mkdir -m700 -- "$stage/tmp"
TMPDIR="$stage/tmp" APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$arch" "$tool" --no-appstream \
    --runtime-file "$runtime" "$appdir" "$stage/$artifact"
mv -fT -- "$stage/$artifact" "$output/$artifact"
printf '%s\n' "$output/$artifact"
