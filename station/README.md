# Community Radio

Community Radio is a station for DarkIRC communities and an optional player in the DarkFi app. Listeners can request tracks, vote and listen in a browser or over the native DarkFi connection. Auto DJ draws from the station library when the community queue is empty.

**We distribute source only.** Operators build their own station. Android users build the DarkFi app with Radio enabled and manage their own signing identity. Browser listeners can use an existing station without compiling either component.

## Choose a starting point

| Goal | Guide |
| --- | --- |
| Tune in or manage saved stations | [Listening](docs/listener.md) |
| Build the Android app with Radio | [Android build and updates](docs/android.md) |
| Run an independent station | [Operator guide](docs/operator.md) |
| Prepare the host and media sandbox | [Runtime](docs/runtime.md) and [network policy](docs/network.md) |
| Understand native track metadata | [Protocol](docs/protocol.md) |
| Prepare a source release | [Release checklist](docs/release.md) |

## Build a station on Linux

Use a full DarkFi checkout containing this directory. Cargo resolves the DarkFi library at the repository root and the serial crate under src/serial. Copying bin/community-radio alone omits both dependencies.

From the repository root, with Rust and the DarkFi build prerequisites installed, run

```sh
cd bin/community-radio
target=$(rustc -Vv | sed -n 's/^host: //p')
RUSTFLAGS="" cargo build --locked --release --target="$target" --features station,p2p-tor --bins
```

The output directory is `target/<host>/release/`. The binaries are `community-radio` and `community-radio-admin`. The default Makefile build enables the station feature alone. Use the explicit command above for native Tor support.

## Before connecting

Choose a unique DarkIRC identity, channel and private data directory. Keep the live TOML, database, cache, recordings and onion keys outside the checkout. Only one controller should use a station database.

The [service units](contrib/systemd/), [nftables example](contrib/nftables/network.nft.example), [Python Landlock helper](contrib/landlock/community-radio-landlock) and [Tor example](contrib/tor/torrc.example) are included for review. Adapt them to the host before use. Independent installation and enforcement testing remain open.
