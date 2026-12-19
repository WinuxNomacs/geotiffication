#!/usr/bin/env bash
# Gets the tools that GitHub's machines for Windows and macOS lack, in the versions of docker/build-el9.
set -euo pipefail

tools="$RUNNER_TEMP/tools"
mkdir -p "$tools"
cd "$tools"

get() { # address, SHA-256
    local file="${1##*/}"
    curl --proto '=https' --retry 3 -fsSLO "$1"
    case "$RUNNER_OS" in
        macOS) echo "$2  $file" | shasum -a 256 -c - ;;
        *) echo "$2  $file" | sha256sum -c - ;;
    esac
    case "$file" in
        # The tar of Windows. That of Git, which comes first, cannot read zip files.
        *.zip) "$SYSTEMROOT/System32/tar.exe" -xf "$file" ;;
        *) tar -xzf "$file" ;;
    esac
    rm "$file"
}

nextest=https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.152/cargo-nextest-0.9.152
uv=https://github.com/astral-sh/uv/releases/download/0.13.15/uv
case "$RUNNER_OS" in
    Windows)
        get "$nextest-x86_64-pc-windows-msvc.tar.gz" 0384fc89a5a547d4fd5e183fcc101d31dba2837feafd8e64d5ea003a0ddb1941
        get "$uv-x86_64-pc-windows-msvc.zip" acd56d3aa1f34368c52f7f5d3230abdf3e17f43247c396c0096821f5219b5c6c
        get https://sqlite.org/2026/sqlite-tools-win-x64-3550000.zip dc37d68b0009281e489531dbd76b078161e5d002a08056ec4f79e6e31542ebfe
        cygpath -w "$tools" >> "$GITHUB_PATH"
        ;;
    macOS)
        get "$nextest-universal-apple-darwin.tar.gz" 2fadf57df4243e691f088ee3bff4f4ab9af16da0c95a1db84b5cb1685e098a76
        get "$uv-aarch64-apple-darwin.tar.gz" fd5de59c5e2bb987ee79ecfc4176973a0ad0befa8a8833e2dbf09a17678a6c21
        mv uv-*/uv .
        echo "$tools" >> "$GITHUB_PATH"
        ;;
esac

rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component clippy --no-self-update
