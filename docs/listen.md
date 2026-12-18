# Listen and participate

## DarkIRC commands

Join the station’s home channel. DRK RADIO uses `#drk-radio`. Other stations choose their own channels and policies.

| Command | Purpose |
| --- | --- |
| `!help` | Show the station’s available commands. |
| `!listen` | Get the browser address and player options. |
| `!listen help` | List supported listening options. |
| `!listen browser` | Get the Tor Browser address. |
| `!listen ffplay` | Get the FFplay command for use with torsocks. |
| `!listen vlc` | Check experimental VLC support and suggested alternatives. |
| `!listen mpv` | Get the curl and MPV command for a local Tor proxy. |
| `!listen native` | Get the full native address for DarkFi. |
| `!now` | Check the current track. |
| `!request <url>` | Submit a supported media URL in the home channel. |
| `!queue` | Show upcoming community requests. |
| `!vote <track-id>` | Vote for a queued track using its displayed ID. |
| `!skip` | Request a skip under the station’s voting policy. |

A request can be acknowledged while the station is still resolving the media. Ask the bot for the latest endpoints if a saved address stops working.

Use the home channel for both !request and !queue. Configured interaction channels also accept votes, skips and listening commands. For a displayed #42, send `!vote 42`. Three distinct skip votes are required. Wait at least two seconds between commands. See [channel rules and Auto DJ](../station/docs/playback.md).

## Choose a player

**Tor Browser.** Open the HTTP onion address from the bot, then start playback. The browser stream is available at /radio.ogg.

**MPV.** With Tor listening at 127.0.0.1:9050, run the command from `!listen mpv` after checking the address. The [listener guide](../station/docs/listener.md) includes examples for MPV and FFplay.

**DarkFi on Android.** Open Radio in a [radio-enabled build](build.md#android-player). With playback stopped, choose Saved Stations, then Add. Paste the complete address below or use the address returned by your station. Enter a local name if desired, save, select the station and press Play.

```text
tor://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion:19080
```

The Android media notification provides track information and playback controls. Mute keeps the live connection open. Restoring sound returns to the current broadcast. Stop ends playback. Background playback requires a working network connection.

The native player can receive titles and artists over the audio connection. A listener joining mid-track may hear buffered audio behind the live status page. Older stations may provide audio alone. Station announcements and tracks without an artist can leave the artist field empty.

## Android controls and saved stations

The player is selected when building DarkFi. You cannot load it into a running APK. For an existing installation review [signing and updates](../station/docs/android.md) before replacing it. In the integrated checkout, `make android RADIO=1` in bin/app adds Radio to the standard release features. Plain `make android` leaves Radio disabled.

Tap a saved entry to select it or hold to edit it. Use the full native address with its port and no HTTP path, credentials, query or fragment. The directory supports up to 128 stations. Names are optional and limited to 256 bytes. Adding the same normalized endpoint again selects the existing entry.

During playback, the Android media session maps Pause to mute and Play to unmute. The broadcast continues while muted. Stop releases playback. A disconnected audio route or permanent loss of audio focus can stop playback. Reopen Radio and press Play when ready. A network interruption can trigger reconnection. To report a problem, include the device model, Android version, approximate time, whether audio stopped or went silent and whether the notification remained.

Screen-off playback was observed on a Samsung SM-N770F running Android 13. Other devices and power policies need separate testing. A listed media session alone cannot confirm audible playback.
