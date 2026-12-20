# DarkFi Community Radio

**Listen over Tor, choose the next track in DarkIRC, or run a station for your community.**

[Open DRK RADIO in Tor Browser](http://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion/) · [Listen in DarkFi](docs/listen.md) · [Run a station](docs/operate.md) · [Admin commands](station/docs/admin.md) · [Integrate the plugin](docs/integrate.md)

## DarkFi integration

Community Radio is an independent broadcasting system and an optional player plugin for the DarkFi alpha application.

The player requires a compatible DarkFi source checkout and is enabled when building the application.

The official DarkFi project is available at https://git.dark.fi/darkrenaissance/darkfi.

Until Community Radio is merged upstream, users can integrate the published contribution into a compatible upstream checkout. Users who want to reproduce the validated implementation can follow the exact revision recorded in this distribution.

- [Build from source](docs/build.md)
- [Integrate into an existing DarkFi checkout](docs/integrate.md)
- [Install an independent station](station/docs/installation.md)
- [Validated source revisions](REVISIONS.txt)

## Listen now

Open the link above in Tor Browser and press Play. No build or account is needed for browser listening. If the address changes, ask for `!listen` in `#drk-radio` on DarkIRC.

For MPV, start a local Tor SOCKS proxy on port 9050 and run

```sh
curl -fsS --socks5-hostname 127.0.0.1:9050 \
    'http://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion/radio.ogg' |
    mpv --no-video --no-ytdl -
```

In a Radio-enabled DarkFi app, open **Radio → Saved Stations → Add**, paste the native address, save the station, select it and press Play.

```text
tor://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion:19080
```

## Android player

| Playback | Saved stations | Station configuration |
| :---: | :---: | :---: |
| [<img src="docs/images/player.jpg" width="245" alt="DRK RADIO playing a track with a violet triangle visualizer and volume controls">](docs/images/player.jpg) | [<img src="docs/images/saved-stations.jpg" width="245" alt="Saved station list with DRK RADIO selected">](docs/images/saved-stations.jpg) | [<img src="docs/images/station-configuration.jpg" width="245" alt="Station name and native endpoint editor">](docs/images/station-configuration.jpg) |

Tap a saved station to select it or hold to edit. Use the full native address above when adding a station.

## Choose the next track

Join `#drk-radio` in DarkIRC. When no community request is ready, Auto DJ draws from the station library.

| Send | What happens |
| --- | --- |
| `!now` | See the current track and artist. |
| `!request <url>` | Submit a supported track for processing. |
| `!queue` | Check upcoming requests and their IDs. |
| `!vote <id>` | Vote for a queued track. |
| `!skip` | Request a skip under the station's voting policy. |
| `!listen` | Get current listening options. |
| `!help` | See available commands. |

## Run a station

[Install on a new host](station/docs/installation.md) · [Configure a station](station/docs/configuration.md) · [Requests and voting](station/docs/playback.md) · [Monitor and recover](station/docs/maintenance.md)

The station runs without the graphical app. The optional player is compiled into DarkFi. An existing Android installation needs a compatible Radio-enabled build to add the player. Browser and mpv listeners can use the stream directly.

## Build from source

Follow the [build guide](docs/build.md) for the validated source checkout and build prerequisites.

### Android player

From `bin/app` in the integrated DarkFi checkout:

```sh
make android RADIO=1
```

The standard DarkFi build remains available using `make android`.

See the [Android installation guide](station/docs/android.md) for signing and installing the resulting APK.

### Independent station

From `bin/community-radio` in the integrated DarkFi checkout:

```sh
target=$(rustc -Vv | awk '/^host: / {print $2}')
RUSTFLAGS="" cargo build --locked --release --target="$target" --features station,p2p-tor --bins
```

Continue with the [station installation guide](station/docs/installation.md).

### Optional build helpers

The shell helpers provide convenient preparation, source verification and compilation:

```sh
./scripts/prepare.sh
./scripts/verify.sh
./scripts/build-android.sh
./scripts/build-station.sh
```

Choose the build helper appropriate to the component you need. Both require the build prerequisites described in the [build guide](docs/build.md).

The helpers prepare a separate source checkout and leave system installation, station configuration and APK signing decisions under the user's control.

## Explore the implementation

| Component | Source |
| --- | --- |
| Station | [Rust](station/src) · [Broadcasting](station/src/broadcast.rs) · [Native transport](station/src/p2p) |
| Player | [Controller](plugin/src/plugin/radio.rs) · [Metadata](plugin/src/plugin/radio/metadata.rs) · [Visualizer](plugin/src/plugin/radio/visualizer.rs) |
| Android | [Media service](plugin/src/plugin/radio/RadioService.java) · [Build helper](plugin/src/plugin/radio/build-android.sh) |
| Interface | [Player](plugin/src/app/schema/radio.rs) · [Station editor](plugin/src/app/schema/radio/stations.rs) |
| Integration | [Official DarkFi source](https://git.dark.fi/darkrenaissance/darkfi) · [Shared changes](plugin/integration.diff) · [Community Radio contribution](https://codeberg.org/shayan13g/darkfi/src/branch/community-radio-review) · [Validated revisions](REVISIONS.txt) |

[Architecture](docs/architecture.md) · [Troubleshooting](docs/troubleshooting.md) · [Changes](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Report issues safely](SECURITY.md)

Community-maintained, source-only distribution. The Radio-enabled app passed a device check on Android 13. Network and device power settings can affect background playback. Independent deployment, recovery rehearsal and load testing remain open.
