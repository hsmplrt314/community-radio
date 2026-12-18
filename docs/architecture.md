# How a station works

Each operator controls a station identity, library, request queue and onion service. Listeners can switch stations without running a server.

```mermaid
flowchart TD
    C["DarkIRC community"] -->|Requests and votes| B["Station bot"]
    B --> Q["Request queue"]
    Q --> W["Media workers"]
    W --> L["Local library and cache"]
    L --> A["Auto DJ"]
    A --> P["Playback and broadcast"]
    Q -->|Ready requests| P
    L -->|Audio| P
    P --> H["HTTP stream"]
    P --> N["Native audio and metadata"]
    H --> T["Station onion service"]
    N --> T
    T -->|HTTP Ogg| M["Tor Browser or MPV"]
    T -->|Native protocol| D["DarkFi Radio plugin"]
```

The bot receives commands. Media workers resolve and prepare supported requests under the operator's media policy. Votes affect queue selection. Auto DJ supplies tracks when no community request is ready.

The browser and MPV use the HTTP stream at `/radio.ogg`. The web player reads station status separately. Native clients receive synchronized metadata when supported by the station. A listener's buffered playback can trail the status page.

The plugin runs inside DarkFi. Android builds with Radio enabled stage a private media service and activity bridge. Mute leaves the live connection open. Stop ends playback.

See the [native protocol](../station/docs/protocol.md), [network policy](../station/docs/network.md) and [operator guide](operate.md).

## What runs where

The operator starts the Rust station as a separate process. The station uses DarkFi source dependencies at build time. No Android app is required on the host. The admin executable reads the local SQLite database and asks the broadcaster for confirmed cache removals through a private Unix socket.

The optional player compiles into the DarkFi app under `enable-plugin-radio`. It uses the station crate for native transport without starting the station daemon. The [integration diff](../plugin/integration.diff) covers ten shared paths for dependency selection, registration, lifecycle, Android packaging, audio and text. The Android helper stages Java and manifest inputs for the Radio build. The standard build omits the Radio service.

[Manual integration](integrate.md) · [Station configuration](../station/docs/configuration.md) · [Administration](../station/docs/admin.md) · [Listener controls](listen.md)
