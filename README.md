# DarkFi Community Radio

Request a track in DarkIRC, listen over Tor, or run a station for your own community.

Community Radio pairs a Rust station with an optional player in the DarkFi app. Each station has its own operator, library, queue and onion address. When requests run out, Auto DJ draws from the local library.

**Source only · Community project · Independent installation testing in progress**

## Listen to DRK RADIO

Join `#drk-radio` in DarkIRC. Send `!listen` for the station’s current addresses or `!now` for the track and artist.

| What you want to do | Where to start |
| --- | --- |
| Listen without compiling | Open the [DRK RADIO onion page](http://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion/) in Tor Browser. |
| Listen in DarkFi | [Build Android with the Radio plugin](docs/build.md#android-player), open Radio, then press Play. |
| Request music or vote | See the [DarkIRC commands](docs/listen.md#darkirc-commands). |
| Host a separate station | Start with the [operator guide](docs/operate.md). |

## Get the source

This repository points to a specific revision of the full DarkFi fork on Codeberg. The station and app share code through local Cargo paths. Keeping them in the same checkout lets you build either one.

From a Git clone of this guide, run

```sh
git submodule update --init -- darkfi
git -C darkfi rev-parse HEAD
```

Expected revision: [059899c9033df60039772edb7c61c23f9f905eb5](https://codeberg.org/shayan13g/darkfi/commit/059899c9033df60039772edb7c61c23f9f905eb5).

If you downloaded a ZIP, use the [direct checkout instructions](docs/build.md#direct-checkout). GitHub source ZIPs do not include the contents of the DarkFi submodule.

## Project status

Native Tor playback, title and artist display, and the station editor have been exercised on Android against DRK RADIO. Screen-off playback remains unreliable. A clean second-host deployment, recovery rehearsal and load testing are still open. This project does not publish APKs or station executables.

[Build instructions](docs/build.md) · [Listener guide](docs/listen.md) · [Operator guide](docs/operate.md) · [Changes](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Reporting issues safely](SECURITY.md)
