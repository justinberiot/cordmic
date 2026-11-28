#!/bin/sh
# Create the "Cordmic Self-Signed" code-signing identity in your login
# Keychain, once per Mac. build-app.sh signs with it when it exists.
#
# Why: macOS remembers "Always Allow" for Cordmic's Keychain items per signing
# identity. An ad-hoc signature changes with every build, so each rebuild or
# `brew upgrade` asks again; a self-signed certificate stays the same. It is
# not an Apple Developer ID: it does not notarize anything, and only matters
# on the Mac that builds Cordmic.
#
# The private key is usable by /usr/bin/codesign only (no `-A`): anything that
# can sign as this identity could read Cordmic's Keychain items.
set -eu

NAME=${CORDMIC_SIGNING_IDENTITY:-Cordmic Self-Signed}
KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"

if security find-identity -p codesigning "$KEYCHAIN" | grep -Fq "\"$NAME\""; then
    printf '"%s" already exists.\n' "$NAME"
    exit 0
fi

# macOS's LibreSSL: Homebrew's OpenSSL 3 writes .p12 files `security` can't read.
OPENSSL=/usr/bin/openssl
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT INT TERM
# The .p12 only lives until the import; its password just satisfies `security`.
PASSWORD=$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 24)

"$OPENSSL" req -x509 -newkey rsa:2048 -nodes -days 3650 \
    -keyout "$WORK/key.pem" -out "$WORK/cert.pem" \
    -subj "/CN=$NAME" \
    -addext "basicConstraints=critical,CA:false" \
    -addext "keyUsage=critical,digitalSignature" \
    -addext "extendedKeyUsage=critical,codeSigning" 2>/dev/null
"$OPENSSL" pkcs12 -export -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
    -name "$NAME" -out "$WORK/identity.p12" -passout "pass:$PASSWORD"
security import "$WORK/identity.p12" -k "$KEYCHAIN" -P "$PASSWORD" -T /usr/bin/codesign

printf 'Created "%s". Rebuild Cordmic to use it; macOS may ask once more for\n' "$NAME"
printf 'Keychain access (choose "Always Allow"), then no longer after updates.\n'
