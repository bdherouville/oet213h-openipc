// SPDX-License-Identifier: GPL-2.0
/*
 * Bounded OET-213H GFX0 full-panel colour test.
 *
 * This module is deliberately pinned and has no userspace control surface.
 * Its resident worker first requires the exact 15-word native graphics
 * snapshot captured for image 1f1d319c.  It changes only the nine GFX0 data
 * registers used by the hi3516cv500 HIFB SDK sequence, then separately
 * triggers g0_upd.regup.  Format, crop, alpha, enable and compression state
 * are guards only and are never written.
 */
#include <linux/delay.h>
#include <linux/dma-mapping.h>
#include <linux/errno.h>
#include <linux/init.h>
#include <linux/io.h>
#include <linux/ioport.h>
#include <linux/kernel.h>
#include <linux/kthread.h>
#include <linux/module.h>
#include <linux/sched.h>
#include <linux/types.h>

#include <asm/byteorder.h>

#define OET_WIDTH             600U
#define OET_HEIGHT            1024U
#define OET_BPP               2U
#define OET_PITCH             (OET_WIDTH * OET_BPP)
#define OET_BYTES             (OET_PITCH * OET_HEIGHT)
#define OET_DMA_MIN           0x80000000ULL
#define OET_DMA_MAX           0x94000000ULL

#define OET_VOU_BASE          0x11440000UL
#define OET_VOU_WINDOW        0x00011000UL /* through GFX0 stride at 0x10e60 */

#define OET_G0_CTRL           0x7000U
#define OET_G0_UPD            0x7004U
#define OET_G0_DFPOS          0x7080U
#define OET_G0_DLPOS          0x7084U
#define OET_G0_VFPOS          0x7088U
#define OET_G0_VLPOS          0x708cU
#define OET_GFX_OUT_CTRL      0x10e08U
#define OET_GFX_PALPHA        0x10e28U
#define OET_GFX_SRC_INFO      0x10e40U
#define OET_GFX_SRC_RESO      0x10e44U
#define OET_GFX_SRC_CROP      0x10e48U
#define OET_GFX_IRESO         0x10e4cU
#define OET_GFX_ADDR_H        0x10e50U
#define OET_GFX_ADDR_L        0x10e54U
#define OET_GFX_STRIDE        0x10e60U

#define OET_FULL_RESO         0x03ff0257U /* (height - 1) << 16 | (width - 1) */
#define OET_FULL_ORIGIN       0x00000000U
#define OET_STRIDE_UNITS      (OET_PITCH >> 4) /* SDK stores pitch / 16 */
#define OET_REGUP_POLLS       250U
#define OET_REGUP_DELAY_MIN_US 500U
#define OET_REGUP_DELAY_MAX_US 1000U

struct oet_reg_word {
	u32 offset;
	u32 initial;
};

/* Exact, stable 15-word OBSERVED native snapshot; order is capture order. */
static const struct oet_reg_word oet_snapshot[] = {
	{ OET_G0_CTRL,      0xc00000ffU },
	{ OET_G0_UPD,       0x00000000U },
	{ OET_G0_DFPOS,     0x01b400acU },
	{ OET_G0_DLPOS,     0x024c01abU },
	{ OET_G0_VFPOS,     0x01b400acU },
	{ OET_G0_VLPOS,     0x024c01abU },
	{ OET_GFX_OUT_CTRL, 0x00000303U },
	{ OET_GFX_PALPHA,   0x0000ffffU },
	{ OET_GFX_SRC_INFO, 0x00000049U }, /* enabled ARGB1555 */
	{ OET_GFX_SRC_RESO, 0x009800ffU },
	{ OET_GFX_SRC_CROP, 0x00000000U },
	{ OET_GFX_IRESO,    0x009800ffU },
	{ OET_GFX_ADDR_H,   0x00000000U },
	{ OET_GFX_ADDR_L,   0x94000040U },
	{ OET_GFX_STRIDE,   0x00000020U },
};

/* The only nine words changed by the SDK-derived GFX0 operation. */
static const u32 oet_data_offsets[] = {
	OET_GFX_ADDR_L, OET_GFX_ADDR_H, OET_GFX_STRIDE, OET_GFX_SRC_RESO,
	OET_GFX_IRESO, OET_G0_DFPOS, OET_G0_DLPOS, OET_G0_VFPOS,
	OET_G0_VLPOS,
};

static void *oet_cpu;
static dma_addr_t oet_dma;
static void __iomem *oet_vou;
static struct task_struct *oet_worker_task;

static u32 oet_read(u32 offset)
{
	return readl(oet_vou + offset);
}

static void oet_write(u32 offset, u32 value)
{
	writel(value, oet_vou + offset);
}

static bool oet_snapshot_matches(const u32 expected[ARRAY_SIZE(oet_snapshot)])
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(oet_snapshot); i++) {
		if (oet_read(oet_snapshot[i].offset) != expected[i])
			return false;
	}
	return true;
}

static int oet_snapshot_index(u32 offset)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(oet_snapshot); i++)
		if (oet_snapshot[i].offset == offset)
			return i;
	return -EINVAL;
}

static bool oet_guarded_write(u32 offset, u32 value,
			      u32 expected[ARRAY_SIZE(oet_snapshot)])
{
	int index = oet_snapshot_index(offset);

	if (index < 0 || !oet_snapshot_matches(expected))
		return false;
	/* Recheck the target word immediately before its irreversible write. */
	if (oet_read(offset) != expected[index])
		return false;
	oet_write(offset, value);
	expected[index] = value;
	if (oet_read(offset) != value)
		return false;
	return oet_snapshot_matches(expected);
}

static bool oet_trigger_regup(u32 expected[ARRAY_SIZE(oet_snapshot)])
{
	unsigned int i;
	int index = oet_snapshot_index(OET_G0_UPD);
	u32 old;

	if (index < 0 || !oet_snapshot_matches(expected))
		return false;
	old = expected[index];
	if (old & 1U)
		return false;
	if (oet_read(OET_G0_UPD) != old)
		return false;
	oet_write(OET_G0_UPD, old | 1U); /* SDK is a read-modify-write trigger. */
	for (i = 0; i < OET_REGUP_POLLS; i++) {
		u32 value = oet_read(OET_G0_UPD);

		/* Self-clear may race this read; reserved bits must never drift. */
		if ((value & ~1U) != (old & ~1U))
			return false;
		if (!(value & 1U))
			return oet_snapshot_matches(expected);
		/* Worker context: leave the CPU while allowing a frame-scale latch. */
		usleep_range(OET_REGUP_DELAY_MIN_US, OET_REGUP_DELAY_MAX_US);
	}
	return false;
}

/* Complete GFX0 sequence: address, stride, source/input size, both rectangles. */
static bool oet_program_data(const u32 values[ARRAY_SIZE(oet_data_offsets)],
			     u32 expected[ARRAY_SIZE(oet_snapshot)])
{
	unsigned int i;
	int stride_index = oet_snapshot_index(OET_GFX_STRIDE);

	/* hi3516cv500 HAL writes the address low half before the high half. */
	if (!oet_guarded_write(OET_GFX_ADDR_L, values[0], expected) ||
	    !oet_guarded_write(OET_GFX_ADDR_H, values[1], expected))
		return false;

	/* HAL changes only surface_stride's low 16 bits; never adopt a reread. */
	if (stride_index < 0 || !oet_guarded_write(OET_GFX_STRIDE,
		(expected[stride_index] & 0xffff0000U) | (values[2] & 0xffffU),
		expected))
		return false;

	for (i = 3; i < ARRAY_SIZE(oet_data_offsets); i++)
		if (!oet_guarded_write(oet_data_offsets[i], values[i], expected))
			return false;

	return oet_trigger_regup(expected);
}

static void oet_fill(u16 color)
{
	__le16 *pixels = oet_cpu;
	unsigned int i;

	for (i = 0; i < OET_WIDTH * OET_HEIGHT; i++)
		pixels[i] = cpu_to_le16(color);
	wmb();
}

static int oet_panel_color_worker(void *unused)
{
	u32 saved[ARRAY_SIZE(oet_data_offsets)];
	u32 target[ARRAY_SIZE(oet_data_offsets)];
	u32 expected[ARRAY_SIZE(oet_snapshot)];
	unsigned int i;
	int snapshot_index;
	bool restored = false;
	const char *failure = NULL;
	static const struct {
		const char *name;
		u16 color;
	} colors[] = {
		{ "red", 0xfc00U },
		{ "green", 0x83e0U },
		{ "blue", 0x801fU },
		{ "white", 0xffffU },
	};

	(void)unused;
	for (i = 0; i < ARRAY_SIZE(oet_snapshot); i++)
		expected[i] = oet_snapshot[i].initial;
	if (!oet_snapshot_matches(expected)) {
		pr_err("OET_PANEL_COLOR_FAIL stage=preflight restored=0\n");
		return 0;
	}
	/* The guard makes these the observed values; do not sample MMIO again. */
	for (i = 0; i < ARRAY_SIZE(oet_data_offsets); i++) {
		snapshot_index = oet_snapshot_index(oet_data_offsets[i]);
		if (snapshot_index < 0) {
			pr_err("OET_PANEL_COLOR_FAIL stage=internal restored=0\n");
			return 0;
		}
		saved[i] = oet_snapshot[snapshot_index].initial;
	}

	target[0] = lower_32_bits(oet_dma);
	target[1] = upper_32_bits(oet_dma);
	target[2] = OET_STRIDE_UNITS;
	target[3] = OET_FULL_RESO;
	target[4] = OET_FULL_RESO;
	target[5] = OET_FULL_ORIGIN;
	target[6] = OET_FULL_RESO;
	target[7] = OET_FULL_ORIGIN;
	target[8] = OET_FULL_RESO;

	/* First DMA frame is red; the same resident mapping supplies every colour. */
	oet_fill(colors[0].color);
	pr_info("OET_PANEL_COLOR_READY addr=%pad bytes=1228800\n", &oet_dma);
	if (!oet_program_data(target, expected)) {
		failure = "apply-regup";
		goto done;
	}

	for (i = 0; i < ARRAY_SIZE(colors); i++) {
		if (kthread_should_stop()) {
			failure = "stop";
			goto done;
		}
		if (!oet_snapshot_matches(expected)) {
			failure = "drift";
			goto done;
		}
		oet_fill(colors[i].color);
		pr_info("OET_PANEL_COLOR %s\n", colors[i].name);
		msleep(3000);
	}

/* A mismatch or timeout permits no further MMIO writes; recovery is external. */
	if (!oet_program_data(saved, expected)) {
		failure = "restore";
		goto done;
	}
	if (oet_snapshot_matches(expected))
		restored = true;

done:
	if (!failure && restored)
		pr_info("OET_PANEL_COLOR_DONE restored=1\n");
	else
		pr_err("OET_PANEL_COLOR_FAIL stage=%s restored=%u\n",
		       failure ? failure : "restore", restored ? 1U : 0U);
	return 0;
}

static int __init oet_panel_color_test_init(void)
{
	u64 dma_start;
	u64 dma_end;

	oet_cpu = dma_alloc_coherent(NULL, OET_BYTES, &oet_dma, GFP_KERNEL);
	if (!oet_cpu)
		return -ENOMEM;

	dma_start = (u64)oet_dma;
	dma_end = dma_start + (u64)OET_BYTES;
	pr_info("OET_PANEL_COLOR_DMA addr=%pad bytes=1228800\n", &oet_dma);
	if ((dma_start & 0xfULL) || dma_start > U32_MAX || dma_end < dma_start ||
	    dma_start < OET_DMA_MIN || dma_end > OET_DMA_MAX) {
		pr_err("OET_PANEL_COLOR_FAIL stage=dma-range restored=0\n");
		return -ERANGE;
	}

	if (!request_mem_region(OET_VOU_BASE, OET_VOU_WINDOW,
				"oet_panel_color_test")) {
		pr_err("OET_PANEL_COLOR_FAIL stage=vou-region restored=0\n");
		return -EBUSY;
	}
	oet_vou = ioremap(OET_VOU_BASE, OET_VOU_WINDOW);
	if (!oet_vou) {
		release_mem_region(OET_VOU_BASE, OET_VOU_WINDOW);
		pr_err("OET_PANEL_COLOR_FAIL stage=vou-map restored=0\n");
		return -ENOMEM;
	}

	/* Pin before wakeup; successful module loads intentionally have no exit. */
	__module_get(THIS_MODULE);
	oet_worker_task = kthread_run(oet_panel_color_worker, NULL,
				     "oet_panel_color_test");
	if (IS_ERR(oet_worker_task)) {
		int error = PTR_ERR(oet_worker_task);

		module_put(THIS_MODULE);
		oet_worker_task = NULL;
		iounmap(oet_vou);
		oet_vou = NULL;
		release_mem_region(OET_VOU_BASE, OET_VOU_WINDOW);
		pr_err("OET_PANEL_COLOR_FAIL stage=worker restored=0\n");
		return error;
	}

	/* No module_exit: the allocation remains pinned after any scanout attempt. */
	return 0;
}

module_init(oet_panel_color_test_init);

MODULE_DESCRIPTION("OET-213H bounded GFX0 full-panel ARGB1555 colour test");
MODULE_LICENSE("GPL");
