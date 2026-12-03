#!/usr/bin/env sh
set -eu

REPO="F0Rextasy/readmeclip"
BIN_NAME="readmeclip"
VERSION="${READMECLIP_VERSION:-v0.3.0}"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"

log() {
    printf '[readmeclip] %s\n' "$1"
}

err() {
    printf '[readmeclip] error: %s\n' "$1" >&2
    exit 1
}

need_cmd() {
    command -v "$1" >/dev/null 2>&1 || err "required command not found: $1"
}

detect_target() {
    os="$(uname -s)"
    arch="$(uname -m)"

    case "$os" in
        Linux)
            case "$arch" in
                x86_64|amd64) printf '%s' "x86_64-unknown-linux-musl" ;;
                *) err "unsupported Linux architecture: $arch (install via 'cargo install readmeclip')" ;;
            esac
            ;;
        Darwin)
            case "$arch" in
                arm64|aarch64) printf '%s' "aarch64-apple-darwin" ;;
                x86_64) printf '%s' "x86_64-apple-darwin" ;;
                *) err "unsupported macOS architecture: $arch" ;;
            esac
            ;;
        *)
            err "unsupported OS: $os (on Windows use 'cargo install readmeclip' or Scoop)"
            ;;
    esac
}

verify_sha256() {
    archive_file="$1"
    sums_file="$2"
    archive_name="$3"

    expected="$(awk -v name="$archive_name" '$2 == name || $2 == "*"name { print $1; exit }' "$sums_file")"
    [ -n "$expected" ] || err "could not find checksum for $archive_name in SHA256SUMS.txt"

    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "$archive_file" | awk '{ print $1 }')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "$archive_file" | awk '{ print $1 }')"
    else
        err "neither sha256sum nor shasum found to verify download integrity"
    fi

    if [ "$actual" != "$expected" ]; then
        err "SHA-256 mismatch for $archive_name (expected $expected, got $actual)"
    fi
    log "Verified SHA-256 checksum ($expected)"
}

main() {
    need_cmd curl
    need_cmd tar
    need_cmd mktemp

    target="$(detect_target)"
    archive="${BIN_NAME}-${VERSION}-${target}.tar.gz"
    base_url="https://github.com/${REPO}/releases/download/${VERSION}"

    tmp_dir="$(mktemp -d)"
    trap 'rm -rf "$tmp_dir"' EXIT INT TERM

    log "Downloading ${archive} (${VERSION})..."
    curl -fsSL "${base_url}/${archive}" -o "${tmp_dir}/${archive}"
    curl -fsSL "${base_url}/SHA256SUMS.txt" -o "${tmp_dir}/SHA256SUMS.txt"

    verify_sha256 "${tmp_dir}/${archive}" "${tmp_dir}/SHA256SUMS.txt" "$archive"

    tar -xzf "${tmp_dir}/${archive}" -C "$tmp_dir"
    mkdir -p "$INSTALL_DIR"
    install -m 755 "${tmp_dir}/${BIN_NAME}" "${INSTALL_DIR}/${BIN_NAME}"

    log "Installed ${BIN_NAME} to ${INSTALL_DIR}/${BIN_NAME}"
    case ":${PATH}:" in
        *":${INSTALL_DIR}:"*) ;;
        *)
            log "Add ${INSTALL_DIR} to your PATH:"
            printf '  export PATH="%s:$PATH"\n' "$INSTALL_DIR"
            ;;
    esac
    "${INSTALL_DIR}/${BIN_NAME}" --version
}

main "$@"
