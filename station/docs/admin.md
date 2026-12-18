# Manage the station library

Use the local terminal on the station host. The station ships a command-line tool called `community-radio-admin`. The five commands below are local operator commands. Sending them to DarkIRC has no effect on the library.

## Start here

[Build both executables](installation.md) and follow the [operator setup](operator.md). The build helper prints the executable paths. Installation is a separate step. These examples assume the service account and installation paths in the deployment guide. Substitute your own values for another instance.

Run the binary without arguments to print usage. No station data is needed for this step.

```sh
/usr/local/bin/community-radio-admin
```

The syntax is `community-radio-admin <data-directory> <command> [argument]`. The directory comes first. The utility constructs its paths directly and does not read station.toml.

| Path under the data directory | Used by |
| --- | --- |
| `radio.sqlite3` | All five commands open the existing database read-only. |
| `cache/` | `stats` counts regular files directly in this directory. |
| `admin.sock` | The running broadcaster accepts confirmed removal requests here. |

For a new installation, put these two keys in the existing `[storage]` section and retain the other settings.

```toml
database = "/var/lib/community-radio/radio.sqlite3"
cache_dir = "/var/lib/community-radio/cache"
```

The sample configuration uses `data/radio.sqlite3` and `cache` relative to the working directory. With that layout, passing `data` finds the database but `stats` looks for `data/cache`. It can fail or count the wrong files. Check the actual configured paths before relying on the size. Changing an existing station’s configuration does not migrate its data.

## List, search and inspect

Run this block in Bash or Zsh. The function creates a shortcut for the current shell only. It uses the station account for database and socket access.

```sh
radio-admin() {
    sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio "$@"
}

radio-admin stats
radio-admin list
radio-admin search "Pink Floyd"
```

| Command | What it does |
| --- | --- |
| `radio-admin stats` | Reports known recordings, cached recordings, total requests, bytes and GiB. File totals include regular temporary files. |
| `radio-admin list` | Shows one row per cached recording with a resolved request. The newest resolved request ID represents the recording. |
| `radio-admin search "two words"` | Filters that list by a substring of the title or artist. Quote multiword searches. Artist matches can appear even though the list prints only the title. |
| `radio-admin inspect 42` | Shows the request, recording, cache reference, provider, source ID, title, artist, duration and all associated requests with their statuses. |
| `radio-admin remove 42` | Shows the same details and asks for confirmation before requesting eviction from the running station. |

The four read commands can work with the station stopped if the service account can read the database and any required SQLite files. Only removal needs the live socket.

### Which number should I use?

An example list row might look like this.

```text
REQUEST  CACHE    SECONDS  TITLE
42       17       240      Example track
```

Use **42** from **REQUEST** for both inspect and remove. The cache ID 17 identifies the audio file. Using 17 as a request ID could select a different recording.

```sh
radio-admin inspect 42
```

Replace 42 with a real request ID. Check the provider, source ID and associated requests. Several requests can share one recording. A cache value of `Some(17)` means the database references cache entry 17. `None` means there is no current cache reference.

## Remove one cached recording

This operation removes the shared cached audio and clears the recording’s votes. Historical requests remain. A listener can request the same recording again. Eviction does not ban a source or skip the current track.

Run this only for the request you inspected.

```sh
radio-admin remove 42
```

Without the shortcut, the equivalent command is

```sh
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio remove 42
```

Use one form only. Review the printed details before answering `Remove cached recording for request #42? [y/N]`. Only a single `y` or `Y` confirms. Enter cancels. Cancellation also exits successfully, so check the message.

After a confirmed removal, look for `Recording removed from cache`. Check the same request again.

```sh
radio-admin inspect 42
radio-admin list
```

Expect `Cache: None` and no cached row for that recording unless it has already been cached again.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Command not found | The shortcut lasts for one shell. Try the full executable path or locate the admin binary in the build output. |
| Cannot open database | Check the directory, fixed filename and station account. Passing the SQLite file itself as the directory is incorrect. |
| Only stats fails | Verify the cache location and permissions. |
| Recording not found | Use a request ID linked to a recording. Search the cached library again. |
| Recording is active, missing or not cached | Inspect all associated requests. Any request for this recording in `resolved`, `ready` or `playing` blocks eviction. Let active work finish. |
| Socket missing, connection refused or permission denied | Check the running broadcaster, instance directory and service account. The socket has mode 0600. Keep it private. |
| Administration queue busy | Wait, inspect the recording again and retry only if still needed. |
| Timeout, unknown outcome or eviction failure | Inspect again and check the station journal before retrying. Never assume a timeout cancelled the operation. |

For systemd installations, check locally with

```sh
systemctl status community-radio.service --no-pager
sudo journalctl -u community-radio.service -n 40 --no-pager
```

Keep logs, database files, private station configuration and the socket private. Avoid deleting cache files or editing SQLite by hand.

[Command parser](../src/bin/community-radio-admin.rs) · [Socket protocol](../src/admin.rs) · [Broadcast handling](../src/broadcast.rs) · [Eviction rules](../src/database.rs)
