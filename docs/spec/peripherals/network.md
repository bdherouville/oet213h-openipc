# Ethernet (`network`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part / chip | SoC FEMAC + RMII PHY, PHY id `0x001cc816` | measured (dmesg, evidence E#network) |
| Bus and address | FEMAC `0x10010000`; MDIO `0x10011100`, PHY addr 0 | measured (DT, dmesg) |
| Speed | 100 Mb/s full duplex | measured |
| MAC address | factory `ethaddr` in the U-Boot env, at 0x80000 on `mmcblk0` (CRC + `key=value\0`) | measured (both units: `48:ea:63:xx:xx:bb`, `48:ea:63:xx:xx:aa`) |
| GPIOs | none | vendor-firmware (no Ethernet entry in the QPTSV2R2B09 table) |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | `hisi-femac`, built in |
| DTS node | `/soc/ethernet@10010000`, `/soc/mdio@10011100` |
| Device node | `eth0` |
| Brought up by | `contrib/oet213h/oet-start.sh:18-21` (called by `ram-admission-init.sh`): copies the U-Boot `ethaddr` onto `eth0` (the driver would otherwise pick a random MAC), then `udhcpc -i eth0 -b` |

The driver never sees U-Boot's MAC, because the DTB is appended to the uImage and the command line is built in.
That is why init copies it across. Without that step, a DHCP reservation could never match.

## Smoke test

```sh
tools/oet run "cat /proc/sys/kernel/random/boot_id; cat /sys/class/net/eth0/address; cat /sys/class/net/eth0/operstate /sys/class/net/eth0/speed; ip -4 addr show eth0 | grep inet; ip route | head -2; ping -c 3 -W 2 192.168.0.116 | tail -2"
```

## Evidence

Fresh boot on 2026-10-24: `tools/oet boot oet213h-ram-net.uImage` ran reboot -f, Ctrl-C at autoboot, tftpboot and bootm.
The image came from `make BOARD=oet213h_s543_platform` (`build/oet213h-1792873478-ram`, uImage sha256 `8a2c48ac…`).
The unit has ethaddr `48:ea:63:xx:xx:aa`. Boot console:

```text
ethaddr=48:ea:63:xx:xx:aa
Bytes transferred = 16580128 (fcfe20 hex)
OET_OS_RAM_ADMISSION_ONLY
hisi-femac 10010000.ethernet: using random MAC address 92:00:d9:ce:9d:3f
OET_NET mac=48:ea:63:xx:xx:aa
hisi-femac 10010000.ethernet eth0: Link is Up - 100Mbps/Full - flow control rx/tx
```

Smoke test output:

```text
77405efb-c50e-4396-8e18-911ca333844d
48:ea:63:xx:xx:aa
up
100
    inet 192.168.0.186/24 brd 192.168.0.255 scope global eth0
default via 192.168.0.254 dev eth0
192.168.0.0/24 dev eth0 scope link  src 192.168.0.186
3 packets transmitted, 3 packets received, 0% packet loss
round-trip min/avg/max = 1.738/2.487/3.663 ms
```

There is no DHCP reservation for this unit's MAC, so it got a dynamic lease (.186). The other unit, `48:ea:63:xx:xx:bb`,
has a reservation and got 192.168.0.4 (OPEN_QUESTIONS, network).

## oetd

- Kind: input (state)
- `get`: `{ "link": bool, "speed": 100, "mac": "…", "ipv4": "a.b.c.d/nn" | null }`
- `set`: none
- Screen tile: link icon (green up, red down) with the IPv4 address. To be implemented in oetd (phase 4).

## Known limits

- `udhcpc -b` runs at boot with busybox's default script and stays in the background. Behaviour when
  the cable is unplugged and plugged back has not been tested.
- SSH (dropbear) is off by default and takes public keys only; oetd turns it on (`ssh on`, [../oetd-settings.md](../oetd-settings.md)). `tools/oet push` needs it on.
