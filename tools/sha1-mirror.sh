#!/bin/sh
# Pushes `main` and the release tags of this (SHA-256) repository to its SHA-1 mirror,
# github.com/tinue/Calc-U-Asm-sha1. Cargo cannot fetch a SHA-256 repository, so Rust consumers
# (sharpdx's crates) depend on the mirror: `cuasm = { git = MIRROR, tag = "vX.Y.Z" }`.
#
# Run after every release and pre-release (release.yaml's post_release does). The mirror is
# rebuilt from scratch each time with `git fast-export | git fast-import`; that is
# deterministic, so the same history gives the same SHA-1 commits. The tags are origin's: a
# `-pre` tag that moved is moved in the mirror too (--force), one that is gone is deleted
# there (--prune).
#
# Usage: tools/sha1-mirror.sh [--dry-run]
#        tools/sha1-mirror.sh --verify TAG   the mirror's TAG has this repository's files;
#                                            prints its SHA-1 commit
set -eu

MIRROR=${CUASM_SHA1_MIRROR:-git@github.com:tinue/Calc-U-Asm-sha1.git}
MIRROR_READ=${CUASM_SHA1_MIRROR_READ:-https://github.com/tinue/Calc-U-Asm-sha1.git}
# This repository, wherever it is run from (the consumers' pin scripts run it).
cd "$(dirname "$0")/.."

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Whether $2 (a repository) has at tag $1 the files this repository has there.
same_files() {
    mkdir "$tmp/a" "$tmp/b"
    git archive "$1" | tar -x -C "$tmp/a"
    git -C "$2" archive "$1" | tar -x -C "$tmp/b"
    ok=0
    diff -r "$tmp/a" "$tmp/b" >/dev/null || ok=1
    rm -rf "$tmp/a" "$tmp/b"
    return $ok
}

if [ "${1:-}" = --verify ]; then
    tag=${2:?usage: tools/sha1-mirror.sh --verify TAG}
    git fetch -q --force origin "refs/tags/$tag:refs/tags/$tag" ||
        { echo "sha1-mirror: origin has no tag $tag" >&2; exit 1; }
    git init -q --bare --object-format=sha1 "$tmp/v.git"
    git -C "$tmp/v.git" fetch -q "$MIRROR_READ" "refs/tags/$tag:refs/tags/$tag" ||
        { echo "sha1-mirror: the mirror has no tag $tag; run tools/sha1-mirror.sh" >&2; exit 1; }
    same_files "$tag" "$tmp/v.git" ||
        { echo "sha1-mirror: the mirror's $tag has other files than origin's; run tools/sha1-mirror.sh" >&2; exit 1; }
    git -C "$tmp/v.git" rev-parse "$tag^{commit}"
    exit 0
fi

# Origin's release tags, as origin has them now.
git fetch -q --force origin main 'refs/tags/v*:refs/tags/v*'
tags=$(git ls-remote --tags --refs origin 'v*' | sed 's|.*refs/tags/||')
[ -n "$tags" ] || { echo "sha1-mirror: origin has no release tags" >&2; exit 1; }

git init -q --bare --object-format=sha1 "$tmp/m.git"
# shellcheck disable=SC2046 # one argument per tag
git fast-export --signed-tags=strip --reencode=no origin/main $(echo "$tags" | sed 's|^|refs/tags/|') |
    git -C "$tmp/m.git" fast-import --quiet
# fast-export names the branch by the ref it was given.
git -C "$tmp/m.git" update-ref refs/heads/main refs/remotes/origin/main

for t in $tags; do
    # Object ids differ between the two hash functions; the files must not.
    same_files "$t" "$tmp/m.git" || { echo "sha1-mirror: $t has other files in the mirror" >&2; exit 1; }
done
git -C "$tmp/m.git" log --oneline -1 main

if [ "${1:-}" = --dry-run ]; then
    echo "sha1-mirror: dry run, nothing pushed to $MIRROR"
else
    git -C "$tmp/m.git" push --quiet --force --prune "$MIRROR" main 'refs/tags/*:refs/tags/*'
    echo "sha1-mirror: pushed main and $(echo "$tags" | wc -l | tr -d ' ') tags to $MIRROR"
fi
