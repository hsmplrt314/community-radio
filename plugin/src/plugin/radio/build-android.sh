#!/bin/sh
set -eu

plugin=src/plugin/radio
app=/root/darkfi/bin/app

mkdir -p target

out=$(mktemp -d "$PWD/target/radio-android.XXXXXXXX")

trap 'rm -rf -- "$out"' EXIT

mkdir "$out/artifacts"

test -s "$plugin/MainActivity.inc"
test -s "$plugin/RadioService.java"
test -s radio-android.toml

grep -qx '//% MAIN_ACTIVITY_BODY' java/MainActivity.java

cp -R java "$out/java"
cp "$plugin/RadioService.java" "$out/java/"

sed '/^\/\/% MAIN_ACTIVITY_BODY$/r src/plugin/radio/MainActivity.inc' \
    java/MainActivity.java > "$out/java/MainActivity.java"

grep -Fq 'public int startRadioPlayback(' \
    "$out/java/MainActivity.java"

sed '/^[[:space:]]*java_files *= *\[$/a\
    "java/RadioService.java",
' quad.toml > "$out/quad.toml"

grep -Fq '"java/RadioService.java"' "$out/quad.toml"

{
    cat Cargo.toml
    printf '\n'
    cat radio-android.toml
} > "$out/Cargo.toml"

podman run --rm \
    -v "$PWD/../..:/root/darkfi" \
    -v "$out/Cargo.toml:$app/Cargo.toml:ro" \
    -v "$out/quad.toml:$app/quad.toml:ro" \
    -v "$out/java:$app/java:ro" \
    -v "$out/artifacts:$app/target/android-artifacts" \
    -w "$app" \
    -t apk cargo quad-apk build \
    --no-default-features \
    --release \
    "$@"

test -s "$out/artifacts/release/apk/darkfi-app.apk"

mv "$out/artifacts/release/apk/darkfi-app.apk" darkfi-app.apk
