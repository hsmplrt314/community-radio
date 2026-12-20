# Integrate Community Radio manually

Community Radio is an optional source integration for the functional DarkFi alpha application.

The official upstream repository provides the application and network infrastructure. The Community Radio contribution adds the station, player, Android integration, tests and documentation.

## 1. Obtain the release information

Clone the Community Radio distribution:

```sh
git clone https://github.com/hsmplrt314/community-radio.git
```

The [revision record](../REVISIONS.txt) contains:

- `base` — the validated upstream DarkFi revision.
- `radio` — the complete Community Radio contribution.

From the parent directory, read the revision values:

```sh
base=$(awk '$1=="base" {print $2}' community-radio/REVISIONS.txt)
radio=$(awk '$1=="radio" {print $2}' community-radio/REVISIONS.txt)
```

## 2. Prepare DarkFi

For a new checkout:

```sh
git clone https://git.dark.fi/darkrenaissance/darkfi darkfi
```

Users with an existing DarkFi checkout can use their current repository instead.

Enter the DarkFi checkout and ensure the working tree is clean:

```sh
cd darkfi
git status --short
git fetch https://git.dark.fi/darkrenaissance/darkfi master
```

For the validated upstream revision:

```sh
git switch -c community-radio-local "$base"
```

Alternatively, to integrate into the latest fetched upstream master:

```sh
git switch -c community-radio-local FETCH_HEAD
```

Choose one of these two starting points.

Compatibility with newer upstream revisions depends on changes to the DarkFi application, network interfaces and dependencies.

## 3. Apply the contribution

Fetch the exact published integration revision:

```sh
git fetch --no-tags \
    https://codeberg.org/shayan13g/darkfi.git \
    "refs/tags/community-radio-$radio"
```

Apply the complete contribution:

```sh
git cherry-pick "$radio"
```

Git may require a configured author name and email before creating the local integration commit.

If integration conflicts occur, resolve them before building. To cancel an incomplete integration:

```sh
git cherry-pick --abort
```

For the exact validated integrated source without creating a local contribution commit, use the [build guide](build.md).

## 4. Build and use Community Radio

Follow the [Android build guide](build.md#android-player) to build DarkFi with the optional player.

Follow the [station installation guide](../station/docs/installation.md) to operate an independent broadcaster.

The normal DarkFi application build remains available with Radio disabled.

## Source inspection

The distributed files include:

- [Station source](../station/)
- [Radio plugin source](../plugin/)
- [Shared DarkFi integration diff](../plugin/integration.diff)

These files are provided for development, source inspection and manual adaptation. When the complete contribution has been applied through Git, all required integration files are already present.

After integrating into a different upstream revision, validate both application build variants and test station editing, native playback, metadata and Android background playback.
