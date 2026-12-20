# Source history

## Upstream integration and installation

- Align the distribution with the complete Community Radio contribution on the community-radio-review branch.
- Document the official DarkFi upstream source and the optional plugin integration requirements.
- Provide a Git-based manual integration procedure.
- Simplify source compilation and station installation instructions.
- Retain optional build helpers for reproducible preparation and verification.

The validated source revisions are recorded in [REVISIONS.txt](REVISIONS.txt).

## Operator handbook

[Integrated source at f2a79a2d6](https://codeberg.org/shayan13g/darkfi/src/commit/f2a79a2d67a1ec6e22e6f93c6522cd65647bc45b)

- Add station installation, configuration, administration, playback and recovery guides.
- Explain DarkIRC voting, Android controls and build choices.

## Station recovery and Android playback

[Integrated source at 445a710b0](https://codeberg.org/shayan13g/darkfi/src/commit/445a710b0a6438463713c5abbde7e4aaab19a7b4)

- The station checks database and cache ownership before recovery. Give each instance a separate database directory and cache directory.
- Startup reconciles missing recordings and cleans up interrupted preparation files.
- The Android player improves playback recovery and isolates notification controls.
- The verifier checks the complete source inventory, file contents, executable bits and shared integration diff.

## 2026-12-17 · Android playback and station reliability

[Integrated source at 7dd0f9bef13fa2883396f312c75d3fcc44547a02](https://codeberg.org/shayan13g/darkfi/src/commit/7dd0f9bef13fa2883396f312c75d3fcc44547a02)

- Enable the optional player with `make android RADIO=1`. The Android build stages the playback service and activity bridge separately.
- Android media controls expose live mute, resume and stop. The player uses updated typography and a triangle visualizer.
- The station supports HEAD on /radio.ogg and provides a curl-to-MPV command for Tor listeners.
- Media workers retry busy database operations within a fixed limit. Startup recovers interrupted resolutions.
- Station validation recorded 700 passing tests and two skipped native fixture tests. The Radio-enabled APK passed device acceptance on Android 13. The standard build was checked by dry run only. Independent host testing and long-duration reliability testing remain open.

## 2026-12-16 · Source distribution

Pinned DarkFi revision: [059899c9033df60039772edb7c61c23f9f905eb5](https://codeberg.org/shayan13g/darkfi/src/commit/059899c9033df60039772edb7c61c23f9f905eb5).

- The current distribution separates the station, player modules and shared application changes. The previous full snapshot remains in Git history.
- Station operators can manage a persistent library, community requests, votes, Auto DJ and optional spoken idents.
- Listeners can use an HTTP onion stream or native DarkFi audio with synchronized track metadata.
- The optional Android plugin provides station editing, saved addresses, playback controls and audio visualization.
- The checkout includes host configuration examples, the network helper and operator documentation.

This snapshot has no release tag or distributed binaries. Independent installation and screen-off playback remain open.
