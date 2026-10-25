#!/bin/sh
# RAM console: network, media modules and oetd. No block-storage writes, GPIO or application startup.
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
umask 077
mount -t proc -o nosuid,nodev,noexec proc /proc || exec /bin/sh
mount -t sysfs -o nosuid,nodev,noexec sysfs /sys || exec /bin/sh
mount -t devtmpfs -o nosuid devtmpfs /dev || exec /bin/sh
mount -t tmpfs -o nosuid,nodev,noexec tmpfs /tmp || exec /bin/sh
mkdir -p /run /dev/pts
mount -t devpts -o nosuid,noexec,mode=620 devpts /dev/pts || exec /bin/sh
echo OET_OS_RAM_ADMISSION_ONLY
# hisi-femac never sees U-Boot's ethaddr (appended DTB, built-in cmdline) and picks a random MAC,
# which defeats a DHCP reservation. Reuse the factory one from the U-Boot env at 512 KiB, read only.
mac=$(dd if=/dev/mmcblk0 bs=64k skip=8 count=1 2>/dev/null | tr '\0' '\n' |
    sed -n 's/^ethaddr=\([0-9a-fA-F:]\{17\}\)$/\1/p')
[ -n "$mac" ] && ip link set eth0 address "$mac"
ip link set eth0 up && udhcpc -i eth0 -b >/dev/null 2>&1
echo "OET_NET mac=$(cat /sys/class/net/eth0/address)"
# Media stack for display, camera and audio, in the load order the rootfs scripts already proved.
# A failure is reported and the console still starts.
media=ok
/usr/sbin/oet-camera-start || media="fail camera"
[ "$media" = ok ] && { /usr/sbin/oet-video-start || media="fail video"; }
[ "$media" = ok ] && { insmod /lib/modules/oet_fb.ko || media="fail fb"; }
echo "OET_MEDIA $media"
# FAT/vfat modules only; nothing is mounted here. oetd is the platform daemon; its OETD lines are serial evidence.
insmod /lib/modules/fat.ko; insmod /lib/modules/vfat.ko
dmesg -n 1
/usr/sbin/oetd </dev/null >/dev/console 2>&1 &
# BusyBox nc has no -U: /bin/nc (first in PATH) is oetd, which serves `nc -U` and hands every other use to BusyBox.
ln -sf /usr/sbin/oetd /bin/nc
cat /etc/oet-release
cat /proc/sys/kernel/random/boot_id
while true; do
    /bin/busybox setsid /bin/busybox cttyhack /bin/sh </dev/console >/dev/console 2>&1
    sleep 1
done
