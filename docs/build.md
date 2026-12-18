# Build from source

## Quick start

Use Linux with Bash, Git, Python 3, GNU coreutils and awk. The reference build host is x86-64 Linux with Rust, Cargo, GNU Make and the native DarkFi build prerequisites. See the [pinned DarkFi checkout](https://codeberg.org/shayan13g/darkfi/src/commit/f2a79a2d67a1ec6e22e6f93c6522cd65647bc45b) for project requirements. These helpers do not install packages.

From the root of this GitHub distribution, prepare and inspect the pinned checkout with

```sh
./scripts/prepare.sh
./scripts/verify.sh
```

Preparation clones the integrated community-radio branch once, checks out the revision from REVISIONS.txt and runs verification. Verification compares source files and the shared diff. It does not compile the app or exercise a service. Both build helpers prepare automatically. Use a Git clone to preserve executable permissions.

The checkout lives under `$XDG_CACHE_HOME/darkfi-community-radio/<revision>` or `$HOME/.cache/darkfi-community-radio/<revision>`. Keep it separate from your development checkout.

### Build the station

```sh
./scripts/build-station.sh
```

The helper builds both binaries with station and p2p-tor enabled. It prints their checksums and paths. Read [operator requirements](operate.md) before configuring the host.

### Build Android

You also need Podman, wget and the local image named apk. If the image is missing, first run prepare.sh. Review the Dockerfile under bin/app in the printed checkout. To build that image from the distribution root, run

```sh
(
    set -eu
    rev=$(awk '$1=="radio" {print $2}' REVISIONS.txt)
    cd "${XDG_CACHE_HOME:-$HOME/.cache}/darkfi-community-radio/$rev/bin/app"
    podman build -t apk -f Dockerfile .
)
```

Then run

```sh
./scripts/build-android.sh
```

The helper invokes `make android RADIO=1` and leaves the APK in the printed checkout. It does not install the app. Move any earlier APK before another build. Review [signing and updates](../station/docs/android.md).

The remaining sections describe the manual alternative. If you already built with the helpers, skip them.

## Get a matching checkout

For the quickest build, use the integrated Codeberg revision. It already contains the station and player. Run this from a directory without a darkfi child folder. Linux x86-64 with Rust, Cargo and GNU Make is the reference environment. Install the DarkFi native build prerequisites for your platform.

```sh
(
    set -e
    test ! -e darkfi
    git clone --single-branch --branch community-radio https://codeberg.org/shayan13g/darkfi.git darkfi
    git -C darkfi checkout --detach f2a79a2d67a1ec6e22e6f93c6522cd65647bc45b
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
    make android RADIO=1
    test -s darkfi-app.apk
    sha256sum darkfi-app.apk
)
```

The example checks for an existing APK to avoid overwriting it. Running `make android` without `RADIO=1` builds the standard application at the same path. Keep your signing identity outside the checkout and reuse it for updates. The app uses the existing darkfi.darkfi_app package ID. An unrelated key can prevent an in-place update. The Makefile's install-apk target attempts to uninstall first, which can erase app data. Read the signing and update instructions before installing.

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
