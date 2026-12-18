# Check, back up and recover a station

## Routine checks

These examples assume the supplied systemd layout and loopback ports. Adapt them to the instance. Keep journal output and library contents private.

```sh
systemctl show community-radio.service -p ActiveState -p SubState -p MainPID -p NRestarts -p WatchdogTimestamp -p Result
sudo journalctl -u community-radio.service --since "30 minutes ago" --no-pager -p warning
ss -ltn
curl -fsS --max-time 10 http://127.0.0.1:8000/status.json
curl -fsSI --max-time 10 http://127.0.0.1:8000/radio.ogg
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio stats
```

Repeat the systemctl check after 40 seconds. Look for an advancing watchdog, stable PID and no increase in restarts. The example watchdog interval is 30 seconds. Review the full journal if a check fails. A listening socket or a successful HEAD request cannot confirm audible audio. Use a second device to listen through a transition.

## HTTP and native checks

| Request | Expected behavior |
| --- | --- |
| GET / | Browser player. Start playback manually. |
| GET /status.json | Current broadcast status. A buffered listener may be behind. |
| GET /library.json?q=artist&offset=0 | Library search. URL-encode the query. Pages contain up to 50 results. Advance offset by 50 while has_more is true. |
| GET /radio.m3u | Playlist for compatible players. |
| GET /radio.ogg | Continuous audio. Stop the player when the test is complete. |
| HEAD /radio.ogg | Audio headers without consuming an audio stream. A full listener allocation can return 503. |
| HEAD on other routes | 405. Use GET for the status page and library. |

The search endpoint rejects malformed offsets and queries over 256 bytes with 400. For a local test use

```sh
curl -fsS --max-time 10 -G --data-urlencode 'q=example artist' --data-urlencode 'offset=0' http://127.0.0.1:8000/library.json
```

For Tor, use the [listener guide](listener.md) with the actual published address. Check both transports separately. A working browser stream does not prove the native port mapping. Ask for `!listen native`, add that endpoint in a Radio-enabled app and confirm station identity and a track change. The native port does not speak HTTP.

## Diagnose before restarting

| Observation | Next check |
| --- | --- |
| Service fails before startup | Check the network unit, loaded chain, helper executable, readable configuration and the journal. Validate TOML keys and loopback binds. |
| Database or cache directory already locked | Look for an existing controller, duplicate unit or shared path. Stop only an identified conflicting instance under operator control. Deleting a socket does not release a directory lock. |
| SQLite reports database is locked | This differs from startup directory exclusion. Check for other writers and long transactions. Busy retries are bounded. Inspect worker errors and restart counts before intervening. |
| Standby with no audio | Check the home channel queue and [admin stats](admin.md). Seed a fresh station. If requests stall, check free disk, cache budget, sandbox, CA file and source policy. |
| Headers succeed but mpv fails | Try actual playback through the curl pipeline returned by !listen mpv. Confirm Tor SOCKS and the advertised hostname. |
| Library and files disagree | Inspect the request and related IDs. Keep a consistent backup. Do not delete files or run a second controller to force reconciliation. |
| Removal timed out | See [admin troubleshooting](admin.md). Inspect again before retrying. |
| App reconnects repeatedly | Check station uptime, both port mappings and network changes. Compare another listener and check the Android media session. |

Startup reconciles missing cached audio and abandoned preparation files associated with resolved requests. This is targeted recovery. It does not authorize arbitrary cleanup of the data directory. Cache invalidation can send dependent ready requests back for preparation. Administrative removal instead refuses active recordings.

## Planned backup and upgrade

Schedule a maintenance window. A stopped-station backup interrupts listeners. A matching cache and database matter because cached recordings can serve several requests.

1. Record the source revision, build features, paths and checksums of the running and installed executables. Keep the matching admin tool, helper, configuration, units and network policy. Protect the backup from other users.
2. Stop the station using `sudo systemctl stop community-radio.service`. Verify it is inactive and no second controller or admin job is writing. Keep the station stopped during the copy.
3. Snapshot the complete data directory, including SQLite sidecars and cache, with ownership and modes preserved. Include external cache or ident paths if configured. A copied administration socket is not usable. Preserve Tor identity separately using the host's private Tor backup procedure. Never publish keys, backups or private configuration.
4. Verify backup hashes and restore to a separate, private test directory. With sqlite3 installed, run `sqlite3 -readonly /path/to/restored/radio.sqlite3 'PRAGMA quick_check;'` on the restored copy. Expect ok. Verify representative cache files and admin counts. A SQLite check does not validate audio.
5. Test upgrades on isolated copies with separate paths, ports and test identities. Never bring up a second copy of the live onion identity or bot. If a schema change is involved, establish a compatible rollback path before proceeding.
6. Deploy the reviewed pair of executables and compatible configuration, then start the station. Check the watchdog, logs, library and live audio again. Verify station data before ending the maintenance window.

For rollback, stop the failing service, preserve the failure state and restore compatible binaries and configuration. If data has changed, determine whether a restore is needed before replacing any database. Restoring an earlier snapshot loses later requests and votes. A binary rollback alone does not reverse a migration.
