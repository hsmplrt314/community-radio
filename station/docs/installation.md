# Bring up a new station

This guide describes installation of an independent Community Radio station on Linux x86-64 using systemd.

The station is a separate broadcasting process built against DarkFi source dependencies. It requires neither the DarkFi graphical application nor an Android build.

The reference environment is Arch Linux. Other Linux distributions may require adjustments to executable paths, package names and service configuration.

Before continuing, prepare:

- A compatible DarkFi source checkout containing the Community Radio integration.
- Rust, Cargo and the native DarkFi build dependencies.
- A working DarkIRC endpoint.
- A Tor daemon for the station's onion service.
- Bubblewrap, nftables, systemd and Landlock ABI 4 or newer.
- yt-dlp, FFmpeg, FFprobe, curl and Python.
- Sufficient private storage for the station database and audio cache.

Obtain the DarkFi source from the [official upstream repository](https://git.dark.fi/darkrenaissance/darkfi) and follow the [integration and build guide](https://github.com/hsmplrt314/community-radio/blob/main/docs/build.md).

Independent installation and recovery on a separate host remain to be validated. For an existing service, follow [maintenance](maintenance.md).

## 1. Build and locate the tools

Start from the root of the DarkFi checkout with Community Radio integrated. If the station has already been compiled using the distribution's optional build helper, use the binary paths reported by that helper and skip compilation.

```sh
(
    set -eu
    cd bin/community-radio
    target=$(rustc -Vv | awk '/^host:/ {print $2}')
    test -n "$target"
    RUSTFLAGS="" cargo build --locked --release --target="$target" --features station,p2p-tor --bins
    out="${CARGO_TARGET_DIR:-target}/$target/release"
    sha256sum "$out/community-radio" "$out/community-radio-admin"
    "$out/community-radio-admin"
)
```

The last command prints usage. The administrator and daemon are separate executables. No Android build is required.

## 2. Check the host

Run subsequent checkout commands from `bin/community-radio` on the new host. Review [operator prerequisites](operator.md), [runtime dependencies](runtime.md) and the [service unit](../contrib/systemd/community-radio.service). Check the exact paths used by the media workers.

```sh
(
    set -eu
    for tool in yt-dlp ffmpeg ffprobe curl bwrap python3 nft; do
        test -x "/usr/bin/$tool" || { echo "Missing /usr/bin/$tool"; exit 1; }
    done
    test -r /etc/resolv.conf
    ss -ltn
)
```

Confirm DarkIRC is reachable on the configured endpoint. Check that station ports are free. Verify that the **dedicated** unprivileged account and group named community-radio exist. On a fresh host with neither present, create them once with your system's account manager. For a host with useradd and /usr/bin/nologin, one example is

```sh
sudo useradd --system --user-group --home-dir /var/lib/community-radio --no-create-home --shell /usr/bin/nologin community-radio
id community-radio
```

Do not reuse a personal account. The example firewall applies to all sockets of its selected UID.

## 3. Install the reviewed files

Use only on a new host. This example assumes local build output at the usual Cargo target location. For transferred binaries verify their hashes and set out to the reviewed release directory instead. Inspect the helper and service templates first.

```sh
(
    set -eu
    target=$(rustc -Vv | awk '/^host:/ {print $2}')
    out="${CARGO_TARGET_DIR:-target}/$target/release"
    for path in /etc/community-radio /var/lib/community-radio /usr/local/bin/community-radio /usr/local/bin/community-radio-admin /usr/local/bin/community-radio-landlock /etc/systemd/system/community-radio.service /etc/systemd/system/community-radio-network.service; do
        if sudo test -e "$path" || sudo test -L "$path"; then
            echo "Existing path. Review manually before installation. $path"
            exit 1
        fi
    done
    test -x "$out/community-radio"
    test -x "$out/community-radio-admin"
    sudo install -d -o root -g community-radio -m 0750 /etc/community-radio
    sudo install -d -o community-radio -g community-radio -m 0700 /var/lib/community-radio /var/lib/community-radio/cache
    sudo install -o root -g root -m 0755 "$out/community-radio" "$out/community-radio-admin" contrib/landlock/community-radio-landlock /usr/local/bin/
    sudo install -o root -g community-radio -m 0640 community_radio_config.toml /etc/community-radio/station.toml
    sudo install -o root -g root -m 0644 contrib/systemd/community-radio.service contrib/systemd/community-radio-network.service /etc/systemd/system/
    sudo systemd-analyze verify /etc/systemd/system/community-radio.service /etc/systemd/system/community-radio-network.service
)
```

This step installs files. Leave the station stopped until the remaining setup is complete.

## 4. Wire up Tor, DarkIRC and the media policy

1. Follow the [Tor example](../contrib/tor/torrc.example) using a new private service directory managed by your Tor daemon. Merge the relevant lines into its active configuration. Validate and reload through the host's Tor service. Read the generated hostname locally. Share only the public address. For HTTP alone omit the native port mapping.
2. Edit the private file with `sudoedit /etc/community-radio/station.toml`. Follow the [key reference](configuration.md). Set a distinct nickname, username and channel. Use the admin-compatible absolute storage layout. Match public URLs to the Tor hostname and virtual ports. For HTTP alone omit the entire native table.
3. Check the configured certificate bundle as the service account. Run the [Landlock check](runtime.md) and test actual sandbox behavior on the test host. The supplied helper targets Linux x86-64 with Landlock network support.
4. Follow [network setup](network.md) through installation and verification. Use the real UID and resolver. The stock policy assumes local IRC at 127.0.0.1 port 6667. Confirm approved and blocked destinations with the service identity. A missing chain prevents startup. An existing chain alone does not prove enforcement.

## 5. Start and accept

Only after the network unit is active and verified, start the station.

```sh
(
    set -eu
    sudo systemctl is-active community-radio-network.service
    sudo systemctl start community-radio.service
    systemctl is-active community-radio.service
    sudo journalctl -u community-radio.service -n 30 --no-pager
)
```

Allow startup to finish. Run the [health checks](maintenance.md). In a fresh home channel submit one supported public track, check the queue, hear actual audio and test the native endpoint if enabled. Confirm a second track transition. Test a restart on this new host and check the library again. After acceptance, use `sudo systemctl enable community-radio.service` if it should start at boot. Verify Tor and DarkIRC startup separately.
