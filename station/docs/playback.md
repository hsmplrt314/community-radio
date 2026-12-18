# Requests, voting and automatic playback

## DarkIRC command reference

Use the station's home channel for the full workflow. Other configured interaction channels accept the commands marked Both. Unconfigured channels are ignored.

| Command | Where | Result |
| --- | --- | --- |
| `!help` | Both | Show available commands. |
| `!listen` | Both | Advertised listening options, with native fallback when only the native URL is set. |
| `!listen help` | Both | Player choices and source guidance. |
| `!listen browser` | Both | Tor Browser address if configured. |
| `!listen mpv` | Both | curl through Tor with remote hostname resolution piped into mpv. |
| `!listen ffplay` | Both | FFplay through torsocks. |
| `!listen vlc` | Both | Experimental status and alternatives. |
| `!listen native` | Both | Native address if configured. |
| `!now` | Both | Current playback information. |
| `!request <url>` | Home | Submit one public track URL. Acceptance starts processing. |
| `!queue` | Home | Up to ten pending community entries, or a preview of up to five Auto DJ tracks when available. |
| `!vote <id>` | Both | Prioritize an eligible request or cached recording. |
| `!skip` | Both | Vote to skip the current playback. |

For a row labelled `2. #42`, send `!vote 42`. The first number is the display position. Omit the #. IDs must be positive decimal numbers. The commands above use no trailing punctuation.

Allow at least two seconds between commands from the same nickname. The station also limits commands to 30 per minute across users and requests to ten per nickname in five minutes. Some excess commands are ignored. Unknown commands can still consume the command budget. The per-user outstanding limit is separate.

## What plays next?

Resubmitting the same normalized URL while it is queued or playing returns the existing ID. A new request normally passes through pending, resolving, resolved, ready and playing. Each stage can take time. The worker can reuse an existing cached recording. A failed download or invalid audio can prevent an accepted request from becoming ready.

The queue ranks votes first and then lower request IDs. Playback takes the highest-ranked **ready** request. A higher-ranked item still downloading can be overtaken. The next track can already be selected during a transition.

If nothing is ready, Auto DJ can fill the gap even while the queue contains requests. It favors voted cached recordings, then uses a persistent shuffle cycle. If no recording is available, submit a supported track to seed the library. An ident may play between tracks.

## Vote and skip rules

- Pending, resolving, resolved and ready requests accept queue votes. Voting for the playing track does not skip it.
- A played or skipped request can represent a cached recording. It accepts a library vote only while cached and without an active linked request. Several IDs can refer to one recording. Votes for that recording are shared.
- Duplicate votes for the same target from the same nickname do not stack across channels. The comparison folds ASCII case. Nicknames are not verified identities.
- Three distinct skip votes trigger a skip request. A single user cannot reach the threshold by repeating the command. A transition may already be underway when a vote arrives.

## Supported media

Use one public HTTPS URL on port 443, at most 512 bytes before and after normalization. Avoid credentials, IP literals, whitespace, tracking parameters and private links. Links posted to IRC are visible to the channel.

- YouTube accepts a watch URL with a single v parameter or a youtu.be link with an 11-character video ID. Use a single video rather than a playlist.
- SoundCloud accepts ordinary artist/track links and supported on.soundcloud.com share tokens. Private links and secret tokens are unsuitable.
- An allowed hostname is only the first check. Metadata, duration, download, encoding and probing must still succeed. The default maximum resolved duration is 7200 seconds.

The preparation limits are 1 GiB source and 256 MiB encoded audio. The download and encode timeouts are 600 seconds each, with 60 seconds for probing. The library can prune eligible recordings when over its entry limit or short of preparation space. A station with a small cache can run out of room before reaching its configured recording count. Inspect [library usage](admin.md) before changing limits.

## Follow a request

1. Send `!request` followed by one supported URL in the home channel and record the returned ID.
2. Wait a few seconds and send `!queue`. If a track seems to be missing, check whether the display is truncated or playback has already started.
3. Use `!now` and listen through a transition. Buffered clients can lag the web status page.
4. If the same ID stays unresolved, inspect the station journal on the host. Check allowed hosts, certificates, network rules and the media tools. The admin list shows cached recordings, so it cannot diagnose every pending request.

[Command parser](../src/commands.rs) · [Channel routing](../src/router.rs) · [Source policy](../src/source.rs) · [Voting](../src/database.rs) · [Library](../src/library.rs) · [Playback](../src/broadcast.rs)
