OET_S543_MEDIA_VERSION = 916e7677546120a275cad09a578df35f419293be
OET_S543_MEDIA_ARCHIVE = $(call qstrip,$(BR2_PACKAGE_OET_S543_MEDIA_ARCHIVE))
OET_S543_MEDIA_SOURCE = $(notdir $(OET_S543_MEDIA_ARCHIVE))
OET_S543_MEDIA_SITE = $(patsubst %/,%,$(dir $(OET_S543_MEDIA_ARCHIVE)))
OET_S543_MEDIA_SITE_METHOD = file
OET_S543_MEDIA_INPUTS = $(call qstrip,$(BR2_PACKAGE_OET_S543_MEDIA_SOURCE))
OET_S543_MEDIA_LICENSE = GPL-2.0, GPL-3.0, Proprietary
OET_S543_MEDIA_REDISTRIBUTE = NO
OET_S543_MEDIA_MODULE_SUBDIRS = kernel
OET_S543_MEDIA_MODULE_MAKE_OPTS = CHIPARCH=hi3516cv500 \
	CONFIG_DEBUG_SECTION_MISMATCH=y \
	KCFLAGS="-ffile-prefix-map=$(@D)=/usr/src/oet"

define OET_S543_MEDIA_PREPARE
	# Uses the system Python 3.11+ prerequisite already required by source preparation.
	python3 $(BR2_EXTERNAL_OET_PATH)/../tools/firmware/prepare_s543_media.py \
		--sdk $(@D) --inputs $(OET_S543_MEDIA_INPUTS) --build-root $(BUILD_DIR)
endef
OET_S543_MEDIA_POST_EXTRACT_HOOKS += OET_S543_MEDIA_PREPARE

$(eval $(kernel-module))
$(eval $(generic-package))
