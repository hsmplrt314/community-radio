# Build from source

Commands below start in the folder containing this guide. Use a clean source checkout. The documented reference environment is Linux x86-64 with Rust, Cargo and GNU Make. Follow the DarkFi prerequisites at the pinned revision for native libraries and build tools.

## Direct checkout

If you have already initialized the darkfi submodule, skip this section. For a ZIP download or standalone checkout, run this in a directory without an existing darkfi checkout.

```sh
(
    set -e
    git clone --branch community-radio --single-branch https://codeberg.org/shayan13g/darkfi.git darkfi
    git -C darkfi checkout --detach 059899c9033df60039772edb7c61c23f9f905eb5
)
```

## Verify the revision

```sh
git -C darkfi rev-parse HEAD
git -C darkfi status --short
```

Check for the exact commit above and a clean worktree. The branch can advance between releases.

## Android player

The optional plugin adds a player to DarkFi alongside DarkIRC and DRK. No station process is needed to listen. Prepare Podman, wget and the DarkFi Android build image named apk. See [the Android guide at this revision](https://codeberg.org/shayan13g/darkfi/src/commit/059899c9033df60039772edb7c61c23f9f905eb5/bin/community-radio/docs/android.md) for prerequisites and builder-managed signing.

```sh
(
    set -e
    cd darkfi/bin/app
    podman image inspect apk --format '{{.Id}}'
    test ! -e darkfi-app.apk
    make android RELEASE_FEATURES="--features=schema-app,enable-filelog,enable-plugin-darkirc,enable-plugin-drk,enable-plugin-radio"
    test -s darkfi-app.apk
    sha256sum darkfi-app.apk
)
```

The build expects a fresh output path. Preserve earlier builds separately. Keep your signing identity outside the checkout and reuse it for updates. The app uses the existing darkfi.darkfi_app package ID. An unrelated key can prevent an in-place update. The Makefile's install-apk target attempts to uninstall first, which can erase app data. Read the signing and update instructions before installing.

## Station

Use the full checkout even if you only need the station. The default build omits native transport. To build both the station and its administration tool with native Tor support, run

```sh
(
    set -e
    cd darkfi/bin/community-radio
    target=$(rustc -Vv | sed -n 's/^host: //p')
    RUSTFLAGS="" cargo build --locked --release --target="$target" --features station,p2p-tor --bins
    sha256sum "target/$target/release/community-radio" "target/$target/release/community-radio-admin"
)
```

Building does not configure the service. Continue with the [operator guide](operate.md) before starting it.
