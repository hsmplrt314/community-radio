# Station network policy

Use these templates on an independent Linux host. Keep an existing station and its network unit unchanged. The example reserves one dedicated service account and one inet table named community_radio. It assumes local DarkIRC on 127.0.0.1 port 6667, one IPv4 DNS resolver and HTTPS media access over IPv4.

## Prepare the host

1. Create the dedicated community-radio account first. Run `id -u community-radio`. Record the numeric UID and verify it belongs only to this service. Never use UID 0.
2. Check the resolver used by the sandbox through /etc/resolv.conf. Pick its trusted IPv4 address. If multiple resolvers, IPv6 or split DNS are required, adapt and test the policy before installation.
3. Copy [the example](../contrib/nftables/network.nft.example) to a private working directory. In that copy, uncomment both define lines and replace both sample values. Keep the repository example generic. The sample address is reserved for documentation.
4. Review the rules against local routes, service endpoints and other firewall managers. Include any additional internal ranges. The policy applies to sockets owned by the selected UID. A wrong UID can leave the station unrestricted. Check the loaded UID after account or network changes.

## Validate without modifying the host firewall

From bin/community-radio on a Linux test host with nftables and network namespaces, supply disposable values to the unmodified example.

```sh
(
    set -e
    { printf '%s\n' 'define radio_uid = 12345' 'define radio_dns = 192.0.2.53'
      cat contrib/nftables/network.nft.example
    } | sudo unshare --net -- /usr/bin/nft --check --file -
)
```

This checks the rules in a temporary network namespace. It cannot prove reachability, policy enforcement or service startup. A fresh namespace avoids collisions with any existing community_radio table.

## Install on a new host only

Use a root-owned private configuration at /etc/community-radio/network.nft with mode 0600. Install the [network unit](../contrib/systemd/community-radio-network.service) beside [the station unit](../contrib/systemd/community-radio.service) under /etc/systemd/system. Review them before enabling either service. The network unit checks the private ruleset and loads it on start. Its stop action removes only the reserved table. An existing table causes creation to fail. Investigate ownership instead of deleting an existing table.

Before starting the station, run the following on the new host.

```sh
sudo nft --check --file /etc/community-radio/network.nft
sudo systemctl daemon-reload
sudo systemctl enable --now community-radio-network.service
sudo nft -n list table inet community_radio
```

Verify the output hook, UID jump, DNS addresses, IRC endpoint, destination exclusions and final rejection rule. The station unit checks chain existence only. Confirm approved connections succeed and disallowed destinations fail under the actual service identity on the test host. Repeat after reboot and firewall reload. A firewall manager that flushes the ruleset can remove the table while systemd still reports the oneshot unit as active. Stop the station before changing network policy.

## Scope

The Python helper protects online media processes separately from the station's UID policy. The supplied helper checks for x86_64 and Landlock ABI 4 or newer, restricts TCP connect operations to ports 443 and 53, and exits with status 125 on setup failure. It does not implement destination IP filtering or restrict UDP DNS. Verify the actual sandbox and helper together before accepting untrusted requests. Tor listener addresses do not route upstream downloads through Tor.

See the [nftables manual](https://netfilter.org/projects/nftables/manpage.html) and [Linux Landlock documentation](https://docs.kernel.org/userspace-api/landlock.html).
