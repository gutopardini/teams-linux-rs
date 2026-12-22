#!/usr/bin/env bash
set -euo pipefail

# Build a single-file x86_64 Flatpak bundle from a compiled teams-linux-rs binary.
# Usage: scripts/build-flatpak.sh [binary-path] [output-flatpak]

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="${1:-${ROOT}/target/flatpak/release/teams-linux-rs}"
OUTPUT="${2:-${ROOT}/dist/teams-linux-rs-x86_64.flatpak}"
APP_ID="io.github.gutopardini.TeamsLinux"
MANIFEST="${ROOT}/packaging/flatpak/${APP_ID}.yml"
RUNTIME_VERSION="$(awk -F"'" '/^runtime-version:/ { print $2; exit }' "${MANIFEST}")"
RUNTIME_VERSION="${RUNTIME_VERSION:-50}"

if [[ ! -x "${BINARY}" ]]; then
    echo "Release binary not found or not executable: ${BINARY}" >&2
    echo "Build it inside the Flatpak SDK with: scripts/install-flatpak.sh" >&2
    exit 1
fi

BINARY_ABS="$(readlink -f "${BINARY}")"
BINARY_DIR="$(dirname "${BINARY_ABS}")"

# Verify the binary links cleanly against the target Flatpak runtime (catches
# host glibc/OpenSSL ABI mismatches such as Fedora's libssl.so.4 / GLIBC_2.43+).
if flatpak info --user "org.gnome.Platform//${RUNTIME_VERSION}" >/dev/null 2>&1; then
    LDD_OUT="$(flatpak run --user --filesystem="${BINARY_DIR}:ro" --command=sh \
        "org.gnome.Platform//${RUNTIME_VERSION}" -c 'ldd "$1" 2>&1' _ "${BINARY_ABS}" || true)"
    if grep -qE 'not found|version .* not found' <<<"${LDD_OUT}"; then
        echo "ERROR: ${BINARY_ABS} is not ABI-compatible with org.gnome.Platform//${RUNTIME_VERSION}:" >&2
        grep -E 'not found|version .* not found' <<<"${LDD_OUT}" >&2
        echo "Build inside the Flatpak SDK instead: scripts/install-flatpak.sh" >&2
        exit 1
    fi
fi

STAGE="$(mktemp -d)"
chmod 0755 "${STAGE}"
trap 'rm -rf -- "${STAGE}"' EXIT

cp "${MANIFEST}" "${STAGE}/${APP_ID}.yml"
cp "${BINARY}" "${STAGE}/teams-linux-rs"
cp "${ROOT}/packaging/${APP_ID}.desktop" "${STAGE}/${APP_ID}.desktop"
cp "${ROOT}/packaging/${APP_ID}.metainfo.xml" "${STAGE}/${APP_ID}.metainfo.xml"
cp "${ROOT}/assets/teams-linux-rs.svg" "${STAGE}/teams-linux-rs.svg"
cp "${ROOT}/assets/teams-linux-rs.png" "${STAGE}/teams-linux-rs.png"

mkdir -p "$(dirname "${OUTPUT}")"
flatpak-builder \
    --user \
    --force-clean \
    --disable-rofiles-fuse \
    --state-dir="${STAGE}/state" \
    --repo="${STAGE}/repo" \
    "${STAGE}/build-dir" \
    "${STAGE}/${APP_ID}.yml"

flatpak build-bundle \
    "${STAGE}/repo" \
    "${OUTPUT}" \
    "${APP_ID}" \
    --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo

echo "Built Flatpak bundle: ${OUTPUT}"
