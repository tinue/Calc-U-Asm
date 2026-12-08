#!/usr/bin/env bash
#
# Assembles one release archive for the current platform.
#
# Invoked by .github/workflows/release.yml with:
#   MATRIX_NAME  macos-arm64 | linux-x86_64 | linux-aarch64 | windows-x86_64 | windows-aarch64
#   TARGET       the rustc target triple already built
#   ARCHIVE      the output file (….tar.gz or ….zip)
#
# Layout: cuasm-<matrix name>/{cuasm[.exe], LICENSE, README.md, CHANGELOG.md, syntax.md, manual.md, img/}

set -euo pipefail

: "${MATRIX_NAME:?}" "${TARGET:?}" "${ARCHIVE:?}"

stage="cuasm-${MATRIX_NAME}"
rm -rf "$stage"
mkdir -p "$stage"
cp LICENSE README.md CHANGELOG.md docs/syntax.md docs/manual.md "$stage/"
cp -R docs/img "$stage/"   # the manual's pictures, at the path it links them by

rel="target/${TARGET}/release"
case "$MATRIX_NAME" in
  windows-*) cp "$rel/cuasm.exe" "$stage/" ;;
  macos-* | linux-*) cp "$rel/cuasm" "$stage/" ;;
  *) echo "package.sh: unknown MATRIX_NAME '$MATRIX_NAME'" >&2; exit 1 ;;
esac

echo "── archive contents ──────────────────────────────"
find "$stage" -type f | sort
echo "──────────────────────────────────────────────────"

case "$ARCHIVE" in
  *.zip)    7z a -tzip "$ARCHIVE" "$stage" >/dev/null ;;
  *.tar.gz) tar czf "$ARCHIVE" "$stage" ;;
  *) echo "package.sh: unknown archive type '$ARCHIVE'" >&2; exit 1 ;;
esac

echo "wrote $ARCHIVE ($(du -h "$ARCHIVE" | cut -f1))"
