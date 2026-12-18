# DarkFi Community Radio

**Listen over Tor, choose the next track in DarkIRC, or run a station for your community.**

[Open DRK RADIO in Tor Browser](http://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion/) · [Listen in DarkFi](docs/listen.md) · [Run a station](docs/operate.md) · [Admin commands](station/docs/admin.md) · [Integrate the plugin](docs/integrate.md)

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

Start with the [Linux prerequisites](docs/build.md#quick-start). Clone this distribution once.

```sh
git clone https://github.com/hsmplrt314/community-radio.git
cd community-radio
```

**Station operators** can build the station and administration tool with native Tor support.

```sh
./scripts/build-station.sh
```

Follow the [operator guide](docs/operate.md) to configure a separate IRC identity, library, media sandbox and onion service. Building leaves system services untouched.

**Android listeners** can build the DarkFi app with Radio alongside DarkIRC and DRK. Prepare the [apk build image](docs/build.md#quick-start) first.

```sh
./scripts/build-android.sh
```

Read the [signing and installation guide](station/docs/android.md) before installing. Each builder controls their own signing key.

Both commands fetch the [pinned DarkFi source](REVISIONS.txt) into a separate cache, compare the distribution and print the output paths and checksums. For an existing checkout, see [manual integration](docs/integrate.md).

## Explore the implementation

| Component | Source |
| --- | --- |
| Station | [Rust](station/src) · [Broadcasting](station/src/broadcast.rs) · [Native transport](station/src/p2p) |
| Player | [Controller](plugin/src/plugin/radio.rs) · [Metadata](plugin/src/plugin/radio/metadata.rs) · [Visualizer](plugin/src/plugin/radio/visualizer.rs) |
| Android | [Media service](plugin/src/plugin/radio/RadioService.java) · [Build helper](plugin/src/plugin/radio/build-android.sh) |
| Interface | [Player](plugin/src/app/schema/radio.rs) · [Station editor](plugin/src/app/schema/radio/stations.rs) |
| Integration | [Shared changes](plugin/integration.diff) · [Codeberg branch](https://codeberg.org/shayan13g/darkfi/src/branch/community-radio) |

[Architecture](docs/architecture.md) · [Troubleshooting](docs/troubleshooting.md) · [Changes](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Report issues safely](SECURITY.md)

Community-maintained, source-only distribution. The Radio-enabled app passed a device check on Android 13. Network and device power settings can affect background playback. Independent deployment, recovery rehearsal and load testing remain open.
