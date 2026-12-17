# DarkFi Community Radio

Request a track in DarkIRC, listen over Tor, or run a station for your own community.

Community Radio pairs a Rust station with an optional player in the DarkFi app. Each station has its own operator, library, queue and onion address. When requests run out, Auto DJ draws from the local library.

**Source only · Community project · Independent installation testing in progress**

## Source code

| Component | Browse | Build |
| --- | --- | --- |
| Station | [Rust source](station/src) · [Broadcasting](station/src/broadcast.rs) · [Native protocol](station/src/p2p) | [Linux station](docs/build.md#station) |
| Radio plugin | [Player](plugin/src/plugin/radio.rs) · [Metadata](plugin/src/plugin/radio/metadata.rs) · [Visualizer](plugin/src/plugin/radio/visualizer.rs) | [Android player](docs/build.md#android-player) |
| Radio interface | [Controls](plugin/src/app/schema/radio.rs) · [Station editor](plugin/src/app/schema/radio/stations.rs) | [Manual integration](docs/integrate.md) |

The station runs independently of the app. Its Cargo manifest uses local DarkFi dependencies. The player compiles inside the DarkFi app. Download this repository to read the radio code or follow the [build guide](docs/build.md) to obtain the matching DarkFi checkout.

[Shared app changes](plugin/integration.diff) · [Exact revisions](REVISIONS.txt) · [Integrated development branch](https://codeberg.org/shayan13g/darkfi/src/branch/community-radio)

Use `make android RADIO=1` from `bin/app` in the matching DarkFi checkout. The [Android service](plugin/src/plugin/radio/RadioService.java) and [build helper](plugin/src/plugin/radio/build-android.sh) ship with the plugin. The standard Android build leaves Radio disabled.

## Listen to DRK RADIO

Join `#drk-radio` in DarkIRC. Send `!listen` for the station’s current addresses or `!now` for the track and artist.

| What you want to do | Where to start |
| --- | --- |
| Listen without compiling | Open the [DRK RADIO onion page](http://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion/) in Tor Browser. |
| Listen in DarkFi | [Build Android with the Radio plugin](docs/build.md#android-player), open Radio, then press Play. |
| Request music or vote | See the [DarkIRC commands](docs/listen.md#darkirc-commands). |
| Host a separate station | Start with the [operator guide](docs/operate.md). |

## Project status

Native Tor playback, title and artist display, and the station editor have been exercised on Android against DRK RADIO. Background and screen-off playback passed a device check on Android 13. Network interruptions and device power management can still affect playback. A clean second-host deployment, recovery rehearsal and load testing are still open. This project does not publish APKs or station executables.

[Build instructions](docs/build.md) · [Listener guide](docs/listen.md) · [Operator guide](docs/operate.md) · [Changes](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Reporting issues safely](SECURITY.md)
