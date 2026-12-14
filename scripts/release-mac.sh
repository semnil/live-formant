#!/bin/bash
# Run only in an ephemeral GitHub-hosted VM. The test path uses no credentials.
set -euo pipefail

release_error() {
  printf '%s\n' "$1" >&2
  exit 1
}

[[ "${GITHUB_ACTIONS:-}" == true && "${LF_RUNNER_ENV:-}" == github-hosted ]] ||
  release_error "This script runs only on GitHub-hosted runners."
[[ "${RUNNER_OS:-}" == macOS && "$(uname -m)" == arm64 ]] ||
  release_error "This script requires macOS on Apple silicon (arm64)."
mode=${1:-}
[[ "$mode" == test || "$mode" == sign ]] ||
  release_error "Specify test or sign as the release mode."

if [[ "$mode" == sign ]]; then
  [[ "${GITHUB_EVENT_NAME:-}" == workflow_dispatch ]] ||
    release_error "Signing requires a manual workflow_dispatch run."
  [[ "${GITHUB_REF:-}" == refs/heads/main ]] ||
    release_error "Signing requires the main branch (refs/heads/main)."
  [[ "${GITHUB_REPOSITORY:-}" == semnil/live-formant ]] ||
    release_error "Signing is restricted to the semnil/live-formant repository."
  [[ "${CREATE_DRAFT:-}" == true ]] ||
    release_error "Signing requires CREATE_DRAFT=true."
fi

version=$(python -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')
dmg="$PWD/release/Live-Formant-$version-macos-arm64.dmg"
[[ ! -e "$dmg" ]]
work=$(mktemp -d "$RUNNER_TEMP/live-formant.XXXXXXXX")
keychain="$work/signing.keychain-db"
mount="$work/mount"
mounted=0
cleanup() {
  local status=$?
  if (( mounted )); then hdiutil detach "$mount" || status=1; fi
  if [[ -e "$keychain" ]]; then security delete-keychain "$keychain" || status=1; fi
  exit "$status"
}
trap cleanup EXIT

if [[ "$mode" == sign ]]; then
  : "${MACOS_SIGNING_CERT:?Missing signing archive}"
  : "${MACOS_SIGNING_CERT_PASSWORD:?Missing signing archive password}"
  : "${MACOS_NOTARIZATION_USERNAME:?Missing Apple account}"
  : "${MACOS_NOTARIZATION_PASSWORD:?Missing app-specific password}"
  : "${MACOS_NOTARIZATION_TEAM_ID:?Missing Apple team}"
  password=$(openssl rand -hex 24)
  security create-keychain -p "$password" "$keychain"
  security unlock-keychain -p "$password" "$keychain"
  security set-keychain-settings -lut 2400 "$keychain"
  umask 077
  printf '%s' "$MACOS_SIGNING_CERT" | base64 -D > "$work/cert.p12"
  security import "$work/cert.p12" -k "$keychain" -P "$MACOS_SIGNING_CERT_PASSWORD" -T /usr/bin/codesign
  : > "$work/cert.p12"
  unset MACOS_SIGNING_CERT MACOS_SIGNING_CERT_PASSWORD
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
  identity=$(security find-identity -v -p codesigning "$keychain" |
    awk -v team="($MACOS_NOTARIZATION_TEAM_ID)" '/Developer ID Application:/ && index($0,team) { print $2 }')
  [[ "$identity" =~ ^[0-9A-Fa-f]{40}$ ]]
  umask 022
fi

for ext in component vst3 clap; do
  bundle="plugins/Live Formant.$ext"
  if [[ "$mode" == sign ]]; then
    codesign --force --timestamp --options runtime --keychain "$keychain" --sign "$identity" "$bundle"
  fi
  codesign --verify --strict --deep "$bundle"
done

hdiutil create -fs HFS+ -format UDZO -volname "Live Formant" -srcfolder plugins "$dmg"
if [[ "$mode" == sign ]]; then
  codesign --timestamp --keychain "$keychain" --sign "$identity" "$dmg"
  xcrun notarytool submit "$dmg" --apple-id "$MACOS_NOTARIZATION_USERNAME" \
    --password "$MACOS_NOTARIZATION_PASSWORD" --team-id "$MACOS_NOTARIZATION_TEAM_ID" \
    --wait --timeout 20m --output-format json > "$work/result.json"
  python -c 'import json,sys; r=json.load(open(sys.argv[1])); print(r["id"], r["status"]); sys.exit(r["status"]!="Accepted")' "$work/result.json"
  xcrun stapler staple "$dmg"
  xcrun stapler validate "$dmg"
  codesign --verify --strict "$dmg"
  spctl --assess --type open --context context:primary-signature "$dmg"
fi

hdiutil verify "$dmg"
mkdir "$mount"
hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$dmg"
mounted=1
diff -qr plugins/Licenses "$mount/Licenses"
for ext in component vst3 clap; do
  bundle="Live Formant.$ext"
  diff -qr "plugins/$bundle" "$mount/$bundle"
  codesign --verify --deep --strict "$mount/$bundle"
done
