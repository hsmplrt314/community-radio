# Community Radio

Community Radio is a station for DarkIRC communities and an optional player in the DarkFi app. Listeners can request tracks, vote and listen in a browser or over the native DarkFi connection. Auto DJ draws from the station library when the community queue is empty.

**We distribute source only.** Operators build their own station. Android users build the DarkFi app with Radio enabled and manage their own signing identity. Browser listeners can use an existing station without compiling either component.

## DarkFi integration

Community Radio consists of an independent broadcasting station and an optional player plugin for the DarkFi alpha application.

The player is compiled into a compatible, functional DarkFi application using the `enable-plugin-radio` Cargo feature.

The official DarkFi source code is available from the [upstream repository](https://git.dark.fi/darkrenaissance/darkfi).

The [Community Radio distribution](https://github.com/hsmplrt314/community-radio) provides the validated source revisions, integration instructions and installation guides.

Compatibility with newer upstream revisions depends on changes to DarkFi's application interfaces, networking dependencies and build system.

The station operates independently of the graphical application. Listeners can use an existing station, and station operators can run their own station without building the Android application.

## Choose a starting point

| Goal | Guide |
| --- | --- |
| Tune in or manage saved stations | [Listening](docs/listener.md) |
| Build the Android app with Radio | [Android build and updates](docs/android.md) |
| Run an independent station | [Installation guide](docs/installation.md) |
| Prepare the host and media sandbox | [Runtime](docs/runtime.md) and [network policy](docs/network.md) |
| Understand native track metadata | [Protocol](docs/protocol.md) |
| Prepare a source release | [Release checklist](docs/release.md) |

## Optional DarkFi application plugin

Community Radio integrates into the existing DarkFi application.

From the full DarkFi checkout, build the Android application with Radio enabled.

```sh
cd bin/app
make android RADIO=1
```

The standard Android build remains available through `make android`.

The Radio plugin includes native Tor playback, synchronized track information, saved stations, volume and mute controls, an audio-responsive visualizer and Android media controls.

Listeners can use an existing station without operating their own server.

See the [Android build guide](docs/android.md) and [listener guide](docs/listener.md) for installation and playback instructions.

## Listen from a terminal

Ask the station bot for `!listen mpv` to obtain a ready-to-use command.

With curl, MPV and a local Tor SOCKS proxy, replace the example hostname and run

```sh
curl -fsS --socks5-hostname 127.0.0.1:9050 \
    'http://hostname.onion/radio.ogg' |
    mpv --no-video --no-ytdl -
```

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
