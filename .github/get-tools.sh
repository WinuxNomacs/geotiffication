#!/usr/bin/env bash
# Gets the tools that GitHub's machine for Windows lacks, in the versions of docker/build-el9.
set -euo pipefail

tools="$RUNNER_TEMP/tools"
mkdir -p "$tools"
cd "$tools"

get() { # address, SHA-256
    local file="${1##*/}"
    curl --proto '=https' --retry 3 -fsSLO "$1"
    echo "$2  $file" | sha256sum -c -
    case "$file" in
        # The tar of Windows. That of Git, which comes first, cannot read zip files.
        *.zip) "$SYSTEMROOT/System32/tar.exe" -xf "$file" ;;
        *) tar -xzf "$file" ;;
    esac
    rm "$file"
}

get https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.152/cargo-nextest-0.9.152-x86_64-pc-windows-msvc.tar.gz \
    0384fc89a5a547d4fd5e183fcc101d31dba2837feafd8e64d5ea003a0ddb1941
get https://github.com/astral-sh/uv/releases/download/0.13.15/uv-x86_64-pc-windows-msvc.zip \
    acd56d3aa1f34368c52f7f5d3230abdf3e17f43247c396c0096821f5219b5c6c
get https://sqlite.org/2026/sqlite-tools-win-x64-3550000.zip \
    dc37d68b0009281e489531dbd76b078161e5d002a08056ec4f79e6e31542ebfe
cygpath -w "$tools" >> "$GITHUB_PATH"

rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component clippy --no-self-update
