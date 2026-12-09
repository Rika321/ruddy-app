#!/bin/bash
# Puts Ruddy's release secrets on GitHub (docs/RELEASING.md), from files in
# ~/.private_keys. You type the passwords; nothing is printed. Run it once, and
# again only when a key or the certificate changes:
#
#   bash scripts/release-secrets.sh
#
# Needs, in ~/.private_keys:
#   ruddy-developer-id.key and .cer   the Developer ID Application key and certificate
#   AuthKey_<KEYID>.p8                the App Store Connect API key, for notarization
#   ruddy-updater.key                 the updater key (npx tauri signer generate)
set -euo pipefail

REPO="${RUDDY_REPO:-Rika321/ruddy-app}"
KEYS="$HOME/.private_keys"
cd "$KEYS"

for file in ruddy-developer-id.key ruddy-developer-id.cer ruddy-updater.key; do
  [ -f "$file" ] || { echo "Missing $KEYS/$file" >&2; exit 1; }
done
p8=$(ls AuthKey_*.p8 2>/dev/null | head -n 1 || true)
[ -n "$p8" ] || { echo "Missing $KEYS/AuthKey_<KEYID>.p8 (App Store Connect › Users and Access › Integrations)" >&2; exit 1; }
key_id="${p8#AuthKey_}"
key_id="${key_id%.p8}"

identity=$(openssl x509 -inform der -in ruddy-developer-id.cer -noout -subject -nameopt multiline | sed -n 's/^ *commonName *= *//p')
team_id=$(openssl x509 -inform der -in ruddy-developer-id.cer -noout -subject -nameopt multiline | sed -n 's/^ *organizationalUnitName *= *//p')
echo "Signing identity: $identity"
echo "Team: $team_id"
echo "App Store Connect key: $key_id"

read -r -p "App Store Connect Issuer ID (Users and Access › Integrations, above the keys): " issuer
[ -n "$issuer" ] || { echo "The Issuer ID is needed." >&2; exit 1; }

# The certificate and its key in one .p12, with Apple's intermediate, as Tauri imports it in CI.
[ -f DeveloperIDG2CA.cer ] || curl -fsS -o DeveloperIDG2CA.cer https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer
read -r -s -p "A password for the .p12 (new; keep it with your keys): " p12_password; echo
[ -n "$p12_password" ] || { echo "The .p12 needs a password." >&2; exit 1; }
openssl x509 -inform der -in ruddy-developer-id.cer -out ruddy-developer-id.pem
openssl x509 -inform der -in DeveloperIDG2CA.cer -out DeveloperIDG2CA.pem
# 3DES and SHA-1, which every macOS keychain imports.
P12_PASSWORD="$p12_password" openssl pkcs12 -export -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 \
  -inkey ruddy-developer-id.key -in ruddy-developer-id.pem -certfile DeveloperIDG2CA.pem \
  -name "$identity" -out ruddy-developer-id.p12 -passout env:P12_PASSWORD
chmod 600 ruddy-developer-id.p12

read -r -s -p "The updater key's password (the one you gave tauri signer generate): " updater_password; echo

set_secret() { gh secret set "$1" --repo "$REPO" >/dev/null; echo "set $1"; }
base64 -i ruddy-developer-id.p12 | tr -d '\n' | set_secret APPLE_CERTIFICATE
printf '%s' "$p12_password" | set_secret APPLE_CERTIFICATE_PASSWORD
printf '%s' "$identity" | set_secret APPLE_SIGNING_IDENTITY
printf '%s' "$team_id" | set_secret APPLE_TEAM_ID
printf '%s' "$key_id" | set_secret APPLE_API_KEY
printf '%s' "$issuer" | set_secret APPLE_API_ISSUER
set_secret APPLE_API_KEY_CONTENT < "$p8"
set_secret TAURI_SIGNING_PRIVATE_KEY < ruddy-updater.key
printf '%s' "$updater_password" | set_secret TAURI_SIGNING_PRIVATE_KEY_PASSWORD

# The identity in your login keychain too, so this Mac can sign a release by hand.
if ! security find-identity -v -p codesigning | grep -q "$identity"; then
  security import ruddy-developer-id.p12 -k "$HOME/Library/Keychains/login.keychain-db" -P "$p12_password" -T /usr/bin/codesign >/dev/null
  echo "Added \"$identity\" to your login keychain."
fi
echo "Done. Back up $KEYS somewhere safe: losing ruddy-updater.key strands every installed copy."
