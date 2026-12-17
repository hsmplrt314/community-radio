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

Copy `plugin/radio-android.toml` to `darkfi/bin/app/radio-android.toml`. Merge the contents of `plugin/src/` into `darkfi/bin/app/src/`, preserving relative paths and existing files. Include the entire Radio font directory, activity fragment, build helper, Android service, native bridge, text layout, player and station UI. The build helper runs through sh.

Open [integration.diff](../plugin/integration.diff) in a text editor. Apply each hunk manually in the indicated file under `darkfi/bin/app/`. Use context lines to locate changes. Remove the lines marked with a minus and insert those marked with a plus, omitting the markers. Keep tabs in Makefile recipes. The diff covers these shared files.

- Cargo.toml and Cargo.lock
- Makefile
- src/android/mod.rs
- src/app/mod.rs and src/app/schema/mod.rs
- src/plugin/mod.rs
- src/sfx.rs
- src/text/mod.rs and src/ui/text.rs

Keep the original MainActivity.java, ForegroundService.java and quad.toml. The Radio build stages its own Android configuration.

## Verify the source

Before building, run this from the parent directory. It compares every distributed file and shared integration path with the pinned implementation, including new files outside the Git index.

```sh
(
    set -eu
    radio=$(awk '$1=="radio" {print $2}' community-radio/REVISIONS.txt)
    git -C darkfi cat-file -e "$radio^{commit}"
    git -C darkfi diff --exit-code "$radio" -- bin/app/Cargo.toml bin/app/Cargo.lock bin/app/Makefile bin/app/src/android/mod.rs bin/app/src/app/mod.rs bin/app/src/app/schema/mod.rs bin/app/src/plugin/mod.rs bin/app/src/sfx.rs bin/app/src/text/mod.rs bin/app/src/ui/text.rs
    git -C darkfi ls-tree -r --name-only "$radio" -- bin/community-radio bin/app/src/plugin/radio bin/app/src/plugin/radio.rs bin/app/src/app/schema/radio bin/app/src/app/schema/radio.rs bin/app/src/text/radio.rs bin/app/radio-android.toml |
    while IFS= read -r f; do
        test "$(git -C darkfi rev-parse "$radio:$f")" = "$(git hash-object "darkfi/$f")" || exit 1
    done
    test -x darkfi/bin/community-radio/contrib/landlock/community-radio-landlock
    echo "Radio source comparison passed"
)
```

Continue to the [Android build](build.md#android-player). Test station editing, metadata, screen-off playback and notification controls.
