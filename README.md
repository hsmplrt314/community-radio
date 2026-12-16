# DarkFi Community Radio

Request a track in DarkIRC, listen over Tor, or run a station for your own community.

Community Radio pairs a Rust station with an optional player in the DarkFi app. Each station has its own operator, library, queue and onion address. When requests run out, Auto DJ draws from the local library.

**Source only · Community project · Independent installation testing in progress**

## Browse the Rust source

- [Station source](darkfi/bin/community-radio/src) · [Entry point](darkfi/bin/community-radio/src/main.rs) · [Broadcasting](darkfi/bin/community-radio/src/broadcast.rs)
- [Native radio protocol](darkfi/bin/community-radio/src/p2p) · [Track metadata](darkfi/bin/community-radio/src/p2p/metadata.rs)
- [Player plugin](darkfi/bin/app/src/plugin/radio.rs) · [Station manager](darkfi/bin/app/src/plugin/radio/stations.rs) · [Visualizer](darkfi/bin/app/src/plugin/radio/visualizer.rs)
- [Radio interface](darkfi/bin/app/src/app/schema/radio.rs) · [Saved stations](darkfi/bin/app/src/app/schema/radio/stations.rs)

The [DarkFi source tree](darkfi) is included at [Codeberg revision 059899c90](https://codeberg.org/shayan13g/darkfi/src/commit/059899c9033df60039772edb7c61c23f9f905eb5). Keep the full directory together for local Cargo dependencies.

## Listen to DRK RADIO

Join `#drk-radio` in DarkIRC. Send `!listen` for the station’s current addresses or `!now` for the track and artist.

| What you want to do | Where to start |
| --- | --- |
| Listen without compiling | Open the [DRK RADIO onion page](http://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion/) in Tor Browser. |
| Listen in DarkFi | [Build Android with the Radio plugin](docs/build.md#android-player), open Radio, then press Play. |
| Request music or vote | See the [DarkIRC commands](docs/listen.md#darkirc-commands). |
| Host a separate station | Start with the [operator guide](docs/operate.md). |

## Get the source

Download **Code → Download ZIP** and extract it, or run

```sh
git clone https://github.com/hsmplrt314/community-radio.git
cd community-radio
```

Follow the [build guide](docs/build.md) from the folder containing this README.

## Project status

Native Tor playback, title and artist display, and the station editor have been exercised on Android against DRK RADIO. Screen-off playback remains unreliable. A clean second-host deployment, recovery rehearsal and load testing are still open. This project does not publish APKs or station executables.

[Build instructions](docs/build.md) · [Listener guide](docs/listen.md) · [Operator guide](docs/operate.md) · [Changes](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Reporting issues safely](SECURITY.md)
