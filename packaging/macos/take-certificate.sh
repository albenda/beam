#!/usr/bin/env bash
# On GitHub: puts the signing certificate in a keychain of its own, for build-app.sh.
#   CERTIFICATE, CERTIFICATE_PASSWORD   the .p12 file in base64, and its password
#   NOTARY_KEY                          the text of the App Store Connect API key
set -euo pipefail
umask 077
KEYCHAIN="$RUNNER_TEMP/beam.keychain-db"
SECRET="$(openssl rand -hex 16)"
base64 --decode <<< "$CERTIFICATE" > "$RUNNER_TEMP/certificate.p12"
security create-keychain -p "$SECRET" "$KEYCHAIN"
security set-keychain-settings -lut 7200 "$KEYCHAIN"
security unlock-keychain -p "$SECRET" "$KEYCHAIN"
security import "$RUNNER_TEMP/certificate.p12" -k "$KEYCHAIN" -P "$CERTIFICATE_PASSWORD" -T /usr/bin/codesign
rm "$RUNNER_TEMP/certificate.p12"
security set-key-partition-list -S apple-tool:,apple: -s -k "$SECRET" "$KEYCHAIN" > /dev/null
security list-keychains -d user -s "$KEYCHAIN" login.keychain-db
IDENTITY="$(security find-identity -v -p codesigning "$KEYCHAIN" | sed -n 's/.*"\(Developer ID Application: .*\)"/\1/p' | head -1)"
[[ -n "$IDENTITY" ]] || { echo "error: no Developer ID Application certificate in the file"; exit 1; }
printf '%s\n' "$NOTARY_KEY" > "$RUNNER_TEMP/notary.p8"
{ echo "SIGN_IDENTITY=$IDENTITY"; echo "NOTARY_KEY=$RUNNER_TEMP/notary.p8"; } >> "$GITHUB_ENV"
