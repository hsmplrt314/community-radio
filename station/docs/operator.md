# Operator guide

[New installation](installation.md) · [Configuration](configuration.md) · [Library administration](admin.md) · [Requests and Auto DJ](playback.md) · [Health and recovery](maintenance.md)

## Prepare a separate host

Use a dedicated unprivileged account and a host with a working DarkIRC endpoint. Give each independent operator a distinct IRC username, nickname, channel, data directory and onion identity. On a shared host, allocate separate ports and service units as well. Give each instance a separate database directory and cache directory.

The reference environment is Arch Linux on x86-64. Check equivalent paths on other systems before deploying. This guide covers preparation and acceptance. Independent installation is pending verification.

| Requirement | Expected location or role |
| --- | --- |
| Station and admin binaries | /usr/local/bin/community-radio and /usr/local/bin/community-radio-admin |
| Media tools | /usr/bin/yt-dlp, /usr/bin/ffmpeg, /usr/bin/ffprobe and /usr/bin/curl |
| Process isolation | /usr/bin/bwrap with working namespaces and the expected /usr filesystem layout |
| Network helper | /usr/local/bin/community-radio-landlock and its Python interpreter |
| Certificates and DNS | Readable CA bundle and /etc/resolv.conf |
| Storage | SQLite support and private writable storage for data, cache and optional idents |
| Service environment | systemd, nftables and the site network policy |
| Tor | A Tor daemon for the onion service and a native-enabled binary for the native endpoint |

Check dynamic library requirements on the target host. Keep the helper owned by root and executable by the service account. Verify its contents, interpreter, kernel support and failure behavior before enabling media requests. Online jobs share the host network inside Bubblewrap and invoke the helper. Offline decoding uses a separate network namespace. The source host allowlist alone does not enforce network isolation.

## Configure the station

Begin with a private copy of [community_radio_config.toml](../community_radio_config.toml) from the checkout. Keep the example unchanged. The service example expects the following layout.

| Item | Owner | Mode |
| --- | --- | --- |
| /etc/community-radio | root:community-radio | 0750 |
| /etc/community-radio/station.toml | root:community-radio | 0640 |
| /var/lib/community-radio | community-radio:community-radio | 0700 |
| Station executables and reviewed helper | root:root | 0755 |

Edit the existing tables. Replace sample identities before connecting. Use an IRC server reachable by the service account. Keep promotions disabled until the target channel is joined and has agreed to them.

For the admin utility, keep radio.sqlite3 and cache directly under the same directory. Set the following storage keys while retaining the other limits.

```toml
[storage]
database = "/var/lib/community-radio/radio.sqlite3"
cache_dir = "/var/lib/community-radio/cache"
library_limit = 1000
cache_capacity_gib = 20
```

For a native station use [the two transport tables](../contrib/broadcast.toml.example). Replace the existing broadcast table and enable exactly one native table. Replace both example hosts with your onion hostname. Keep both binds on loopback. See the [Tor mapping](../contrib/tor/torrc.example) and [Tor setup guide](https://community.torproject.org/onion-services/setup/). Share only the public hostname. Keep the service directory private.

Use absolute paths for optional local Ogg idents. The ident interval and IRC announcement interval are independent. Omit the idents table until audio is available. A due ident waits for a playback boundary.

## Before starting

Review [the service template](../contrib/systemd/community-radio.service) alongside the host network unit. The example expects community-radio-network.service to provide the inet community_radio table and radio_egress chain. A chain lookup only confirms existence. Check the rules against the actual service UID, resolver and local IRC endpoint. Verify that private destinations remain blocked for media workers and that required DNS and public HTTPS work. Leave the service stopped if those controls are missing.

The daemon takes a single optional positional TOML path. With no argument it reads community_radio_config.toml from the working directory. Launching the daemon starts a real station. Use a TOML parser for syntax checks and a separate instance for runtime acceptance.

## Acceptance

On the new host only, after installation and policy review, start the network unit and the station through systemd. Inspect

```sh
systemctl show community-radio.service -p ActiveState -p MainPID -p NRestarts -p WatchdogTimestamp
journalctl -u community-radio.service -n 40 --no-pager
curl -fsS http://127.0.0.1:8000/status.json
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio stats
```

Run the admin utility as the station account. Allow a first request to populate a fresh library. Verify both loopback sockets, DarkIRC joins, advancing playback, audible browser audio and a separate native listener. Recheck the watchdog after more than 30 seconds. Run the [listener checks](listener.md) from another device.

## Recovery

Follow the [maintenance checklist](maintenance.md) before changing an existing installation.

Preserve a matching executable and configuration before upgrading. Take a consistent SQLite backup and verify restoration before migrations. Keep the cache, idents and onion identity with the station during migration. Stop the old controller before activating a replacement. Roll back the binary and configuration together if compatible with the current database. Verify the running hash, logs and actual audio afterward. Never overwrite newer database state without a separate recovery decision.
