# Listening to a station

Community Radio supports native playback in DarkFi and HTTP audio streaming through Tor.

Ask the station bot for `!listen` in a supported DarkIRC channel. Use `!listen native` for the native address and `!now` for the current track.

## Android

Use a DarkFi application built with the optional Radio plugin. See the [Android build guide](android.md).

1. Open Radio.
2. Stop playback before changing stations.
3. Open Saved Stations and choose Add.
4. Enter the complete native station address, including the transport scheme and port.
5. Optionally enter a local station name.
6. Save the station and select it.
7. Press Play and allow time for the Tor connection and audio buffer.

A native station address uses this format.

```text
tor://hostname.onion:19080
```

Use the address supplied by your station operator. An HTTP onion address cannot be used as a native endpoint.

Saved stations are stored locally. Use Edit to change an entry and Copy to retrieve its address.

## Playback

The player provides playback controls, volume adjustment, mute, station selection and an audio-responsive visualizer.

Compatible stations publish station identity, track title, artist and playback timing over the native audio connection.

Metadata follows buffered playback. The station status page may display the next track before the listener hears it.

Older stations can provide audio without metadata. An artist field may be empty, including during station announcements.

## Background playback

On Android, an active playback session uses a foreground media service.

The media notification can display the station, track title and artist when available. Android may present these controls differently depending on the device and system version.

The notification and media session support muting, restoring audio and stopping playback.

Mute keeps the live stream connected. Restoring audio returns to the current broadcast. The player does not provide time-shifted playback.

The player responds to audio focus changes and can reduce or silence audio temporarily when another application requests focus.

Disconnecting an audio output such as wired headphones can stop playback.

Background and screen-off playback depend on network availability, Android power management and device behavior. Extended playback testing remains in progress.

## Tor Browser

Open the HTTP onion address advertised by the station and start playback.

The station provides the following endpoints.

| Path | Purpose |
| --- | --- |
| `/` | Browser player |
| `/radio.ogg` | Live Ogg audio |
| `/radio.m3u` | Playlist |
| `/status.json` | Current broadcast information |
| `/library.json` | Station library |

The audio endpoint accepts GET and HEAD requests.

## MPV

Ask the station bot for `!listen mpv` or use the Copy MPV command button on the station web page.

With a local Tor SOCKS proxy listening on 127.0.0.1:9050, replace the example hostname and run

```sh
curl -fsS --socks5-hostname 127.0.0.1:9050 \
    'http://hostname.onion/radio.ogg' |
    mpv --no-video --no-ytdl -
```

Curl connects through Tor and passes the audio stream to MPV. Install both curl and MPV before using this command.

Press Ctrl+C to stop listening.

## FFplay

With Tor and torsocks configured, replace the example hostname and run

```sh
torsocks ffplay -nodisp 'http://hostname.onion/radio.ogg'
```

## Check a new installation

- Join during a track and verify audible playback.
- Compare the displayed metadata with the audio across a track transition.
- Confirm that station announcements clear obsolete track metadata.
- Test volume, mute and stop.
- Check notification controls and background playback.
- Lock and unlock the screen during playback.
- Interrupt and restore connectivity and observe reconnection.
- Restart the application and verify saved stations.
- Switch between independent stations.

When reporting a problem, include the source revision, Android version, device model and approximate time of the event.

Remove credentials, private messages, private station information and unrelated personal data from logs before sharing.
