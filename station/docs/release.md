# Source release checklist

Community Radio publishes source, configuration examples and documentation. Builders compile their own station or Android app. A project APK, binary package and project Android signing key are outside this release process.

## Prepare the source

1. Review the full commit range for the release, including authorship, bundled artwork and media provenance. Check for local paths, credentials, private logs, database files, signing material and onion secrets.
2. Record the full Git commit ID. Verify that the source ref is available to readers before advertising a clone command. If using a tag, confirm it resolves to that commit.
3. Keep the DarkFi integration in the full repository. A separate operator-facing repository can link to the pinned revision and its guides. Preserve the relative Cargo dependency paths. Do not maintain a second edited copy of the Rust sources.
4. If offering a source archive, generate it from the reviewed Git tree and provide its checksum. Confirm the extracted source contains the dependencies referenced by path. Document external downloads and build tools.

### Upstream integration and release identity

The official DarkFi repository is https://git.dark.fi/darkrenaissance/darkfi.

Maintain the complete integration on the community-radio-review branch. Record the upstream base revision and the corresponding integration commit in the public Community Radio distribution.

When publishing a source revision, retain an immutable Git reference to that revision so users can reproduce an earlier documented build.

Refresh the distributed station sources, plugin-owned files, shared integration diff and revision record together. Documentation must identify the same implementation in both repositories.

## Validate the committed tree

Use an independent clean checkout. Keep local test edits and working-tree data out of the release evidence. Record the toolchain, target, feature selection, passing tests, skipped fixtures and known failures.

- Follow the [station build](../README.md) and check the default station build separately.
- From bin/community-radio run make fmt, make clippy and make test. Review any formatting changes. Record whether RADIO_P2P_FIXTURE was available.
- Verify the listener-only library from bin/community-radio with the command below.
- Follow the [Android build](android.md) with Radio enabled. Check the standard app build separately. Record any app-wide test or lint failures independently from radio-specific results.

```sh
RUSTFLAGS="" cargo check --locked --release --no-default-features --features p2p-tor --lib
```

## Android plugin acceptance

Verify both Android build configurations from bin/app.

```sh
make android
```

The standard build should retain the existing application features without registering RadioService or adding Radio-specific Android permissions.

```sh
make android RADIO=1
```

The Radio-enabled build should retain the standard release features and register the optional Radio components.

Verify the following before publishing an updated source distribution.

- The original MainActivity.java, ForegroundService.java and quad.toml remain unchanged.
- The Radio build includes RadioService, the activity bridge and the native command and metadata interfaces.
- The generated manifest declares a private media playback service.
- The application retains its existing package identity.
- The Radio font and its accompanying distribution file are present.
- Opening Radio, adding a station and editing an entry work without crashes.
- Playback starts and stops correctly.
- Track metadata follows audible playback.
- Background playback and notification controls work on the tested device.
- Audio focus changes and output disconnection are handled.
- Playback recovery is tested after a temporary network interruption.
- The application remains usable when Radio is disabled.

Record device-specific limitations and distinguish simulated packaging checks from actual APK and device verification.

## Station reliability

Verify that the station handles temporary database contention and retains bounded retry behavior.

Check interrupted request recovery during a controlled restart. Confirm that queued requests, cached recordings and the library remain available.

Verify that HEAD requests to /radio.ogg return audio response headers without creating a streaming subscription.

Test the MPV command advertised by DarkIRC and the web player through a working Tor proxy.

Monitor the service watchdog, process restarts, database errors, listener rejections and slow listener drops during extended operation.

## Source distribution synchronization

The integrated DarkFi repository is the source of implementation changes.

The separate Community Radio distribution contains the station sources, plugin-owned files, shared integration diff and exact source revisions.

Refresh these components together from the reviewed commit. Verify that a clean integration reproduces the intended station and application files.

Exclude compiled executables, APKs, signing keys, station databases, cached recordings, private configuration and onion service secrets.

## Independent station acceptance

- Review the [helper and runtime requirements](runtime.md) and [network policy](network.md). Confirm helper provenance and platform support. Verify the actual restrictions under the dedicated service account, including startup failure with a missing helper or network policy.
- Use a separate machine, unique IRC identity, station directory, cache and onion identity. Verify browser and native listening, a track transition, an ident, reconnect and restart recovery.
- Add the independent endpoint in the same client, switch back to the original station and confirm both saved entries survive restart.
- Check that a builder can repeat a locally signed update without losing saved stations. Keep all private signing material on the builder's machine.

Record outstanding limitations in the release notes. A successful production deployment and syntax checks alone do not establish independent reproducibility.
