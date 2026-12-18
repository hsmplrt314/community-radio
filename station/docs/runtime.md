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

See the [complete administration reference](admin.md) for stats, list, search, inspect and remove. Use the service account. Only confirmed removal requires the running broadcaster. The tool reads radio.sqlite3 directly and expects cache/ under the same directory for usage totals.

```sh
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio stats
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio list
```

Use the REQUEST column for inspection and removal. Never expose admin.sock or the database over the network.
