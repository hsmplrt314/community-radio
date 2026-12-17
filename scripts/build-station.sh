#!/usr/bin/env bash
set -euo pipefail
source "$(dirname -- "$0")/common.sh"
need cargo rustc sha256sum
bash "$root/scripts/prepare.sh"
cd "$tree/bin/community-radio"
target=$(rustc -Vv | awk '/^host:/ {print $2}')
[[ -n $target ]] || fail "Could not identify the Rust host target."
RUSTFLAGS="" cargo build --locked --release --target="$target" --features station,p2p-tor --bins
out="${CARGO_TARGET_DIR:-target}/$target/release"
for name in community-radio community-radio-admin; do
    [[ -x $out/$name ]] || fail "Missing executable: $out/$name"
    sha256sum "$(realpath "$out/$name")"
done
printf 'Next: %s/docs/operate.md\n' "$root"
