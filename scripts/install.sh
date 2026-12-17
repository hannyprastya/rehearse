#!/bin/sh
# Install rehearse from GitHub Releases without sudo.
#
# Usage:
#   curl -fsSL https://github.com/hannyprastya/rehearse/releases/latest/download/install.sh | sh
#
# Environment variables:
#   REHEARSE_INSTALL  Install directory (default: ~/.local/bin)
#   REHEARSE_VERSION  Version to install, e.g. 1.0.0 (default: latest release)

set -eu

REPO="hannyprastya/rehearse"
RELEASES_BASE="https://github.com/$REPO/releases"
CLEANUP_DIR=""
CLEANUP_BIN=""

say() {
    printf '%s\n' "$*"
}

err() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

cleanup() {
    if [ -n "$CLEANUP_BIN" ]; then
        rm -f "$CLEANUP_BIN"
    fi
    if [ -n "$CLEANUP_DIR" ]; then
        rm -rf "$CLEANUP_DIR"
    fi
}

need_cmd() {
    if ! command -v "$1" >/dev/null 2>&1; then
        err "need '$1' to install rehearse"
    fi
}

download() {
    url="$1"
    dest="$2"
    if command -v curl >/dev/null 2>&1; then
        if ! curl -fsSL --proto '=https' --tlsv1.2 --retry 3 -o "$dest" "$url"; then
            err "failed to download $url"
        fi
    elif command -v wget >/dev/null 2>&1; then
        if ! wget -qO "$dest" "$url"; then
            err "failed to download $url"
        fi
    else
        err "need curl or wget to download rehearse"
    fi
}

sha256_file() {
    file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}'
    else
        err "need sha256sum or shasum to verify the download"
    fi
}

detect_target() {
    os=$(uname -s)
    arch=$(uname -m)

    case "$os" in
        Darwin)
            if [ "$arch" = "x86_64" ]; then
                if [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = "1" ]; then
                    arch="arm64"
                fi
            fi
            case "$arch" in
                arm64 | aarch64)
                    printf '%s' "aarch64-apple-darwin"
                    ;;
                x86_64 | amd64)
                    printf '%s' "x86_64-apple-darwin"
                    ;;
                *)
                    err "unsupported macOS architecture: $arch"
                    ;;
            esac
            ;;
        Linux)
            if command -v ldd >/dev/null 2>&1; then
                case "$(ldd --version 2>&1 || true)" in
                    *musl*)
                        err "Linux builds require glibc (Ubuntu 22.04+); musl/Alpine is not supported"
                        ;;
                esac
            fi
            case "$arch" in
                x86_64 | amd64)
                    printf '%s' "x86_64-unknown-linux-gnu"
                    ;;
                aarch64 | arm64)
                    printf '%s' "aarch64-unknown-linux-gnu"
                    ;;
                *)
                    err "unsupported Linux architecture: $arch"
                    ;;
            esac
            ;;
        MINGW* | MSYS* | CYGWIN*)
            err "on Windows, run in PowerShell: irm https://github.com/$REPO/releases/latest/download/install.ps1 | iex"
            ;;
        *)
            err "unsupported operating system: $os"
            ;;
    esac
}

main() {
    trap 'cleanup; exit 130' INT
    trap 'cleanup; exit 143' TERM
    trap cleanup EXIT

    need_cmd uname
    need_cmd mktemp
    need_cmd tar
    need_cmd awk
    need_cmd tr

    target=$(detect_target)
    os=$(uname -s)

    if [ -n "${REHEARSE_INSTALL:-}" ]; then
        install_dir="$REHEARSE_INSTALL"
    else
        if [ -z "${HOME:-}" ]; then
            err "HOME is not set; set REHEARSE_INSTALL to choose an install directory"
        fi
        install_dir="$HOME/.local/bin"
    fi

    CLEANUP_DIR=$(mktemp -d 2>/dev/null || mktemp -d -t rehearse-install)
    sums_file="$CLEANUP_DIR/SHA256SUMS"

    if [ -n "${REHEARSE_VERSION:-}" ]; then
        version="${REHEARSE_VERSION#v}"
        case "$version" in
            "" | *[!0-9A-Za-z._+-]*)
                err "invalid REHEARSE_VERSION: $REHEARSE_VERSION"
                ;;
        esac
        sums_url="$RELEASES_BASE/download/v$version/SHA256SUMS"
        download "$sums_url" "$sums_file"
        archive="rehearse-${version}-${target}.tar.gz"
        expected=$(awk -v f="$archive" '
            {
                name = $2
                sub(/^\*/, "", name)
                if (name == f) {
                    print $1
                    exit
                }
            }
        ' "$sums_file")
        if [ -z "$expected" ]; then
            err "no checksum for $archive in v$version's SHA256SUMS"
        fi
    else
        sums_url="$RELEASES_BASE/latest/download/SHA256SUMS"
        download "$sums_url" "$sums_file"
        match=$(awk -v suffix="-${target}.tar.gz" '
            {
                name = $2
                sub(/^\*/, "", name)
                if (index(name, "rehearse-") == 1 &&
                    length(name) > length("rehearse-") + length(suffix) &&
                    substr(name, length(name) - length(suffix) + 1) == suffix) {
                    print $1 " " name
                    exit
                }
            }
        ' "$sums_file")
        if [ -z "$match" ]; then
            err "no release archive for $target in SHA256SUMS"
        fi
        expected="${match%% *}"
        archive="${match#* }"
        version="${archive#rehearse-}"
        version="${version%-"$target".tar.gz}"
    fi

    archive_url="$RELEASES_BASE/download/v$version/$archive"
    archive_path="$CLEANUP_DIR/$archive"

    say "Downloading rehearse $version ($target)..."
    download "$archive_url" "$archive_path"

    expected_lc=$(printf '%s' "$expected" | tr '[:upper:]' '[:lower:]')
    actual=$(sha256_file "$archive_path")
    actual_lc=$(printf '%s' "$actual" | tr '[:upper:]' '[:lower:]')
    if [ "$actual_lc" != "$expected_lc" ]; then
        err "checksum mismatch for $archive (expected $expected_lc, got $actual_lc)"
    fi

    tar -xzf "$archive_path" -C "$CLEANUP_DIR"
    bin="$CLEANUP_DIR/rehearse-${version}-${target}/rehearse"
    if [ ! -f "$bin" ]; then
        err "expected rehearse binary not found in $archive"
    fi

    mkdir -p "$install_dir"
    CLEANUP_BIN="$install_dir/.rehearse.tmp.$$"
    cp "$bin" "$CLEANUP_BIN"
    chmod 755 "$CLEANUP_BIN"
    mv -f "$CLEANUP_BIN" "$install_dir/rehearse"
    CLEANUP_BIN=""

    say "Installed rehearse $version to $install_dir/rehearse"

    check_dir="${install_dir%/}"
    if [ -z "$check_dir" ]; then
        check_dir="/"
        installed_bin="/rehearse"
    else
        installed_bin="$check_dir/rehearse"
    fi
    existing=$(command -v rehearse 2>/dev/null || true)
    if [ -n "$existing" ] && [ "$existing" != "$installed_bin" ]; then
        say "Note: 'rehearse' on your PATH currently resolves to $existing (shadows $installed_bin)."
    fi
    case ":${PATH:-}:" in
        *":$check_dir:"* | *":$check_dir/:"*)
            ;;
        *)
            if [ -n "${HOME:-}" ] && [ "$check_dir" = "$HOME/.local/bin" ]; then
                display_dir="\$HOME/.local/bin"
            else
                display_dir="$check_dir"
            fi
            say ""
            say "$check_dir is not on your PATH. Add it with:"
            case "${SHELL:-}" in
                */fish)
                    say "  fish_add_path \"$check_dir\""
                    ;;
                */zsh)
                    say "  echo 'export PATH=\"$display_dir:\$PATH\"' >> ~/.zshrc"
                    say "  source ~/.zshrc"
                    ;;
                */bash)
                    if [ "$os" = "Darwin" ]; then
                        rc=".bash_profile"
                    else
                        rc=".bashrc"
                    fi
                    say "  echo 'export PATH=\"$display_dir:\$PATH\"' >> ~/$rc"
                    say "  source ~/$rc"
                    ;;
                *)
                    say "  export PATH=\"$display_dir:\$PATH\""
                    ;;
            esac
            ;;
    esac
}

main
