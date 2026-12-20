# Build from source

## Quick start

Community Radio requires a compatible DarkFi source checkout containing the station and optional player integration.

The official DarkFi source and build environment are available at https://git.dark.fi/darkrenaissance/darkfi.

The [revision record](../REVISIONS.txt) identifies the validated upstream base and complete Community Radio contribution. Use these revisions to reproduce the tested source combination.

The reference build environment is Linux x86-64 with Git, Rust, Cargo, GNU Make and the native DarkFi build dependencies.

## Get a matching checkout

From a directory where you keep your source projects:

```sh
git clone https://github.com/hsmplrt314/community-radio.git
cd community-radio

radio=$(awk '$1=="radio" {print $2}' REVISIONS.txt)

git clone --no-checkout --single-branch --branch master \
    https://git.dark.fi/darkrenaissance/darkfi ../darkfi-radio

git -C ../darkfi-radio fetch --no-tags \
    https://codeberg.org/shayan13g/darkfi.git \
    "refs/tags/community-radio-$radio"

git -C ../darkfi-radio checkout --detach "$radio"
cd ../darkfi-radio
```

The resulting `darkfi-radio` checkout contains the complete validated integration.

Published release references preserve the exact validated source revisions.

Users with an existing DarkFi checkout can follow the [manual integration guide](integrate.md).

## Android player

The optional player is compiled into the full DarkFi application alongside its other enabled plugins.

Install Podman, wget and the DarkFi Android build prerequisites. The Makefile expects a local container image named `apk`.

From the DarkFi checkout:

```sh
cd bin/app
podman image inspect apk --format '{{.Id}}'
```

If the image is missing, review the Dockerfile in this directory and build the image:

```sh
podman build -t apk -f Dockerfile .
```

Build with Radio enabled:

```sh
make android RADIO=1
```

The resulting application is `bin/app/darkfi-app.apk`, relative to the DarkFi repository root.

To build the standard application with Radio disabled:

```sh
make android
```

Both variants use the same Android package identity and output filename.

See the [Android installation guide](../station/docs/android.md) for verification, signing and installation. Keep the signing identity used for the original installation when performing updates.

## Station

A station requires the full compatible DarkFi source tree for its local Cargo dependencies.

From the DarkFi repository root:

```sh
cd bin/community-radio
target=$(rustc -Vv | awk '/^host:/ {print $2}')
RUSTFLAGS="" cargo build --locked --release --target="$target" --features station,p2p-tor --bins
```

With the default Cargo output directory, the binaries are:

- `target/<host>/release/community-radio`
- `target/<host>/release/community-radio-admin`

Building does not configure or start the station.

Follow the [station installation walkthrough](../station/docs/installation.md) for service accounts, configuration, Tor, DarkIRC and network isolation.

## Optional build helpers

From the Community Radio distribution root:

```sh
./scripts/prepare.sh
./scripts/verify.sh
```

The preparation helper obtains the official DarkFi source and the exact Community Radio integration recorded in REVISIONS.txt. It creates a separate build checkout and verifies the distributed station, plugin files and shared integration changes.

The prepared checkout is stored under:

```text
${XDG_CACHE_HOME:-$HOME/.cache}/darkfi-community-radio/<revision>
```

The helpers require Bash, Git, Python 3, GNU coreutils and awk, in addition to the component-specific build prerequisites.

To compile the station:

```sh
./scripts/build-station.sh
```

To compile Android, first prepare the `apk` image using the Dockerfile in `bin/app` inside the prepared checkout. Then run:

```sh
./scripts/build-android.sh
```

Both build helpers prepare and verify the source automatically. They report the resulting files and checksums.

The helpers do not install system packages, configure services, install APKs or create a permanent signing key for the user.
