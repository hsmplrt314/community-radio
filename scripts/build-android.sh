#!/usr/bin/env bash
set -euo pipefail
source "$(dirname -- "$0")/common.sh"
need make podman wget cargo rustc sha256sum
bash "$root/scripts/prepare.sh"
cd "$tree/bin/app"
[[ ! -e darkfi-app.apk && ! -L darkfi-app.apk ]] || fail "Move $PWD/darkfi-app.apk before rebuilding."
podman image inspect apk --format '{{.Id}}' || fail "Prepare the apk image as described in docs/build.md."
make android RADIO=1
[[ -s darkfi-app.apk ]] || fail "No APK produced."
sha256sum "$PWD/darkfi-app.apk"
printf 'Check signing and installation instructions in %s/station/docs/android.md\n' "$root"
