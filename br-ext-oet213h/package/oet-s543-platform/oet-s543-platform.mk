OET_S543_PLATFORM_VERSION = s543
OET_S543_PLATFORM_SOURCE_ROOT = $(call qstrip,$(BR2_PACKAGE_OET_S543_PLATFORM_SOURCE))
OET_S543_PLATFORM_SITE = $(OET_S543_PLATFORM_SOURCE_ROOT)/kernel
OET_S543_PLATFORM_SITE_METHOD = local
OET_S543_PLATFORM_LICENSE = GPL-2.0

ifeq ($(BR2_PACKAGE_OET_S543_PLATFORM),y)
ifeq ($(OET_S543_PLATFORM_SOURCE_ROOT),)
$(error S543 requires verified sources from configure_s543_buildroot.py)
endif

# The upstream external tree resets WGET; keep this local restoration offline.
override WGET := /bin/false

# GCC 16 defaults to C23, which breaks the pinned host gnulib sources.
# Freeze Buildroot's recursive C++ alias before adding a C-only standard.
HOST_CXXFLAGS := $(HOST_CXXFLAGS)
HOST_CFLAGS += -std=gnu17

# Restore utility soft-float/static flags without changing the media ABI.
BUSYBOX_CFLAGS = $(filter-out -mfloat-abi=%,$(TARGET_CFLAGS)) -mfloat-abi=soft \
	-ffile-prefix-map=$(@D)=/usr/src/oet
# The original S543 multicall binary is executable, never setuid.
BUSYBOX_PERMISSIONS = /bin/busybox f 0755 0 0 - - - - -
DOSFSTOOLS_CONF_ENV += \
	CFLAGS="$(filter-out -mfloat-abi=%,$(TARGET_CFLAGS)) -mfloat-abi=soft -ffile-prefix-map=$(@D)=/usr/src/oet" \
	LDFLAGS="$(TARGET_LDFLAGS) -static"

# The SDK host GDB loader is caught by libstdc++.so.*; retain it in staging only.
define OET_S543_PLATFORM_REMOVE_TARGET_GDB_METADATA
	test -z "$(filter y,$(BR2_PACKAGE_GDB) $(BR2_PACKAGE_PYTHON3))"
	test -f "$(TARGET_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py" -a ! -L "$(TARGET_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py"
	test -f "$(STAGING_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py" -a ! -L "$(STAGING_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py"
	cmp -s "$(TARGET_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py" "$(STAGING_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py"
	test "$$(grep -Fxc "pythondir = '$(TOOLCHAIN_EXTERNAL_DOWNLOAD_INSTALL_DIR)/share/gcc-13.3.0/python'" "$(TARGET_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py")" = 1
	test "$$(grep -Fxc 'libdir = "$(STAGING_DIR)/lib"' "$(TARGET_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py")" = 1
	test "$$(sed -e '/^pythondir = /c\pythondir = PINNED_HOST_PATH' -e '/^libdir = /c\libdir = PINNED_HOST_PATH' "$(TARGET_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py" | sha256sum | cut -d ' ' -f 1)" = 54cef1129b0abfdbb60dc3512cb1b8985b0891627ed807a342bd0cc717707a5b
	rm -- "$(TARGET_DIR)/usr/lib/libstdc++.so.6.0.32-gdb.py"
endef
TOOLCHAIN_EXTERNAL_CUSTOM_POST_INSTALL_TARGET_HOOKS += OET_S543_PLATFORM_REMOVE_TARGET_GDB_METADATA

define OET_S543_PLATFORM_LINUX_DTS
	$(INSTALL) -m 0644 $(OET_S543_PLATFORM_SOURCE_ROOT)/board/uniview/oet213h/reproducible/ram-boot.dtsi $(LINUX_DIR)/arch/arm/boot/dts/oet-ram-boot.dtsi
	test "$$(grep -Fc '#include "oet-ram-boot.dtsi"' $(LINUX_DIR)/arch/arm/boot/dts/hi3516cv500-demb.dts)" = 0
	printf '\n#include "oet-ram-boot.dtsi"\n' >> $(LINUX_DIR)/arch/arm/boot/dts/hi3516cv500-demb.dts
endef
LINUX_POST_PATCH_HOOKS += OET_S543_PLATFORM_LINUX_DTS

# Linux 4.9 host generators need common symbols with current host compilers.
LINUX_MAKE_FLAGS += HOSTCFLAGS="-O2 -fcommon -std=gnu17"
LINUX_MAKE_ENV += XZ_DEFAULTS="--threads=1" XZ_OPT="" \
	KBUILD_BUILD_USER=oet KBUILD_BUILD_HOST=reproducible KBUILD_BUILD_VERSION=1 \
	KBUILD_BUILD_TIMESTAMP="Fri Sep 11 11:00:34 UTC 2026"
endif

$(eval $(kernel-module))
$(eval $(generic-package))
