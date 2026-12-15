#!/bin/sh
# brand/qa.sh [outDir]: dumps HappyProto's themed OAuth pages and checks and
# shoots them (ui/scripts/brand-qa.mjs). Run after every change to brand/ and
# after every sync with upstream vlPDS; open outDir/index.html to compare
# each page with its mockup.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
dump=$(mktemp -d)
trap 'rm -rf "$dump"' EXIT
out=$(cd "$root/ui" && mkdir -p "${1:-shots/brand-qa}" && cd "${1:-shots/brand-qa}" && pwd)
VLPDS_HAPPYPROTO_DUMP="$dump" cargo test --manifest-path "$root/Cargo.toml" --lib -q brand::tests::dump_happyproto
cd "$root/ui"
[ -d node_modules ] || npm ci --no-audit --no-fund
node scripts/brand-qa.mjs "$dump" "$out"
