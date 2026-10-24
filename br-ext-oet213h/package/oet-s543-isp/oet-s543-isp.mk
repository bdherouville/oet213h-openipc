OET_S543_ISP_VERSION = 916e7677546120a275cad09a578df35f419293be
OET_S543_ISP_ARCHIVE = $(call qstrip,$(BR2_PACKAGE_OET_S543_ISP_ARCHIVE))
OET_S543_ISP_SOURCE = $(notdir $(OET_S543_ISP_ARCHIVE))
OET_S543_ISP_SITE = $(patsubst %/,%,$(dir $(OET_S543_ISP_ARCHIVE)))
OET_S543_ISP_SITE_METHOD = file
# Only ISP sources are compiled; the mixed SDK is not source-only or license-audited.
OET_S543_ISP_LICENSE = GPL-3.0, unknown
OET_S543_ISP_LICENSE_FILES = LICENSE
OET_S543_ISP_REDISTRIBUTE = NO
OET_S543_ISP_INSTALL_STAGING = YES

ifeq ($(BR2_PACKAGE_OET_S543_ISP),y)
ifeq ($(filter file://%,$(OET_S543_ISP_ARCHIVE)),)
$(error S543 ISP requires a verified local file archive URI)
endif
ifneq ($(OET_S543_ISP_SOURCE),hisilicon-opensdk-$(OET_S543_ISP_VERSION).tar.gz)
$(error S543 ISP requires the pinned OpenHisilicon archive basename)
endif
endif

define OET_S543_ISP_PREPARE
	python3 $(BR2_EXTERNAL_OET_PATH)/../tools/firmware/prepare_s543_isp.py \
		--sdk $(@D) --build-root $(BUILD_DIR)
endef
OET_S543_ISP_POST_EXTRACT_HOOKS += OET_S543_ISP_PREPARE

define OET_S543_ISP_BUILD_CMDS
	$(TARGET_MAKE_ENV) $(MAKE) -C $(@D)/libraries/isp \
		CHIPARCH=hi3516cv500 CC="$(TARGET_CC)" AR="$(TARGET_AR)" \
		CFLAGS="-O2 -mfloat-abi=soft"
endef

define OET_S543_ISP_INSTALL_STAGING_CMDS
	$(INSTALL) -D -m 0755 $(@D)/libraries/isp/libisp.so $(STAGING_DIR)/usr/lib/libisp.so
	$(INSTALL) -D -m 0644 $(@D)/libraries/isp/libisp.a $(STAGING_DIR)/usr/lib/libisp.a
	$(INSTALL) -d -m 0755 $(STAGING_DIR)/usr/include/oet-s543/hi3516cv500 $(STAGING_DIR)/usr/include/oet-s543/isp/hi3516cv500
	cp -a $(@D)/kernel/include/hi3516cv500/. $(STAGING_DIR)/usr/include/oet-s543/hi3516cv500/
	cp -a $(@D)/libraries/isp/include/hi3516cv500/. $(STAGING_DIR)/usr/include/oet-s543/isp/hi3516cv500/
endef

define OET_S543_ISP_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 $(@D)/libraries/isp/libisp.so $(TARGET_DIR)/opt/oet-camera/libisp.so
endef

$(eval $(generic-package))
