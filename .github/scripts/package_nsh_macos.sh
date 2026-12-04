set -euo pipefail

output=$1
for variable in APPLE_CERTIFICATE APPLE_SIGNING_IDENTITY APPLE_API_KEY_P8 APPLE_API_KEY APPLE_API_ISSUER; do
  if [[ -z "${!variable}" ]]; then
    printf '::error::Missing macOS release credential %s\n' "$variable"
    exit 1
  fi
done
credentials=$(mktemp -d "$RUNNER_TEMP/gitwave-macos-signing.XXXXXX")
keychain="$credentials/gitwave.keychain-db"
cleanup() {
  security delete-keychain "$keychain" 2>/dev/null || true
  rm -r -- "$credentials"
}
trap cleanup EXIT
password=$(openssl rand -hex 32)
(umask 077; printf '%s' "$APPLE_CERTIFICATE" | base64 -D >"$credentials/certificate.p12")
(umask 077; printf '%s\n' "$APPLE_API_KEY_P8" >"$credentials/AuthKey.p8")
unset APPLE_CERTIFICATE APPLE_API_KEY_P8
security create-keychain -p "$password" "$keychain"
security unlock-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security import "$credentials/certificate.p12" -k "$keychain" -P "${APPLE_CERTIFICATE_PASSWORD:-}" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain"
security list-keychains -d user -s "$keychain"

echo "Packaging and signing GitWave $VERSION for macOS arm64"
nsh package --verbose --target macos --sign "$APPLE_SIGNING_IDENTITY" --out "$output"
app="$output/GitWave.app"
test "$(lipo -archs "$app/Contents/MacOS/GitWave")" = arm64
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent "$app" "$credentials/GitWave-notarize.zip"
echo "Submitting the signed GitWave app for notarization"
xcrun notarytool submit "$credentials/GitWave-notarize.zip" \
  --key "$credentials/AuthKey.p8" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" \
  --wait --output-format json | tee "$credentials/notarization.json"
jq -e '.status == "Accepted"' "$credentials/notarization.json"
echo "Notarization accepted. Stapling and verifying the notarization ticket"
xcrun stapler staple "$app"
xcrun stapler validate "$app"
codesign --verify --deep --strict "$app"
spctl --assess --type execute "$app"
tar -czf "$output/GitWave-$VERSION-macos-aarch64.tar.gz" -C "$output" GitWave.app
