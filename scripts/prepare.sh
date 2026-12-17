#!/usr/bin/env bash
set -euo pipefail
source "$(dirname -- "$0")/common.sh"
need python3 mktemp
if [[ ! -e $tree && ! -L $tree ]]; then
    mkdir -p -- "$cache"
    tmp=$(mktemp -d "$cache/.prepare.XXXXXXXX")
    trap 'rm -rf -- "$tmp"' EXIT
    git clone --no-checkout --single-branch --branch community-radio "$url" "$tmp/source"
    git -C "$tmp/source" checkout --detach "$rev"
    mv -T -- "$tmp/source" "$tree"
fi
bash "$root/scripts/verify.sh"
