#!/bin/sh
# Exercise the billing example without touching the caller's repository.
set -eu

repo=$(mktemp -d "${TMPDIR:-/tmp}/tipar-demo.XXXXXXXX")
trap 'rm -rf "$repo"' EXIT
trap 'exit 1' HUP INT TERM
cp "$(dirname "$0")/billing.toml" "$repo/tipar.toml"
cd "$repo"
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
git init -q --template=

file=src/billing/retries/send.ts
printf '$ tipar context %s\n' "$file"
tipar context "$file"

write_retry() {
    printf 'export function retryDate(invoice: { issuedAt: number }) {\n  return %s;\n}\n' "$1" > "$file"
    printf '\n%s: return %s;\n$ tipar check\n' "$file" "$1"
}

mkdir -p "$(dirname "$file")"
write_retry 'Date.now()'
status=0
tipar check || status=$?
[ "$status" -eq 1 ] || { echo "Expected a billing rule violation." >&2; exit 1; }

write_retry 'invoice.issuedAt'
tipar check
