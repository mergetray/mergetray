#!/usr/bin/env bash
# Verify that a MergeTray.app bundle is Developer ID signed with hardened
# runtime, notarized, and accepted by Gatekeeper. Prints each tool's output.
#
# GitHub's macOS runners disable Gatekeeper, and `spctl --assess` then accepts
# any bundle ("override=security disabled"). So match the reported source and
# signing details instead of trusting exit codes alone.
set -euo pipefail

app="${1:?Usage: verify-macos-app.sh path/to/MergeTray.app}"

fail() { echo "$app: $1" >&2; exit 1; }

for resource in LICENSE NOTICE THIRD-PARTY-LICENSES.txt; do
  test -s "$app/Contents/Resources/$resource" \
    || fail "missing bundled legal file Contents/Resources/$resource."
done
# Notification banners find their sound by name in the bundle.
test -s "$app/Contents/Resources/mergetray-chime.wav" \
  || fail "missing the notification sound Contents/Resources/mergetray-chime.wav."

codesign --verify --deep --strict --verbose=4 "$app"

details=$(codesign --display --verbose=4 "$app" 2>&1)
echo "$details"
grep -q '^Authority=Developer ID Application: ' <<<"$details" \
  || fail "not signed with a Developer ID Application identity."
grep -Eq '^CodeDirectory .*flags=0x[0-9a-f]+\([^)]*runtime[^)]*\)' <<<"$details" \
  || fail "signed without hardened runtime."

xcrun stapler validate "$app"

assessment=$(spctl --assess --type execute --verbose=4 "$app" 2>&1)
echo "$assessment"
grep -q '^source=Notarized Developer ID$' <<<"$assessment" \
  || fail "Gatekeeper did not report a notarized Developer ID source."
