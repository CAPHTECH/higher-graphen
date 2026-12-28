#!/bin/sh
set -eu

REPO="CAPHTECH/higher-graphen"
BIN_NAME="highergraphen"
INSTALL_DIR="${HIGHERGRAPHEN_INSTALL_DIR:-$HOME/.local/bin}"

err() {
    printf 'error: %s\n' "$1" >&2
    exit 1
}

detect_target() {
    os="$(uname -s)"
    arch="$(uname -m)"
    case "${os}:${arch}" in
        Linux:x86_64|Linux:amd64)
            printf '%s\n' "x86_64-unknown-linux-gnu"
            ;;
        Linux:aarch64|Linux:arm64)
            printf '%s\n' "aarch64-unknown-linux-gnu"
            ;;
        Darwin:arm64|Darwin:aarch64)
            printf '%s\n' "aarch64-apple-darwin"
            ;;
        *)
            err "unsupported platform ${os}/${arch}. Prebuilt binaries cover Linux (x86_64, aarch64), macOS Apple Silicon (arm64), and Windows x64 zip archives on GitHub Releases. Fallback: cargo install highergraphen-cli --locked"
            ;;
    esac
}

resolve_version() {
    if [ -n "${HIGHERGRAPHEN_VERSION:-}" ]; then
        version="$HIGHERGRAPHEN_VERSION"
    else
        effective_url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest")" \
            || err "failed to resolve latest release from GitHub"
        case "$effective_url" in
            */tag/*)
                version="${effective_url##*/tag/}"
                ;;
            *)
                err "could not determine release tag from ${effective_url}"
                ;;
        esac
    fi
    case "$version" in
        v*)
            printf '%s\n' "$version"
            ;;
        *)
            err "invalid version tag '${version}' (expected format like v0.20.0)"
            ;;
    esac
}

compute_sha256() {
    file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}'
    else
        err "sha256sum or shasum is required to verify download checksum"
    fi
}

main() {
    command -v curl >/dev/null 2>&1 || err "curl is required"
    command -v tar >/dev/null 2>&1 || err "tar is required"

    target="$(detect_target)"
    version="$(resolve_version)"
    stem="${BIN_NAME}-${version}-${target}"
    archive="${stem}.tar.gz"
    base_url="https://github.com/${REPO}/releases/download/${version}"

    work_dir="$(mktemp -d)"
    trap 'rm -rf "$work_dir"' EXIT INT TERM

    printf 'Downloading %s (%s)...\n' "$archive" "$version"
    curl -fsSL "${base_url}/${archive}" -o "${work_dir}/${archive}"
    curl -fsSL "${base_url}/SHA256SUMS.txt" -o "${work_dir}/SHA256SUMS.txt"

    expected="$(awk -v name="$archive" '$2 == name { print $1 }' "${work_dir}/SHA256SUMS.txt")"
    [ -n "$expected" ] || err "checksum entry for ${archive} not found in SHA256SUMS.txt"
    actual="$(compute_sha256 "${work_dir}/${archive}")"
    if [ "$actual" != "$expected" ]; then
        err "SHA256 mismatch for ${archive}: expected ${expected}, got ${actual}"
    fi

    tar -xzf "${work_dir}/${archive}" -C "$work_dir"
    [ -f "${work_dir}/${stem}/${BIN_NAME}" ] || err "expected binary ${stem}/${BIN_NAME} missing from archive"

    mkdir -p "$INSTALL_DIR"
    dest="${INSTALL_DIR}/${BIN_NAME}"
    mv "${work_dir}/${stem}/${BIN_NAME}" "${dest}.tmp"
    chmod 755 "${dest}.tmp"
    mv "${dest}.tmp" "$dest"

    printf 'Installed %s -> %s\n' "$("$dest" version)" "$dest"
    case ":${PATH}:" in
        *":${INSTALL_DIR}:"*) ;;
        *)
            printf 'Note: add %s to your PATH, e.g.:\n  export PATH="%s:$PATH"\n' "$INSTALL_DIR" "$INSTALL_DIR"
            ;;
    esac
}

main "$@"
