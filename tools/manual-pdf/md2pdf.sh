#!/usr/bin/env bash
# Markdown (GitHub flavour, with Mermaid) to PDF via pandoc + Typst: the manual's PDF.
# A copy of md2pdf (the author's tool): the same pandoc call, filters, template and style, here so that the release
# workflow and a local build make the same PDF.
# Usage: tools/manual-pdf/md2pdf.sh input.md output.pdf
# Needs pandoc, typst and `npm ci` in this folder (mermaid-cli). Env: MD2PDF_AUTHOR, MD2PDF_PUPPETEER (a puppeteer
# config for mermaid-cli, e.g. puppeteer.json on a CI runner), TYPST (default: typst on the PATH).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
[[ $# -eq 2 ]] || { echo "usage: $(basename "$0") input.md output.pdf" >&2; exit 2; }
in=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
out=$2
[[ -f $in ]] || { echo "md2pdf: no such file: $1" >&2; exit 1; }
[[ -x $here/node_modules/.bin/mmdc ]] || { echo "md2pdf: run 'npm ci' in $here first" >&2; exit 1; }

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

export MD2PDF_MMDC=$here/node_modules/.bin/mmdc
export MD2PDF_MERMAID_CONFIG=$here/mermaid.json
export MD2PDF_TMP=$tmp
MD2PDF_SRCDIR=$(dirname "$in")
export MD2PDF_SRCDIR

pandoc "$in" -f gfm -t typst -s --wrap=none \
  --template="$here/template.typ" -H "$here/style.typ" \
  -M author="${MD2PDF_AUTHOR:-Martin Erzberger}" \
  --lua-filter="$here/metadata.lua" --lua-filter="$here/mermaid.lua" -o "$tmp/doc.typ"
"${TYPST:-typst}" compile --root / "$tmp/doc.typ" "$out"
echo "md2pdf: wrote $out"
