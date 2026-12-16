# Run your own station

Start with a [native station build](build.md#station) on a separate Linux host. The supplied helper targets x86-64 and checks for Landlock ABI 4 or newer. The station also needs DarkIRC, media tools, a local data directory and host-specific network configuration.

## Prepare

Read these files in the pinned checkout under `darkfi/bin/community-radio/`.

| File | Decision |
| --- | --- |
| docs/operator.md | Service account, storage, deployment and recovery |
| docs/runtime.md | Media dependencies, Python helper and administration |
| docs/network.md | Service UID, DNS, firewall rules and verification |
| community_radio_config.toml | IRC identity, request policy, library and station name |
| contrib/broadcast.toml.example | HTTP and native listener settings |
| contrib/tor/torrc.example | Onion port mappings |
| docs/protocol.md | Native metadata and compatibility |

[Browse the pinned station sources on Codeberg](https://codeberg.org/shayan13g/darkfi/src/commit/059899c9033df60039772edb7c61c23f9f905eb5/bin/community-radio).

Choose a unique nickname, IRC username, channel, database, cache and onion identity. Keep the public listening addresses separate from the private loopback binds. Adapt the network template to your actual account and resolver. Check loaded rules and sandbox behavior before accepting media requests. Keep private settings outside the repository.

## Verify a second installation

1. Start one controller on a fresh database. Verify both local sockets, the IRC join and a progressing watchdog.
2. Submit a supported track in your own channel. Check queue progression and audible playback in Tor Browser.
3. Add the native address in an unchanged Android client. Join mid-track and check the title and artist through a transition.
4. Interrupt and restore the listener connection. Confirm audible recovery. Switch back to DRK RADIO and verify both entries survive an app restart.
5. Test a controlled host reboot, network policy enforcement and recovery from a backup. Record the revision and any skipped checks.

Do not run two controllers on the same database. Keep onion keys, cached recordings and station-owned ident clips private.
