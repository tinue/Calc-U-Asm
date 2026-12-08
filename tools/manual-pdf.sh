#!/usr/bin/env bash
# docs/manual.md as a PDF: target/cuasm-manual.pdf (or $1), with the version of Cargo.toml in place of the manual's
# `<!-- version -->` line. The release workflow's build-manual job runs it; locally it needs pandoc, typst, node and
# `npm ci` in tools/manual-pdf/.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$repo/target/cuasm-manual.pdf}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)
[[ -n $version ]] || { echo "manual-pdf: no version in Cargo.toml" >&2; exit 1; }
mkdir -p "$(dirname "$out")"

# The copy stays in docs/, so that its relative image paths (img/…) resolve.
src=$repo/docs/.manual-pdf.md
trap 'rm -f "$src"' EXIT
sed "s/^<!-- version -->\$/*Version $version*/" "$repo/docs/manual.md" > "$src"
grep -q "^\*Version $version\*\$" "$src" || { echo "manual-pdf: docs/manual.md has no <!-- version --> line" >&2; exit 1; }

log=$(mktemp)
trap 'rm -f "$src" "$log"' EXIT
status=0
"$repo/tools/manual-pdf/md2pdf.sh" "$src" "$out" 2>"$log" || status=$?
cat "$log" >&2
[[ $status -eq 0 ]] || exit "$status"
if grep -q "kept as code" "$log"; then
  echo "manual-pdf: a mermaid diagram did not render" >&2
  exit 1
fi
