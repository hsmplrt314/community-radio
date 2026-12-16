# Runtime dependencies and administration

Read [the operator guide](operator.md) and [network policy](network.md) before starting an independent instance. The station and utility are built from the full DarkFi checkout. On the observed x86-64 Linux build the station dynamically linked liblzma, libsqlite3, libgcc_s, libm and libc. Check the loader and library versions on the target machine. Packaging the executable alone does not include those libraries or the external media tools.

## Network helper

The [helper](../contrib/landlock/community-radio-landlock) is Python source recovered from the running host. The observed copy has SHA-256
`a02b035056ab3778dfc9600e7879da136866bdc948c5a87be3810a17be739957`.
This identifies the original bytes. Authorship and independent platform testing remain open. It uses /usr/bin/python3, ctypes and x86-64 Linux syscall numbers. Verify Landlock support on the target kernel. The reference system used Python 3.14.10.

From bin/community-radio, review the file and check its digest. On a new host only, after review, install it as a root-owned executable at /usr/local/bin/community-radio-landlock. Verify the service user can execute it. On a separate test host, check the launch path with

```sh
sudo -u community-radio /usr/local/bin/community-radio-landlock /usr/bin/true
```

A successful return only establishes that the wrapper could launch the program. Also exercise the real Bubblewrap path, approved downloads and blocked connections. Verify that an unavailable helper causes the job to fail.

## Local administration

The utility takes a data directory containing radio.sqlite3 and cache. The daemon creates admin.sock beside the database with mode 0600. Use the dedicated service account. The following examples read station data.

```sh
sudo -u community-radio /usr/local/bin/community-radio-admin /var/lib/community-radio stats
sudo -u community-radio /usr/local/bin/community-radio-admin /var/lib/community-radio list
sudo -u community-radio /usr/local/bin/community-radio-admin /var/lib/community-radio search "artist"
sudo -u community-radio /usr/local/bin/community-radio-admin /var/lib/community-radio inspect 42
```

Replace 42 with a real request ID. The remove operation asks the running daemon to evict a cached recording. Inspect the request first. If the outcome is unknown, inspect again before retrying. Never publish the socket, database, cache or private station configuration.
