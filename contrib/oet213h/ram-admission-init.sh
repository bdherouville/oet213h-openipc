#!/bin/sh
# RAM console (tools/oet boot): the kernel's initramfs. The platform start is /usr/sbin/oet-start,
# shared with the eMMC boot; then a console shell, forever.
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
umask 077
mount -t proc -o nosuid,nodev,noexec proc /proc || exec /bin/sh
mount -t devtmpfs -o nosuid devtmpfs /dev || exec /bin/sh
echo OET_OS_RAM_ADMISSION_ONLY
/usr/sbin/oet-start
while true; do
    /bin/busybox setsid /bin/busybox cttyhack /bin/sh </dev/console >/dev/console 2>&1
    sleep 1
done
