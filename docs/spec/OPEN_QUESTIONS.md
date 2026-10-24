# Open questions

Unknowns, blocked bring-ups (after 3 attempts), and application needs rephrased as generic L2 API
requests. Resolved items are deleted, and their answer moves into the spec.

Format:

```
## <peripheral or topic>: <one-line question>
- Symptom / need:
- Tried (max 3): 1. ... 2. ... 3. ...
- Raw output:
- Next idea / who can answer:
```

## board: which physical unit is the bench device?
- Symptom / need: `/dev/ttyUSB-doorbell` points at `ttyUSB0`, and the doorbell unit is <serial redacted>. Is
  the photobooth unit (<serial redacted>) the same hardware revision?
- Next idea / who can answer: the user.

## network: Linux uses a random MAC on every boot
- Symptom / need: a DHCP reservation needs a stable MAC. U-Boot uses the factory `ethaddr` but
  Linux does not receive it. The DTB is appended to the uImage, so U-Boot cannot fix it up, and
  the kernel command line is built in.
- Raw output (2026-10-24, image oet213h-ram-cleanup):
  ```
  uboot # printenv ethaddr ipaddr serverip
  ethaddr=48:ea:63:xx:xx:bb
  ipaddr=192.168.0.4
  hisi-femac 10010000.ethernet: using random MAC address fa:11:38:39:e8:2c
  2: eth0: <BROADCAST,MULTICAST> mtu 1500 qdisc noop qlen 1000
  ```
- Found: the U-Boot env sits at 0x80000 on `mmcblk0` (CRC, then `key=value\0` pairs). With the
  factory MAC set by hand, the DHCP reservation answers:
  ```
  udhcpc: lease of 192.168.0.4 obtained from 192.168.0.254, lease time 604800
  ```
- Fix committed in `contrib/oet213h/ram-admission-init.sh` (d4feab69), **not yet booted**. Close this
  item once a cold boot prints `OET_NET mac=48:ea:63:xx:xx:bb` and gets 192.168.0.4.

## board: are RFID, lights, buttons and Wi-Fi present on the OET-213H?
- Symptom / need: they are listed as candidates in INDEX.md and none has been observed yet.
- Next idea / who can answer: the phase 2 inventory (`oet-bringup` skill) plus vendor firmware strings.
