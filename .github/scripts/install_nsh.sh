set -euo pipefail

directory=$(mktemp -d "$RUNNER_TEMP/gitwave-nsh.XXXXXX")
cd "$directory"
release="https://github.com/longbridge/nsh/releases/download/$NSH_VERSION"
curl --fail --silent --show-error --location --remote-name "$release/$NSH_ASSET"
curl --fail --silent --show-error --location --remote-name "$release/$NSH_ASSET.sha256"
if command -v sha256sum >/dev/null; then
  sha256sum -c "$NSH_ASSET.sha256"
else
  shasum -a 256 -c "$NSH_ASSET.sha256"
fi
case "$NSH_ASSET" in
  *.tar.gz) tar -xzf "$NSH_ASSET" ;;
  *.zip) unzip -q "$NSH_ASSET" ;;
esac
cli=$(find . -type f \( -name nsh -o -name nsh.exe \) -print -quit)
test -n "$cli"
"$cli" --version | grep -F "nsh ${NSH_VERSION#v} "
cli_dir=$(cd "$(dirname "$cli")" && pwd)
if [[ "$RUNNER_OS" == Windows ]]; then
  cli_dir=$(cygpath -w "$cli_dir")
fi
printf '%s\n' "$cli_dir" >> "$GITHUB_PATH"
