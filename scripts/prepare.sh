#!/usr/bin/env bash
set -euo pipefail
source "$(dirname -- "$0")/common.sh"

need python3 mktemp

if [[ ! -e $tree && ! -L $tree ]]; then
    mkdir -p -- "$cache"
    tmp=$(mktemp -d "$cache/.prepare.XXXXXXXX")
    trap 'rm -rf -- "$tmp"' EXIT

    git clone --no-checkout --single-branch --branch master \
        "$upstream" "$tmp/source"

    git -C "$tmp/source" fetch --no-tags "$url" "$release_ref"

    [[ $(git -C "$tmp/source" rev-parse FETCH_HEAD) == "$rev" ]] ||
        fail "Published release revision differs from REVISIONS.txt."

    git -C "$tmp/source" checkout --detach "$rev"

    mv -T -- "$tmp/source" "$tree"
fi

bash "$root/scripts/verify.sh"
