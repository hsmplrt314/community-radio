# Station configuration reference

Start with the [sample TOML](../community_radio_config.toml). The executable accepts one optional path. With no argument it reads `community_radio_config.toml` in the working directory. The supplied systemd unit uses `/etc/community-radio/station.toml` with working directory `/var/lib/community-radio`. Use absolute storage paths. A second invocation starts a controller, so never use it to validate a running instance.

The tables below show sample values. Required keys need explicit values. Unknown keys are rejected. Edit the existing tables instead of appending a second copy. Omit the entire optional native or idents table to disable that feature. Review [installation](installation.md) before starting a new instance.

## [irc]

| Key | Sample | Meaning |
| --- | --- | --- |
| `server` | `127.0.0.1:6667` | DarkIRC endpoint reachable by the service account. Match the network policy. |
| `nickname` | `melobot` | Choose a unique nickname of 1–32 ASCII letters, digits, underscores or hyphens. |
| `username` | `community-radio` | IRC username. Use one nonempty token. |
| `channel` | `#music` | Home channel for requests and queue queries. DRK RADIO uses its own channel. |
| `interaction_channels` | `[]` | Additional channels for listening instructions, status and voting. |

Quote channel names in TOML because an unquoted # begins a comment. Channels start with #, occupy 2–64 bytes and exclude commas, whitespace and control characters. The station rejects #dev and duplicate channels including the home channel, ignoring ASCII case. Use the configured spelling in IRC. Server, nickname and username cannot start with a colon or contain whitespace or controls.

## [storage]

| Key | Sample | Meaning |
| --- | --- | --- |
| `database` | `data/radio.sqlite3` | SQLite file. Its parent also holds the administration socket. |
| `cache_dir` | `cache` | Station-owned working files and cached audio. |
| `library_limit` | 1000 | Positive recording count used when pruning the library. |
| `cache_capacity_gib` | 20 | Positive integer budget in GiB. Allow extra disk space for SQLite, logs and backups. |

For the [admin tool](admin.md), use a single data root with the following layout. The sample relative paths place the cache outside the database directory. The admin tool would count a different directory or fail when asked for stats.

```toml
[storage]
database = "/var/lib/community-radio/radio.sqlite3"
cache_dir = "/var/lib/community-radio/cache"
library_limit = 1000
cache_capacity_gib = 20
```

Give each instance its own database directory and cache directory. The controller takes exclusive locks at startup. Keep them on storage that supports locking. A 1 GiB budget passes the positive-value check but cannot meet the 1.25 GiB preparation reserve. Use at least 2 GiB and provision space for the retained library too. Never repoint a live station to empty directories as a migration shortcut.

## [broadcast] and optional [native]

Use the [broadcast example](../contrib/broadcast.toml.example) for the two tables. Replace the placeholder hostnames with the actual Tor service hostname. Replace the existing broadcast table and add native only for a suitable build.

| Key | HTTP sample | Native example | Meaning |
| --- | --- | --- | --- |
| `bind` | `127.0.0.1:8000` | `127.0.0.1:19080` | Private loopback socket. Ports must be nonzero and different. |
| `listen_url` | Omitted | `tor://YOUR_HOST.onion:19080` | Optional public address advertised by the bot. Use the actual HTTP onion root for the browser and a valid native onion endpoint with an explicit port for the app. |
| `max_listeners` | 100 | 8 | Positive concurrent listener limit per transport. |
| `max_connections` | 128 | 16 | Total connection limit per transport. Must exceed its listener limit. |
| `station_name` | `Community Radio` | Omit | Optional broadcast key for native station identity. Defaults to Community Radio. Supply nonblank text of at most 256 bytes without control characters. |

Setting an advertised URL does not create a Tor service. The [Tor mapping](../contrib/tor/torrc.example) forwards public port 80 to local 8000 and public 19080 to local 19080. Change both the mapping and advertised addresses if you change ports. The native table requires P2P support. Use the documented station,p2p-tor build for this deployment.

## [requests]

| Key | Sample | Meaning |
| --- | --- | --- |
| `queue_capacity` | 100 | Active requests including the one playing. |
| `max_outstanding_per_user` | 5 | Pending, resolving, resolved and ready requests per nickname. Playback frees a user slot. |
| `prefetch_limit` | 50 | Preparation pauses when the ready count reaches this limit. |

All three values must be positive integers. Neither of the last two can exceed queue capacity. When shrinking a queue, adjust all three together. [Rate limits and voting](playback.md) are separate.

## [announcements]

| Key | Sample | Meaning |
| --- | --- | --- |
| `enabled` | false | Keep disabled unless the target channel wants periodic messages. |
| `channel` | `#random` | Must be joined when enabled. The default interaction list is empty. |
| `interval_seconds` | 14400 | 60–86400 inclusive, checked even when disabled. |
| `message` | See sample | Nonblank text when enabled. Use `{now_playing}` for current track information. |

The station schedules the first message after an interval. It sends nonblank lines individually. Validation budgets 300 characters of ASCII placeholder text per substitution. Keep lines short. Changing only enabled to true in the sample fails because #random is not joined.

## [media]

| Key | Sample | Meaning |
| --- | --- | --- |
| `certificate_bundle` | `/etc/ssl/cert.pem` | Absolute CA file path. Check readability under the station account. |
| `allowed_hosts` | Six names in the sample | Nonempty list of exact hostnames without schemes or paths. |

The sample contains www.youtube.com, youtube.com, youtu.be, soundcloud.com, www.soundcloud.com and on.soundcloud.com. Keep www.youtube.com for YouTube normalization and soundcloud.com for SoundCloud normalization. An added hostname does not guarantee extractor support. Review the [network policy](network.md) separately.

## Optional [idents]

```toml
[idents]
interval_seconds = 3600
files = ["/var/lib/community-radio/idents/station.ogg"]
```

For `files`, supply 1–16 distinct absolute paths ending in lowercase .ogg. Use nonempty regular files up to 8 MiB and 30 seconds each. The `interval_seconds` value defaults to 3600 seconds and accepts 60–86400 inclusive. Invalid configuration rejects startup. A clip that fails decoding is logged and skipped. With no usable clips the scheduler stays inactive. Idents play at track boundaries, so the interval is not a wall-clock guarantee. Unlike IRC announcements, these are audio heard by listeners.

Check the implementation in [config.rs](../src/config.rs), [idents.rs](../src/idents.rs) and [runtime.rs](../src/runtime.rs).
