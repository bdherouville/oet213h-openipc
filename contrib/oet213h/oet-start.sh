#!/bin/sh
# The platform start, the same for both boots: from the RAM /init (tools/oet boot), and from
# /etc/inittab on the eMMC rootfs, after OpenIPC's /init has put the jffs2 overlay over the squashfs.
# Network, media modules and oetd; no block-storage writes, GPIO or application startup.
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
export TZ='CET-1CEST,M3.5.0/2,M10.5.0/3'
umask 077
on() { mountpoint -q "$2" || mount -t "$1" -o "$3" "$1" "$2"; }
# OpenIPC's /init unmounts /proc before it hands over to /sbin/init (its inittab mounts it again).
on proc /proc nosuid,nodev,noexec
on sysfs /sys nosuid,nodev,noexec
on tmpfs /tmp nosuid,nodev,noexec
mkdir -p /dev/pts
on devpts /dev/pts nosuid,noexec,mode=620
# Runtime state stays in RAM; on the eMMC rootfs / is an overlay whose upper layer persists.
on tmpfs /run nosuid,nodev,mode=755
# Writable DNS config even on read-only SquashFS (used by udhcpc for eth0 & wlan0).
touch /tmp/resolv.conf && [ -f /etc/resolv.conf ] && mount --bind /tmp/resolv.conf /etc/resolv.conf 2>/dev/null || true
# hisi-femac never sees U-Boot's ethaddr (appended DTB, built-in cmdline) and picks a random MAC,
# which defeats a DHCP reservation. Reuse the factory one from the U-Boot env at 512 KiB, read only.
mac=$(dd if=/dev/mmcblk0 bs=64k skip=8 count=1 2>/dev/null | tr '\0' '\n' |
    sed -n 's/^ethaddr=\([0-9a-fA-F:]\{17\}\)$/\1/p')
[ -n "$mac" ] && ip link set eth0 address "$mac"
ip link set lo up
ip link set eth0 up && udhcpc -i eth0 -b >/dev/null 2>&1
echo "OET_NET mac=$(cat /sys/class/net/eth0/address)"
# Keep system clock & CR2032 RTC synchronized via BusyBox ntpd (hook persists stepped time to /dev/rtc0).
cat >/run/oet-ntp-hook <<'EOF'
#!/bin/sh
[ "$1" = "step" ] && hwclock -u -w >/dev/null 2>&1 || true
EOF
chmod 755 /run/oet-ntp-hook
[ -x /usr/sbin/ntpd ] && ntpd -p 0.fr.pool.ntp.org -p 1.fr.pool.ntp.org -p pool.ntp.org -S /run/oet-ntp-hook >/dev/null 2>&1 &
# Media stack for display, camera and audio, in the load order the rootfs scripts already proved.
# A failure is reported and the console still starts.
media=ok
/usr/sbin/oet-camera-start || media="fail camera"
[ "$media" = ok ] && { /usr/sbin/oet-video-start || media="fail video"; }
[ "$media" = ok ] && { insmod /lib/modules/oet_fb.ko || media="fail fb"; }
# JPEG encoder (oetd `stream jpeg`), after open_venc; without it VENC_CreateChn(PT_JPEG) oopses in venc_check_mpf.
[ "$media" = ok ] && { insmod /lib/modules/open_jpege.ko || echo "OET_MEDIA jpege failed"; }
# NNIE hardware accelerator (optional; used by face/object inference apps).
[ -f /lib/modules/open_nnie.ko ] && insmod /lib/modules/open_nnie.ko 2>/dev/null || true
echo "OET_MEDIA $media"
# FAT/vfat and optional USB Wi-Fi modules (ath9k_htc, mt7601u, rt2800usb); nothing is mounted here.
insmod /lib/modules/fat.ko; insmod /lib/modules/vfat.ko
for m in arc4 ctr ccm crc-ccitt cfg80211 mac80211 ath ath9k_hw ath9k_common ath9k_htc mt7601u rt2x00lib rt2x00usb rt2800lib rt2800usb; do
    [ -f "/lib/modules/$m.ko" ] && insmod "/lib/modules/$m.ko" 2>/dev/null || true
done
dmesg -n 1
# oetd supervises the apps, services, httpd and MCP. Restart it only after an abort that stopped the
# camera (exit 134, main.rs on_fatal). A clean exit (0, SIGTERM) stays stopped; 135 (camera not stopped)
# must not restart: the next MPP init panics the kernel (OPEN_QUESTIONS.md "oetd: does an abort").
( while /usr/sbin/oetd </dev/null >/dev/console 2>&1; [ $? -eq 134 ]; do sleep 2; done ) &
# BusyBox nc has no -U: /bin/nc (first in PATH) is oetd, which serves `nc -U` and hands every other use to BusyBox.
ln -sf /usr/sbin/oetd /bin/nc
ln -sf /usr/sbin/oetd /usr/bin/nc  # dropbear's PATH puts /usr/bin first; the shim still hands other uses to BusyBox
cat /etc/oet-release
cat /proc/sys/kernel/random/boot_id
