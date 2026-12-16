# Listening to a station

Ask the station bot for `!listen` in a supported DarkIRC channel. Use `!listen native` for the native address and `!now` for the current track.

## Android

1. Open Radio in a DarkFi build with Community Radio enabled.
2. Stop playback before changing stations. Open Stations and choose Add.
3. Paste the complete native address, including the tor scheme and port. Use a local name if you want to override the advertised name.
4. Save the station, select it and press Play. Allow time for the Tor connection and audio buffer.
5. Use Copy to retrieve the full address. Check Edit and Cancel before changing an existing station.

A browser onion URL and a native listening address serve different clients. An older station can stream audio without sending titles. An artist field may also be empty. The displayed title follows buffered playback, so the station status page may move to the next song first.

## Browser

Open the advertised HTTP onion address in Tor Browser and start audio. The station serves the stream at /radio.ogg and the current status at /status.json.

## Check a new installation

Join during a song. Compare the title and artist with what you hear across a transition. Verify an ident clears the previous song, the next track restores its title, and a reconnect resumes audible audio. Confirm mute and volume work. Restart the app, confirm your saved stations remain, then switch back to the original station. Screen-off playback still needs work.

When reporting problems, include the build revision and approximate time. Remove private messages, credentials and personal details from logs.
