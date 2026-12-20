# Troubleshooting

## The onion page will not open

Open the HTTP address in Tor Browser. Ask the station for `!listen` on DarkIRC to check the current hostname. The Android player expects the `tor://` address from `!listen native`.

## MPV cannot connect

Check the local Tor SOCKS port. Use `!listen mpv` for the current curl command. Replace 9050 if your proxy uses another port. A successful HEAD response checks the headers only. Play the stream to test audio.

## The checkout changed or verification failed

Check REVISIONS.txt, Git diff settings and the path printed by the helper. The verifier compares the GitHub files with the integrated Codeberg revision. Local edits, line-ending conversions and a mismatched pin can fail verification. Preserve local work. For a separate clean build, use a new cache in the same shell.

```sh
export XDG_CACHE_HOME="$(mktemp -d)"
./scripts/prepare.sh
```

Continue with the desired build in that shell. This changes the cache location for other tools in the same shell too. Keep the directory while you need the build outputs.

## Android cannot find the apk image

Follow the [Android build requirements](build.md#android-player). The build expects a Podman image named `apk`, created using the Dockerfile in the integrated DarkFi checkout. When using the optional build helpers, prepare the source first and use the Dockerfile inside the prepared checkout.

## Android rejects an update

Check the installed package and signing identity against the [Android guide](../station/docs/android.md). A fresh debug key may differ from your earlier key. Uninstalling can erase local data.

## Playback drops or metadata is missing

Compare the browser stream with the native connection and note when the interruption occurred. Check for a station restart, connectivity change or audio focus interruption. Older stations may supply only audio. For operators, inspect service logs for database contention and worker exits. Keep one controller per database.

For help, include the source revision, device and exact failing command. [Redact sensitive details](../SECURITY.md).
