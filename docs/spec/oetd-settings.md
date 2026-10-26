# oetd device settings

Layer L2. Status: **spec + implemented** for SSH, 2026-10-26.

Device settings live in `oet-data/oetd/` (mounted at `/run/data/oetd/`), one file per topic. They are
written only through oetd's single write path (`data::with_rw`, [oetd-ui.md](oetd-ui.md) §1), and
each topic has its own socket requests. Apps, the HTTP console and a future MCP server use those
requests; they never write the files themselves.

| File | Topic | Mode |
| --- | --- | --- |
| `ui.conf`, `ui.conf.prev`, `images/` | screen layout ([oetd-ui.md](oetd-ui.md)) | 0644 |
| `ssh.conf` | SSH on/off: `enabled=1` or `enabled=0` | 0600 |
| `authorized_keys` | SSH public keys, one per line, at most 16 | 0600 |

## SSH

- **Off by default.** A missing `ssh.conf` means off. The user's decision (2026-10-26): SSH is turned
  on deliberately, and only with a key.
- **Public-key login only.** The dropbear in the reference rootfs is built without password
  authentication (`dropbear -h` lists no `-s`/`-g`; the server offers `publickey` only). Root keeps
  `root:*`.
- oetd starts it at boot when enabled: `dropbear -R -p 22 -D /run/data/oetd`.
  - `-D` makes dropbear read `authorized_keys` in place on oet-data, so a key added at run time
    works at once.
  - `-R` creates the host keys at the first connection in `/etc/dropbear`, in the RAM rootfs. Each
    boot has new host keys, and nothing goes to the eMMC.
  - dropbear forks, so it keeps running if oetd restarts.

| Request | Reply / effect |
| --- | --- |
| `ssh get` | `{"ok":true,"value":{"enabled":…,"running":…,"keys":N}}` |
| `ssh keys` | `{"ok":true,"keys":["ssh-ed25519 AAAA… comment", …]}` |
| `ssh key <public key line>` | checks it, then appends it (an exact duplicate is a no-op) |
| `ssh key-clear` | empties `authorized_keys`. A running dropbear stays up but nobody can log in |
| `ssh on` | refused while there is no key. Saves `enabled=1` and starts dropbear |
| `ssh off` | saves `enabled=0` and stops dropbear (`killall dropbear`). Open sessions end |

How a key is checked (`ssh.rs::key_ok`):
- The type must be `ssh-ed25519`, `ssh-rsa` or `ecdsa-sha2-nistp256/384/521`.
- The second field must be base64, and its blob must start with the same type name.
- The comment may not contain control characters.
- There is **no options prefix** (`command=…`, `from=…`), so a stored key can only log in.

Every change is published as `OETD ssh {…}`. The screen has no SSH tile. Writes are refused while
oet-data is blocked.

**HTTP console** (the web editor, [oetd-ui.md](oetd-ui.md) §5) has an SSH section: the state, the
stored keys, a field to paste keys, Turn on / Turn off and Remove all keys. The CGI forwards every
`ssh …` request. Unlike `editor password`, these are allowed from the CGI, because the console is
already password-protected. Without the editor, a key can still be sent over the serial console:
`printf 'ssh key %s\n' "<key>" | nc -U /run/oetd.sock`.

## Evidence

### 2026-10-26, RAM image `build/oet213h-1793014653-ram`

Host: `cargo test --manifest-path oetd/Cargo.toml` passes 36 of 36, including `ssh::tests::keys`
(type/blob match, `command=` refused) and `ssh::tests::enabled_only_when_said` (off by default).

Lock: the SSH work changed only `oetd/src/`, which `locks/oet213h-platform.json` does not pin (it
pins the oetd package's `Config.in` and `oetd.mk`). All 51 pinned files still match their sha256
(checked with a Python loop over `files`: 0 mismatched). `git diff --stat d86fd042 HEAD --
br-ext-oet213h contrib locks` is empty. `configure_platform.py`, which refuses a mismatch, built the
image below. There is nothing in the lock to update for this change. Editing it without an input
change would only make it wrong.

Board:

1. With no `ssh.conf` (oetd restarted from `/run`, not a fresh boot):

   ```text
   ssh get    {"ok":true,"value":{"enabled":false,"running":false,"keys":0}}
   ssh on     {"ok":false,"error":"no key: add one with `ssh key <public key>` first"}
   ssh key <the host's ed25519 public key>   {"ok":true}
   ssh on     {"ok":true}
   ssh get    {"ok":true,"value":{"enabled":true,"running":true,"keys":1}}
   -rw-------  authorized_keys    -rw-------  ssh.conf (enabled=1)
   dropbear -R -p 22 -D /run/data/oetd
   /dev/mmcblk0p1 /run/data ext4 ro,relatime,data=ordered 0 0
   ```

   The host's key logs in (`uid=0(root)`). Another key gets `Permission denied (publickey)`.

2. Fresh boot (`tools/oet boot`), with `enabled=1` saved:

   ```text
   OETD ssh {"enabled":true,"running":true,"keys":1}
   $ ssh root@<board> 'ps | grep [d]ropbear; ls /etc/dropbear'
     757 root      0:00 dropbear -R -p 22 -D /run/data/oetd
   dropbear_ed25519_host_key
   $ tools/oet push push.txt /run/push.txt     # rc 0
   ```

   Host keys in RAM only (over SSH, same boot):

   ```text
   $ stat -f -c %T /etc/dropbear        ramfs
   $ stat -f -c %T /run/data/oetd       ext2/ext3     (oet-data: authorized_keys, ssh.conf; no host key)
   $ grep -E " / | /etc" /proc/mounts   rootfs / rootfs rw 0 0
   $ grep -c mmcblk /proc/mounts        1             (only /run/data)
   $ ls -la /etc/dropbear               -rw-------  83  dropbear_ed25519_host_key   (dated this boot)
   ```

3. `ssh off`, then a fresh boot:

   ```text
   OETD ssh {"enabled":false,"running":false,"keys":1}
   ssh: connect to host <board> port 22: Connection refused
   ssh on     {"ok":true}     # then the key logs in again
   ```

### 2026-10-26, through the web editor (RAM image `build/oet213h-1793018066-ram`, fresh boot)

From the browser (headless Chromium through Playwright, logged in to the editor):

```text
Turn off        SSH state "Off · 1 key(s)"     $ ssh root@<board> → Connection refused
key field       the host's ssh-rsa public key (no comment), Add key → "Add key: done"
Turn on         SSH state "On, running · 2 key(s)"
$ ssh -i ~/.ssh/id_rsa root@<board>  → logged in; authorized_keys has 2 lines; ssh.conf enabled=1
```

After a fresh reboot: `OETD ssh {"enabled":true,"running":true,"keys":2}`.

### 2026-10-26, from the serial console (same image, `tools/oet run`, requests to `/run/oetd.sock`)

```text
ssh key-clear                    OETD ssh {"enabled":true,"running":true,"keys":0}
ssh key <host ed25519 key>       OETD ssh {"enabled":true,"running":true,"keys":1}
ssh off                          OETD ssh {"enabled":false,"running":false,"keys":1}
  $ ssh root@<board>             → Connection refused
ssh on                           OETD ssh {"enabled":true,"running":true,"keys":1}
  $ ssh -i ~/.ssh/id_ed25519 …   → logged in, authorized_keys has 1 line
  $ ssh -i ~/.ssh/id_rsa …       → Permission denied (publickey): the key cleared above
```

