# Station administration

Use the [operator command reference](../station/docs/admin.md) for the complete examples, including the optional radio-admin shortcut.

The station ships community-radio-admin. With the example installation layout, start with these read-only checks.

```sh
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio stats
sudo -u community-radio -- /usr/local/bin/community-radio-admin /var/lib/community-radio list
```

Use the REQUEST column. [Inspect associated requests](../station/docs/admin.md#which-number-should-i-use) before [removing cached audio](../station/docs/admin.md#remove-one-cached-recording). Eviction can affect several requests for the same recording.
