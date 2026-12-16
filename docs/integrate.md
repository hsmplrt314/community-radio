# Integrate Community Radio manually

Use a fresh directory. Clone the two repositories side by side. The first revision in [REVISIONS.txt](../REVISIONS.txt) identifies the DarkFi base before radio changes. The second identifies the complete implementation.

```sh
(
    set -e
    git clone https://github.com/hsmplrt314/community-radio.git community-radio
    git clone --single-branch --branch community-radio https://codeberg.org/shayan13g/darkfi.git darkfi
    base=$(awk '$1=="base" {print $2}' community-radio/REVISIONS.txt)
    git -C darkfi switch -c integrate-radio "$base"
)
```

Stop if any command fails. Keep both repositories in this parent directory. If you used the integrated build instructions, skip these edits because the radio files are already present.

## Station

Copy the entire community-radio/station directory, including hidden files, into darkfi/bin/ and name the copy community-radio. The resulting manifest must be darkfi/bin/community-radio/Cargo.toml. Preserve executable permissions. If the destination exists, check your base before copying.

For a station alone, continue to the [station build](build.md#station). For the player, keep the station sources in place for any local dependencies. Running a station is optional.

## Player and interface

Copy the following new paths from community-radio/plugin/ into darkfi/bin/app/ with the same relative names. Preserve the existing src directories and their other contents.

- src/plugin/radio.rs
- src/plugin/radio/ including metadata.rs, stations.rs and visualizer.rs
- src/app/schema/radio.rs
- src/app/schema/radio/ including stations.rs

Open [integration.diff](../plugin/integration.diff) in a text editor. Each diff header gives the exact destination relative to darkfi/. Each @@ header gives the line range in the base and the integrated version. Use the unchanged context to locate each edit. Remove lines prefixed with a minus and insert lines prefixed with a plus, omitting the marker. Skip the file headers. Review all six files inside bin/app/.

| File | Integration change to review |
| --- | --- |
| Cargo.toml | Plugin feature and dependencies |
| Cargo.lock | Matching dependency records |
| src/plugin/mod.rs | Plugin registration |
| src/app/mod.rs | App integration |
| src/app/schema/mod.rs | Radio screen integration |
| src/sfx.rs | Android audio initialization |

## Verify the source

From the parent directory, compare the files against the integrated revision. This reads the working files, including newly copied files, without staging them. An empty diff and the final confirmation indicate a match. On a different base review conflicts manually.

```sh
(
    set -e
    radio=$(awk '$1=="radio" {print $2}' community-radio/REVISIONS.txt)
    git -C darkfi diff --exit-code "$radio" -- bin/app/Cargo.toml bin/app/Cargo.lock bin/app/src/app/mod.rs bin/app/src/app/schema/mod.rs bin/app/src/plugin/mod.rs bin/app/src/sfx.rs
    for f in src/plugin/radio.rs src/plugin/radio/metadata.rs src/plugin/radio/stations.rs src/plugin/radio/visualizer.rs src/app/schema/radio.rs src/app/schema/radio/stations.rs
    do
        git -C darkfi show "$radio:bin/app/$f" | cmp - "darkfi/bin/app/$f"
    done
    diff -qr community-radio/station darkfi/bin/community-radio
    echo "Radio source comparison passed"
)
```

Continue to the [Android build](build.md#android-player). After installation check station editing, native playback, track updates and audio after reopening the player.
