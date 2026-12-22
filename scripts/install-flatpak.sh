#!/usr/bin/env bash
set -euo pipefail

# Build teams-linux-rs inside the matching Flatpak SDK (org.gnome.Sdk) so the
# binary links against the runtime's glibc/OpenSSL ABI, bundle it, and install
# it for the current user.
#
# Usage: scripts/install-flatpak.sh [output-flatpak]

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_ID="io.github.gutopardini.TeamsLinux"
MANIFEST="${ROOT}/packaging/flatpak/${APP_ID}.yml"
RUNTIME_VERSION="$(awk -F"'" '/^runtime-version:/ { print $2; exit }' "${MANIFEST}")"
RUNTIME_VERSION="${RUNTIME_VERSION:-50}"
OUTPUT="${1:-${ROOT}/dist/teams-linux-rs-x86_64.flatpak}"
TARGET_DIR="${ROOT}/target/flatpak"
BINARY="${TARGET_DIR}/release/teams-linux-rs"

LK_CUSTOM_WEBRTC="$("${ROOT}/scripts/prepare-libwebrtc.sh")"

flatpak run \
    --user \
    --devel \
    --share=network \
    --filesystem=host \
    --command=sh \
    "org.gnome.Sdk//${RUNTIME_VERSION}" \
    -c '
        set -euo pipefail
        export PATH="/usr/lib/sdk/rust-stable/bin:/usr/lib/sdk/llvm21/bin:${PATH}"
        export CC=clang
        export CXX=clang++
        export LIBCLANG_PATH="/usr/lib/sdk/llvm21/lib"
        export LK_CUSTOM_WEBRTC="$1"
        export CARGO_TARGET_DIR="$2"
        cd "$3"
        cargo build --release --locked --features libwebrtc-av
    ' _ "${LK_CUSTOM_WEBRTC}" "${TARGET_DIR}" "${ROOT}"

"${ROOT}/scripts/build-flatpak.sh" "${BINARY}" "${OUTPUT}"
flatpak install --user -y --reinstall "${OUTPUT}"

# Final sanity check inside the installed Flatpak sandbox.
INSTALLED_LDD="$(flatpak run --command=sh "${APP_ID}" -c 'ldd /app/bin/teams-linux-rs 2>&1')"
if grep -qE 'not found|version .* not found' <<<"${INSTALLED_LDD}"; then
    echo "ERROR: Installed Flatpak has unresolved shared library dependencies:" >&2
    grep -E 'not found|version .* not found' <<<"${INSTALLED_LDD}" >&2
    exit 1
fi

echo "Installed and verified Flatpak: ${APP_ID}"
