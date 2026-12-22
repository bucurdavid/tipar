#!/bin/sh
# Install a release from GitHub or from a directory of downloaded assets.
set -eu

fail() { echo "tipar: $*" >&2; exit 1; }

[ "$#" -le 1 ] || fail "usage: $0 [release-directory]"
command -v git >/dev/null || fail "install Git first"
tag=v0.4.1
case "$(uname -s)/$(uname -m)" in
    Darwin/arm64)              target=aarch64-apple-darwin ;;
    Linux/aarch64|Linux/arm64) target=aarch64-unknown-linux-musl ;;
    Linux/x86_64|Linux/amd64)  target=x86_64-unknown-linux-musl ;;
    *) fail "no binary for this platform; build with cargo install --path . --locked" ;;
esac

bin=${TIPAR_BIN_DIR:-"$HOME/.local/bin"}
mkdir -p "$bin"
[ ! -d "$bin/tipar" ] || fail "$bin/tipar is a directory"
tmp=$(mktemp -d "$bin/.tipar.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' HUP INT TERM

name="tipar-$tag-$target.tar.gz"
if [ "$#" -eq 1 ]; then
    assets=$1
else
    command -v gh >/dev/null || fail "install the GitHub CLI or pass a release directory"
    assets=$tmp
    gh release download "$tag" --repo bucurdavid/tipar --dir "$assets" \
        --pattern SHA256SUMS --pattern "$name"
fi

archive="$assets/$name"
[ -f "$archive" ] || fail "missing $name in $assets"
[ -f "$assets/SHA256SUMS" ] || fail "missing SHA256SUMS in $assets"
expected=$(awk -v name="$name" '$2 == name {print $1}' "$assets/SHA256SUMS")
if command -v sha256sum >/dev/null; then
    actual=$(sha256sum < "$archive")
else
    actual=$(shasum -a 256 < "$archive")
fi
[ "$expected" = "${actual%% *}" ] || fail "missing or incorrect SHA-256 for $name"

tar -xzOf "$archive" "${name%.tar.gz}/tipar" > "$tmp/tipar"
chmod 755 "$tmp/tipar"
version=$("$tmp/tipar" --version)
[ "$version" = "tipar ${tag#v}" ] || fail "unexpected version in $name: $version"
mv -f "$tmp/tipar" "$bin/tipar"
echo "Installed $version at $bin/tipar"
case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Add $bin to your PATH." ;;
esac
