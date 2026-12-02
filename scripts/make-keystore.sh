#!/bin/sh
# Creates the signing key for the Android app, once.
#
# Android only installs an update over an existing app when both are signed
# with the same key, so keep the files this makes somewhere safe.
#
# Usage: scripts/make-keystore.sh [password]
# Then add two secrets to your GitHub repo (Settings > Secrets and variables > Actions):
#   ANDROID_KEYSTORE_B64       the contents of brewlog-release.keystore.b64
#   ANDROID_KEYSTORE_PASSWORD  the password
set -eu
pass="${1:-}"
if [ -z "$pass" ]; then
    pass=$(head -c 18 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 20)
fi
out="brewlog-release.keystore"
if [ -e "$out" ]; then
    echo "$out already exists; not overwriting it." >&2
    exit 1
fi
keytool -genkeypair -keystore "$out" -alias brewlog -keyalg RSA -keysize 2048 -validity 10000 \
    -storepass "$pass" -keypass "$pass" -dname "CN=Brewlog" >/dev/null
base64 -w0 "$out" > "$out.b64" 2>/dev/null || base64 "$out" | tr -d '\n' > "$out.b64"
echo "Created $out (keep it safe, and don't commit it)."
echo
echo "GitHub secret ANDROID_KEYSTORE_B64      = contents of $out.b64"
echo "GitHub secret ANDROID_KEYSTORE_PASSWORD = $pass"
echo
echo "For local builds instead:"
echo "  export CARGO_APK_RELEASE_KEYSTORE=$(pwd)/$out"
echo "  export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=$pass"
