#!/bin/sh
# Admission only: no block storage, network, modules, media, GPIO or application startup.
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
umask 077
mount -t proc -o nosuid,nodev,noexec proc /proc || exec /bin/sh
mount -t sysfs -o nosuid,nodev,noexec sysfs /sys || exec /bin/sh
mount -t devtmpfs -o nosuid devtmpfs /dev || exec /bin/sh
mount -t tmpfs -o nosuid,nodev,noexec tmpfs /tmp || exec /bin/sh
mkdir -p /run /dev/pts
mount -t devpts -o nosuid,noexec,mode=620 devpts /dev/pts || exec /bin/sh
echo OET_OS_RAM_ADMISSION_ONLY
cat /etc/oet-release
cat /proc/sys/kernel/random/boot_id
while true; do
    /bin/busybox setsid /bin/busybox cttyhack /bin/sh </dev/console >/dev/console 2>&1
    sleep 1
done
