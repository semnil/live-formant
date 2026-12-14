#!/bin/bash
# Run only in a fresh GitHub-hosted macOS VM. Leave disposal to the runner.
set -euo pipefail
if [[ "${GITHUB_ACTIONS:-}" != true || "${LF_RUNNER_ENV:-}" != github-hosted ||
      "${RUNNER_OS:-}" != macOS || "$(uname -m)" != arm64 ]]; then
  echo "AU validation runs only on GitHub-hosted macOS runners with Apple silicon." >&2
  exit 1
fi
source_bundle="$1/Live Formant.component"
destination="$HOME/Library/Audio/Plug-Ins/Components/Live Formant.component"
codesign --verify --strict "$source_bundle"
[[ ! -e "$destination" && ! -L "$destination" ]]
mkdir -p "$(dirname "$destination")"
ditto "$source_bundle" "$destination"
cmp "$source_bundle/Contents/MacOS/Live Formant" "$destination/Contents/MacOS/Live Formant"
for _ in {1..30}; do
  if auval -s aufx | grep -E 'LvFm[[:space:]]+Smnl'; then
    auval -v aufx LvFm Smnl | tee "$RUNNER_TEMP/auval.log"
    grep -F 'AU VALIDATION SUCCEEDED' "$RUNNER_TEMP/auval.log"
    if grep -E 'Preset name is not retained|PARAMETER SHOULD PUBLISH NAME AS CFString' "$RUNNER_TEMP/auval.log"; then
      exit 1
    fi
    exit 0
  fi
  sleep 1
done
echo "Live Formant was not registered in the test VM" >&2
exit 1
