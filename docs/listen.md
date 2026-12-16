# Listen and participate

## DarkIRC commands

Join the station’s home channel. DRK RADIO uses `#drk-radio`. Other stations choose their own channels and policies.

| Command | Purpose |
| --- | --- |
| `!help` | Show the station’s available commands. |
| `!listen` | Get the browser address and player options. |
| `!listen native` | Get the full native address for DarkFi. |
| `!now` | Check the current track. |
| `!request <url>` | Submit a supported media URL in the home channel. |
| `!queue` | Show upcoming community requests. |
| `!vote <track-id>` | Vote for a queued track using its displayed ID. |
| `!skip` | Request a skip under the station’s voting policy. |

A request can be acknowledged while the station is still resolving the media. Ask the bot for the latest endpoints if a saved address stops working.

## Choose a player

**Tor Browser.** Open the HTTP onion address from the bot, then start playback. The browser stream is available at /radio.ogg.

**DarkFi on Android.** Open Radio in a [radio-enabled build](build.md#android-player). With playback stopped, choose Stations, then Add. Paste the complete address below or use the address returned by your station. Enter a local name if desired, save, select the station and press Play.

```text
tor://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion:19080
```

The native player can receive titles and artists over the audio connection. A listener joining mid-track may hear buffered audio behind the live status page. Older stations may provide audio alone. Station announcements and tracks without an artist can leave the artist field empty.
