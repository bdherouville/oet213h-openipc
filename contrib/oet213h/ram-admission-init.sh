#!/bin/sh
# RAM console: network only. No block-storage writes, modules, media, GPIO or application startup.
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
cat /etc/oet-release
cat /proc/sys/kernel/random/boot_id
while true; do
    /bin/busybox setsid /bin/busybox cttyhack /bin/sh </dev/console >/dev/console 2>&1
    sleep 1
done
