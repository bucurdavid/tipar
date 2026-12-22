#!/bin/sh
# Install a release from GitHub or from a directory of downloaded assets.
set -eu

fail() { echo "tipar: $*" >&2; exit 1; }

[ "$#" -le 1 ] || fail "usage: $0 [release-directory]"
command -v git >/dev/null || fail "install Git first"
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

assets=${1:-$(dirname "$0")}
if [ "$#" -eq 0 ] && [ ! -f "$assets/SHA256SUMS" ]; then
    command -v gh >/dev/null || fail "install the GitHub CLI or pass a release directory"
    assets=$tmp
    gh release download --repo bucurdavid/tipar --dir "$assets" \
        --pattern SHA256SUMS --pattern "tipar-v*-$target.tar.gz"
fi

set -- "$assets"/tipar-v*-"$target".tar.gz
[ "$#" -eq 1 ] && [ -f "$1" ] || fail "expected one $target archive in $assets"
name=${1##*/}
[ -f "$assets/SHA256SUMS" ] || fail "missing SHA256SUMS in $assets"
expected=$(awk -v name="$name" '$2 == name {print $1}' "$assets/SHA256SUMS")
if command -v sha256sum >/dev/null; then
    actual=$(sha256sum < "$1")
else
    actual=$(shasum -a 256 < "$1")
fi
[ "$expected" = "${actual%% *}" ] || fail "missing or incorrect SHA-256 for $name"

tar -xzOf "$1" "${name%.tar.gz}/tipar" > "$tmp/tipar"
chmod 755 "$tmp/tipar"
version=$("$tmp/tipar" --version)
case "$version" in
    "tipar "*) ;;
    *) fail "unexpected executable in $name" ;;
esac
mv -f "$tmp/tipar" "$bin/tipar"
echo "Installed $version at $bin/tipar"
case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Add $bin to your PATH." ;;
esac
