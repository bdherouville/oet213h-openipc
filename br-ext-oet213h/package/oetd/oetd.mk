# oetd depends on the HOST Rust toolchain (BR2_PACKAGE_OETD_CARGO), not on Buildroot's: there is
# no Buildroot Rust package in this offline build. Only the C shim and the link use TARGET_CC.
# Cargo builds in place from the repository, because build.rs also compiles
# ../tools/oet-probe/csrc; the rsynced copy in $(@D) only tracks changes.
OETD_VERSION = local
OETD_SITE = $(BR2_EXTERNAL_OET_PATH)/../oetd
OETD_SITE_METHOD = local
OETD_OVERRIDE_SRCDIR_RSYNC_EXCLUSIONS = --exclude target
OETD_LICENSE = Proprietary
OETD_DEPENDENCIES = oet-s543-media
OETD_CARGO = $(call qstrip,$(BR2_PACKAGE_OETD_CARGO))
# The MPP userland the board keeps in /opt/oet-camera, linked against but not installed.
OETD_REFERENCE = $(BR2_EXTERNAL_OET_PATH)/../build/oet213h-reference-rootfs.cpio

define OETD_BUILD_CMDS
	rm -rf $(@D)/mpp && mkdir -p $(@D)/mpp
	cd $(@D)/mpp && cpio -idm --quiet 'opt/oet-camera/*' < $(OETD_REFERENCE)
	RUSTC=$(dir $(OETD_CARGO))rustc \
	CARGO_HOME=$(call qstrip,$(BR2_PACKAGE_OETD_CARGO_HOME)) \
	CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABI_LINKER=$(TARGET_CC) \
	CC_armv7_unknown_linux_gnueabi=$(TARGET_CC) \
	OET_SDK_INCLUDE=$(OET_S543_MEDIA_DIR)/kernel/include/hi3516cv500 \
	OET_MPP_LIBS=$(@D)/mpp/opt/oet-camera \
	OETD_SPEC=$(BR2_EXTERNAL_OET_PATH)/../docs/spec/INDEX.md \
	$(OETD_CARGO) build --offline --release --target armv7-unknown-linux-gnueabi \
		--manifest-path $(OETD_SITE)/Cargo.toml --target-dir $(@D)/target
endef

define OETD_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 $(@D)/target/armv7-unknown-linux-gnueabi/release/oetd \
		$(TARGET_DIR)/usr/sbin/oetd
endef

$(eval $(generic-package))
