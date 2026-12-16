# Build from source

Start in the distribution root containing README.md and the darkfi directory. A normal clone or extracted GitHub ZIP includes the radio code. The reference environment is Linux x86-64 with Rust, Cargo and GNU Make. Follow the [DarkFi prerequisites](../darkfi/README.md) for native libraries and build tools.

## Check the source layout

```sh
ls darkfi/bin/community-radio/src/main.rs darkfi/bin/app/src/plugin/radio.rs
```

See the [source history](../CHANGELOG.md) for the corresponding Codeberg revision.

## Android player

The optional plugin adds a player to DarkFi alongside DarkIRC and DRK. No station process is needed to listen. Prepare Podman, wget and the DarkFi Android build image named apk. See [the Android guide at this revision](../darkfi/bin/community-radio/docs/android.md) for prerequisites and builder-managed signing.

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
