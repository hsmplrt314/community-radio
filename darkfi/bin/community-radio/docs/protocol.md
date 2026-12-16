# Native radio metadata

This overview describes the implementation introduced in station commit 71048242c. The Rust message and serialization definitions in src/p2p are authoritative.

## Session

The ordinary subscription action remains audio-only. A metadata listener requests SUBSCRIPTION_START_METADATA (3) with a nonce. On a matching rejection for an invalid action, the client retries the ordinary start action. The station sends changed metadata before the corresponding audio frame for opted-in listeners. No extra HTTP request is needed.

## Message

The radiometadata message carries the following fields in declaration order.

| Field | Encoding | Meaning |
| --- | --- | --- |
| stream_id | u32 | Current stream serial |
| position | u64 | Audio frame position |
| duration | u64 | Duration in seconds |
| elapsed | u64 | Elapsed seconds at the update |
| mode | u8 | 0 standby, 1 community, 2 Auto DJ, 3 ident |
| station, title, artist | Three length-prefixed UTF-8 strings | Each has a u16 byte length and at most 256 bytes |

Maximum serialized size is 803 bytes. Text rejects control characters and invalid UTF-8. The station field must be nonempty and elapsed cannot exceed duration. Artist may be empty.

## Timeline

One second corresponds to 48,000 audio frames. The station retains up to 4,096 metadata records. For the matching stream it selects the latest record at or before the frame's previous granule. The listener uses its first audio frame's previous granule as the origin and accounts for skipped time on a late join. The native receiver queue holds 64 updates and the app timeline bounds pending updates at 128.

## Interoperability checks

Exercise a legacy audio client, an older station, a mid-track join, a crossfade, a spoken ident and a disconnected client. Check that a new stream clears stale information. Keep these checks distinct from serialization tests and HTTP status checks.
