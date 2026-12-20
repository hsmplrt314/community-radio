# Run your own station

Community Radio operates as an independent station. The graphical DarkFi application is optional for station operators.

For a new station, follow the complete [installation walkthrough](../station/docs/installation.md). It covers build requirements, the dedicated service account, storage, DarkIRC, Tor, network isolation, service startup and acceptance testing.

The following guides contain detailed configuration, playback, administration and maintenance instructions.

## Manage an existing station

[Local administration and command reference](../station/docs/admin.md) covers listing and searching recordings, inspecting requests, checking cache usage and removing cached audio. Run the following read-only checks on the station host using the example installation paths.

```sh
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio stats
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio list
```

Use the REQUEST column when selecting a recording. Each station needs its own database directory and cache directory.

## Choose a task

- [Install on a fresh host](../station/docs/installation.md)
- [Check every station setting](../station/docs/configuration.md)
- [Understand requests, voting, Auto DJ and media limits](../station/docs/playback.md)
- [Check HTTP, back up the station and troubleshoot recovery](../station/docs/maintenance.md)

## Prepare

Read these files in [station](../station), installed as `darkfi/bin/community-radio/` in the build checkout.

| File | Decision |
| --- | --- |
| [docs/operator.md](../station/docs/operator.md) | Service account, storage, deployment and recovery |
| [docs/runtime.md](../station/docs/runtime.md) | Media dependencies, Python helper and administration |
| [docs/network.md](../station/docs/network.md) | Service UID, DNS, firewall rules and verification |
| [community_radio_config.toml](../station/community_radio_config.toml) | IRC identity, request policy, library and station name |
| [contrib/broadcast.toml.example](../station/contrib/broadcast.toml.example) | HTTP and native listener settings |
| [contrib/tor/torrc.example](../station/contrib/tor/torrc.example) | Onion port mappings |
| [docs/protocol.md](../station/docs/protocol.md) | Native metadata and compatibility |


Choose a unique nickname, IRC username, channel, database, cache and onion identity. Keep the public listening addresses separate from the private loopback binds. Adapt the network template to your actual account and resolver. Check loaded rules and sandbox behavior before accepting media requests. Keep private settings outside the repository.

## Verify a second installation

1. Start one controller on a fresh database. Verify both local sockets, the IRC join and a progressing watchdog.
2. Submit a supported track in your own channel. Check queue progression and audible playback in Tor Browser.
3. Add the native address in a Radio-enabled DarkFi client. Join mid-track and check the title and artist through a transition.
4. Interrupt and restore the listener connection. Confirm audible recovery. Switch back to DRK RADIO and verify both entries survive an app restart.
5. Test a controlled host reboot, network policy enforcement and recovery from a backup. Record the revision and any skipped checks.

Do not run two controllers on the same database. Keep onion keys, cached recordings and station-owned ident clips private.
