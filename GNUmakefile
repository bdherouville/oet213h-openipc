# GNU make reads GNUmakefile before Makefile: the OET-213H recipe lives here so that Makefile stays
# byte-for-byte upstream OpenIPC. Every other board, and `make list`, falls through to Makefile.
ifneq ($(filter oet213h%,$(BOARD)),)
# OET-213H builds offline through its own tools: br-ext-oet213h/configs/*.in is a template
# filled from the pinned cache, not a defconfig. Kernel and modules, then the RAM-bootable uImage.
TIMER := $(shell date +%s)
OET_OUT := $(PWD)/build/oet213h-$(TIMER)
# configure_platform.py refuses more than 8 jobs.
OET_JOBS := $(shell n=$$(nproc); echo $$((n < 8 ? n : 8)))
.DEFAULT_GOAL := oet213h
oet213h:
	python3 contrib/oet213h/configure_platform.py --output $(OET_OUT)-platform --execute --build --jobs $(OET_JOBS) \
		--cargo $$(rustc --print sysroot)/bin/cargo
	python3 contrib/oet213h/build_ram_admission.py --platform $(OET_OUT)-platform \
		--reference-rootfs $(PWD)/build/oet213h-reference-rootfs.cpio --output $(OET_OUT)-ram --execute
	@echo "image: $(OET_OUT)-ram/images/uImage"
else
include Makefile
endif
