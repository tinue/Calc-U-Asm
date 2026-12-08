#!/bin/sh
# Pushes `main` and the release tags of this (SHA-256) repository to its SHA-1 mirror,
# github.com/tinue/Calc-U-Asm-sha1. Cargo cannot fetch a SHA-256 repository, so Rust consumers
# (sharpdx-ffi's feature `asm`) depend on the mirror: `cuasm = { git = MIRROR, tag = "vX.Y.Z" }`.
#
# Run after every `release --release` (PLAN §11, the release chain). The mirror is rebuilt from
# scratch each time with `git fast-export | git fast-import`; that is deterministic, so the same
# history gives the same SHA-1 commits and the push only adds the new release.
#
# Usage: tools/sha1-mirror.sh [--dry-run]
set -eu

MIRROR=${CUASM_SHA1_MIRROR:-git@github.com:tinue/Calc-U-Asm-sha1.git}
cd "$(git rev-parse --show-toplevel)"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git init -q --bare --object-format=sha1 "$tmp/m.git"
# shellcheck disable=SC2046 # one argument per tag
git fast-export --signed-tags=strip --reencode=no main $(git tag -l 'v*' | sed 's|^|refs/tags/|') |
    git -C "$tmp/m.git" fast-import --quiet

for t in $(git tag -l 'v*'); do
    # Object ids differ between the two hash functions; the files must not.
    mkdir "$tmp/a" "$tmp/b"
    git archive "$t" | tar -x -C "$tmp/a"
    git -C "$tmp/m.git" archive "$t" | tar -x -C "$tmp/b"
    diff -r "$tmp/a" "$tmp/b" >/dev/null || {
        echo "sha1-mirror: $t has other files in the mirror" >&2
        exit 1
    }
    rm -rf "$tmp/a" "$tmp/b"
done
git -C "$tmp/m.git" log --oneline -1 main

if [ "${1:-}" = --dry-run ]; then
    echo "sha1-mirror: dry run, nothing pushed to $MIRROR"
else
    git -C "$tmp/m.git" push --quiet "$MIRROR" main --tags
    echo "sha1-mirror: pushed main and $(git tag -l 'v*' | wc -l | tr -d ' ') tags to $MIRROR"
fi
