# Build from source

## Get a matching checkout

For the quickest build, use the integrated Codeberg revision. It already contains the station and player. Run this from a directory without a darkfi child folder. Linux x86-64 with Rust, Cargo and GNU Make is the reference environment. Install the DarkFi native build prerequisites for your platform.

```sh
(
    set -e
    test ! -e darkfi
    git clone --single-branch --branch community-radio https://codeberg.org/shayan13g/darkfi.git darkfi
    git -C darkfi checkout --detach 059899c9033df60039772edb7c61c23f9f905eb5
)
```

To integrate the GitHub files into a clean DarkFi base yourself, follow [manual integration](integrate.md) instead. Start the build commands below from the parent of darkfi.

## Android player

The optional plugin adds a player to DarkFi alongside DarkIRC and DRK. No station process is needed to listen. Prepare Podman, wget and the DarkFi Android build image named apk. See [the Android guide at this revision](../station/docs/android.md) for prerequisites and builder-managed signing.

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
