// SPDX-License-Identifier: GPL-2.0
/*
 * oet_fb — Linux fbdev driver for the OET-213H 600x1024 panel through the
 * hi3516cv500 VO graphics layer 0 (GFX0).
 *
 * Origin and evidence
 * -------------------
 * The stock U-Boot initialises the DSI panel, the VO timing and the
 * backlight, then scans a 256x153 boot-logo surface at 0x94000040 through
 * GFX0.  kernel/oet_panel_color_test_v2.c proved on 2026-09-11 (evidence
 * analysis/openipc-panel-color-result-v2.json, user-validated full-panel
 * red/green/blue/white) that repointing GFX0 at a 600x1024 ARGB1555
 * buffer needs exactly nine data-register writes plus one g0_upd latch:
 *
 *   gfx_addr_l, gfx_addr_h, gfx_stride(low 16 bits), gfx_src_reso,
 *   gfx_ireso, g0_dfpos, g0_dlpos, g0_vfpos, g0_vlpos, then g0_upd |= 1.
 *
 * This driver turns that sequence into a framebuffer device:
 *
 *   - the same 15-word register snapshot guard before any write (strict=1);
 *   - the same guarded write / readback / latch-poll helpers, verbatim;
 *   - a coherent DMA surface of one or two panel frames (buffers=1|2);
 *   - fb_pan_display() flips between frames by rewriting only gfx_addr and
 *     latching, which gives tear-free double buffering for LVGL;
 *   - on unload the nine saved words are restored and the latch triggered,
 *     exactly like the colour test's restore path;
 *   - a guard mismatch forbids every further MMIO write (fault latch) and
 *     pins the module so the scanned-out buffer is never freed under VO.
 *
 * Pixel format
 * ------------
 * The validated path never writes gfx_src_info (0x49 = ARGB1555 enabled).
 * The default format therefore stays ARGB1555: bit 15 must be SET for an
 * opaque pixel.  format=rgb565 / format=argb8888 additionally write the
 * low byte (ifmt[7:0]) of gfx_src_info with the DOCUMENTED SDK codes
 * 0x42 / 0x68 (vendor hifb.ko HAL_LAYER_GetLayerDataFmt, DV300 guide
 * table).  Those two variants extend the validated write set by ONE
 * register and are HYPOTHESIS until physically observed; the driver keeps
 * them behind an explicit module parameter for that reason.
 *
 * Hardware safety
 * ---------------
 * Only GFX0 geometry/address/format words inside the VOU window are ever
 * written.  No MIPI, panel, backlight, GPIO, clock or reset register is
 * touched.  Everything is undone by unload or by a power cycle; the stock
 * U-Boot re-initialises the display on every boot.
 */
#include <linux/delay.h>
#include <linux/dma-mapping.h>
#include <linux/errno.h>
#include <linux/fb.h>
#include <linux/init.h>
#include <linux/io.h>
#include <linux/ioport.h>
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/moduleparam.h>
#include <linux/mutex.h>
#include <linux/string.h>
#include <linux/types.h>

#include <asm/byteorder.h>
#include "oet_boot_logo.h"

#define OET_WIDTH             600U
#define OET_HEIGHT            1024U
#define OET_MAX_BUFFERS       2U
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
#define OET_REGUP_POLLS       250U
#define OET_REGUP_DELAY_MIN_US 500U
#define OET_REGUP_DELAY_MAX_US 1000U

/* DOCUMENTED SDK ifmt[7:0] codes; only 0x49 is physically validated here. */
#define OET_IFMT_RGB565       0x42U
#define OET_IFMT_ARGB1555     0x49U
#define OET_IFMT_ARGB8888     0x68U
#define OET_IFMT_MASK         0x000000ffU

enum oet_format {
	OET_FMT_ARGB1555,
	OET_FMT_RGB565,
	OET_FMT_ARGB8888,
};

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

/* The nine words changed by the validated SDK-derived GFX0 operation. */
static const u32 oet_data_offsets[] = {
	OET_GFX_ADDR_L, OET_GFX_ADDR_H, OET_GFX_STRIDE, OET_GFX_SRC_RESO,
	OET_GFX_IRESO, OET_G0_DFPOS, OET_G0_DLPOS, OET_G0_VFPOS,
	OET_G0_VLPOS,
};

/* Module parameters */
static bool strict = true;
module_param(strict, bool, 0444);
MODULE_PARM_DESC(strict, "Require the exact 15-word observed GFX0 snapshot before writing (default 1)");

static unsigned int buffers = 2;
module_param(buffers, uint, 0444);
MODULE_PARM_DESC(buffers, "Panel frames in the surface, 1 or 2 (default 2, enables pan flip)");

static char *format = "argb1555";
module_param(format, charp, 0444);
MODULE_PARM_DESC(format, "argb1555 (validated) | rgb565 | argb8888 (documented, unvalidated)");

static bool pattern;
module_param(pattern, bool, 0444);
MODULE_PARM_DESC(pattern, "Draw colour bars in frame 0 at load for visual checks (default 0 = opaque black)");
static bool splash;
module_param(splash, bool, 0444);
MODULE_PARM_DESC(splash, "Show official OpenIPC logo on white at load (pattern takes precedence)");

/* Driver state */
static struct oet_fb {
	struct mutex lock;
	void *cpu;
	dma_addr_t dma;
	size_t frame_bytes;
	size_t bytes;
	unsigned int pitch;
	unsigned int bpp;
	enum oet_format fmt;
	void __iomem *vou;
	struct fb_info *info;
	u32 expected[ARRAY_SIZE(oet_snapshot)];
	u32 saved[ARRAY_SIZE(oet_data_offsets)];
	u32 saved_src_info;
	bool programmed;
	bool fault;
	u32 pseudo_palette[16];
} oet;

static u32 oet_read(u32 offset)
{
	return readl(oet.vou + offset);
}

static void oet_write(u32 offset, u32 value)
{
	writel(value, oet.vou + offset);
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

/* Verbatim guard from the validated colour test. */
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

/* Verbatim latch from the validated colour test. */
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
		/* Process context: leave the CPU while allowing a frame-scale latch. */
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

/*
 * Optional, unvalidated extension: change only ifmt[7:0] of gfx_src_info.
 * Enable, compression and every other bit are preserved from the snapshot.
 */
static bool oet_program_format(u32 ifmt, u32 expected[ARRAY_SIZE(oet_snapshot)])
{
	int index = oet_snapshot_index(OET_GFX_SRC_INFO);

	if (index < 0)
		return false;
	return oet_guarded_write(OET_GFX_SRC_INFO,
				 (expected[index] & ~OET_IFMT_MASK) | (ifmt & OET_IFMT_MASK),
				 expected);
}

/* Address-only flip used by pan: low half first, then high half, then latch. */
static bool oet_program_address(dma_addr_t addr, u32 expected[ARRAY_SIZE(oet_snapshot)])
{
	if (!oet_guarded_write(OET_GFX_ADDR_L, lower_32_bits(addr), expected) ||
	    !oet_guarded_write(OET_GFX_ADDR_H, upper_32_bits(addr), expected))
		return false;
	return oet_trigger_regup(expected);
}

/* A guard mismatch permits no further MMIO writes; recovery is external. */
static void oet_enter_fault(const char *stage)
{
	if (!oet.fault) {
		oet.fault = true;
		__module_get(THIS_MODULE); /* keep the scanned buffer alive */
	}
	pr_err("OET_FB_FAIL stage=%s programmed=%u\n", stage, oet.programmed ? 1U : 0U);
}

/* ---- surface helpers ------------------------------------------------- */

static u32 oet_pack(u32 r8, u32 g8, u32 b8)
{
	switch (oet.fmt) {
	case OET_FMT_RGB565:
		return ((r8 >> 3) << 11) | ((g8 >> 2) << 5) | (b8 >> 3);
	case OET_FMT_ARGB8888:
		return 0xff000000U | (r8 << 16) | (g8 << 8) | b8;
	case OET_FMT_ARGB1555:
	default:
		return 0x8000U | ((r8 >> 3) << 10) | ((g8 >> 3) << 5) | (b8 >> 3);
	}
}

static void oet_fill_rows(unsigned int frame, unsigned int y0, unsigned int y1, u32 pixel)
{
	u8 *base = (u8 *)oet.cpu + (size_t)frame * oet.frame_bytes;
	unsigned int x, y;

	for (y = y0; y < y1; y++) {
		u8 *row = base + (size_t)y * oet.pitch;

		if (oet.bpp == 4) {
			__le32 *p = (__le32 *)row;

			for (x = 0; x < OET_WIDTH; x++)
				p[x] = cpu_to_le32(pixel);
		} else {
			__le16 *p = (__le16 *)row;

			for (x = 0; x < OET_WIDTH; x++)
				p[x] = cpu_to_le16((u16)pixel);
		}
	}
}

static void oet_draw_initial(void)
{
	static const u8 bars[8][3] = {
		{ 255, 255, 255 }, { 255, 255, 0 }, { 0, 255, 255 }, { 0, 255, 0 },
		{ 255, 0, 255 }, { 255, 0, 0 }, { 0, 0, 255 }, { 0, 0, 0 },
	};
	unsigned int f, i;

	for (f = 0; f < buffers; f++)
		oet_fill_rows(f, 0, OET_HEIGHT, oet_pack(0, 0, 0));
	if (pattern) {
		for (i = 0; i < 8; i++)
			oet_fill_rows(0, i * (OET_HEIGHT / 8), (i + 1) * (OET_HEIGHT / 8),
				      oet_pack(bars[i][0], bars[i][1], bars[i][2]));
	} else if (splash) {
		unsigned int x, y;
		const unsigned int left = (OET_WIDTH - 2 * OET_LOGO_WIDTH) / 2;
		const unsigned int top = (OET_HEIGHT - 2 * OET_LOGO_HEIGHT) / 2;
		u32 black = oet_pack(0, 0, 0);

		for (f = 0; f < buffers; f++) {
			u8 *base = (u8 *)oet.cpu + f * oet.frame_bytes;

			oet_fill_rows(f, 0, OET_HEIGHT, oet_pack(255, 255, 255));
			for (y = 0; y < 2 * OET_LOGO_HEIGHT; y++) {
				u8 *row = base + (top + y) * oet.pitch;

				for (x = 0; x < 2 * OET_LOGO_WIDTH; x++) {
					unsigned int bit = (y / 2) * OET_LOGO_WIDTH + x / 2;

					if (!(oet_logo_bits[bit / 8] & (0x80 >> (bit % 8))))
						continue;
					if (oet.bpp == 4)
						((__le32 *)row)[left + x] = cpu_to_le32(black);
					else
						((__le16 *)row)[left + x] = cpu_to_le16((u16)black);
				}
			}
		}
	}
	wmb();
}

/* ---- fbdev operations ------------------------------------------------ */

static void oet_set_bitfields(struct fb_var_screeninfo *var)
{
	memset(&var->red, 0, sizeof(var->red));
	memset(&var->green, 0, sizeof(var->green));
	memset(&var->blue, 0, sizeof(var->blue));
	memset(&var->transp, 0, sizeof(var->transp));
	switch (oet.fmt) {
	case OET_FMT_RGB565:
		var->bits_per_pixel = 16;
		var->red.offset = 11;   var->red.length = 5;
		var->green.offset = 5;  var->green.length = 6;
		var->blue.offset = 0;   var->blue.length = 5;
		break;
	case OET_FMT_ARGB8888:
		var->bits_per_pixel = 32;
		var->transp.offset = 24; var->transp.length = 8;
		var->red.offset = 16;   var->red.length = 8;
		var->green.offset = 8;  var->green.length = 8;
		var->blue.offset = 0;   var->blue.length = 8;
		break;
	case OET_FMT_ARGB1555:
	default:
		var->bits_per_pixel = 16;
		var->transp.offset = 15; var->transp.length = 1;
		var->red.offset = 10;   var->red.length = 5;
		var->green.offset = 5;  var->green.length = 5;
		var->blue.offset = 0;   var->blue.length = 5;
		break;
	}
}

static int oet_fb_check_var(struct fb_var_screeninfo *var, struct fb_info *info)
{
	/* The panel geometry is fixed by U-Boot; only our own mode is accepted. */
	if (var->xres != OET_WIDTH || var->yres != OET_HEIGHT)
		return -EINVAL;
	if (var->bits_per_pixel != oet.bpp * 8)
		return -EINVAL;
	var->xres_virtual = OET_WIDTH;
	var->yres_virtual = OET_HEIGHT * buffers;
	var->xoffset = 0;
	if (var->yoffset > var->yres_virtual - OET_HEIGHT)
		return -EINVAL;
	var->grayscale = 0;
	var->nonstd = 0;
	oet_set_bitfields(var);
	return 0;
}

static int oet_fb_set_par(struct fb_info *info)
{
	return 0; /* nothing to program: mode is fixed */
}

static int oet_fb_setcolreg(unsigned int regno, unsigned int red, unsigned int green,
			    unsigned int blue, unsigned int transp, struct fb_info *info)
{
	u32 *pal = info->pseudo_palette;

	if (regno >= 16)
		return -EINVAL;
	/* fb core passes 16-bit components. */
	pal[regno] = oet_pack(red >> 8, green >> 8, blue >> 8);
	return 0;
}

static int oet_fb_pan_display(struct fb_var_screeninfo *var, struct fb_info *info)
{
	dma_addr_t addr;
	int ret = 0;

	if (var->xoffset != 0 || var->yoffset > OET_HEIGHT * buffers - OET_HEIGHT)
		return -EINVAL;

	mutex_lock(&oet.lock);
	if (oet.fault || !oet.programmed) {
		ret = -EIO;
		goto out;
	}
	addr = oet.dma + (dma_addr_t)var->yoffset * oet.pitch;
	if (!oet_program_address(addr, oet.expected)) {
		oet_enter_fault("pan");
		ret = -EIO;
		goto out;
	}
	info->var.yoffset = var->yoffset;
	info->var.xoffset = 0;
out:
	mutex_unlock(&oet.lock);
	return ret;
}

static struct fb_ops oet_fb_ops = {
	.owner          = THIS_MODULE,
	.fb_check_var   = oet_fb_check_var,
	.fb_set_par     = oet_fb_set_par,
	.fb_setcolreg   = oet_fb_setcolreg,
	.fb_pan_display = oet_fb_pan_display,
	.fb_fillrect    = cfb_fillrect,
	.fb_copyarea    = cfb_copyarea,
	.fb_imageblit   = cfb_imageblit,
	/* fb_read/fb_write/fb_mmap: fbmem defaults over screen_base/smem_start */
};

/* ---- init / exit ----------------------------------------------------- */

static int oet_parse_format(void)
{
	if (!strcmp(format, "argb1555")) {
		oet.fmt = OET_FMT_ARGB1555;
		oet.bpp = 2;
	} else if (!strcmp(format, "rgb565")) {
		oet.fmt = OET_FMT_RGB565;
		oet.bpp = 2;
	} else if (!strcmp(format, "argb8888")) {
		oet.fmt = OET_FMT_ARGB8888;
		oet.bpp = 4;
	} else {
		pr_err("oet_fb: unknown format '%s'\n", format);
		return -EINVAL;
	}
	return 0;
}

static u32 oet_ifmt(void)
{
	switch (oet.fmt) {
	case OET_FMT_RGB565:   return OET_IFMT_RGB565;
	case OET_FMT_ARGB8888: return OET_IFMT_ARGB8888;
	default:               return OET_IFMT_ARGB1555;
	}
}

static int oet_program_initial(void)
{
	u32 target[ARRAY_SIZE(oet_data_offsets)];
	unsigned int i;
	int index;

	/* Snapshot: strict = the exact observed words; else observed live values. */
	for (i = 0; i < ARRAY_SIZE(oet_snapshot); i++)
		oet.expected[i] = strict ? oet_snapshot[i].initial
					 : oet_read(oet_snapshot[i].offset);
	/* Second observed stock boot state (PCB B, 2026-09-21). Only the
	 * saved logo address differs; retain all other strict snapshot checks.
	 * We never map that old surface, and restore its exact address on exit.
	 */
	index = oet_snapshot_index(OET_GFX_ADDR_L);
	if (strict && oet_read(OET_GFX_ADDR_L) == 0xa0000040U)
		oet.expected[index] = 0xa0000040U;
	if (strict && !oet_snapshot_matches(oet.expected)) {
		for (i = 0; i < ARRAY_SIZE(oet_snapshot); i++)
			pr_err("oet_fb: snapshot[%u] off=0x%05x expected=0x%08x live=0x%08x\n",
			       i, oet_snapshot[i].offset, oet.expected[i],
			       oet_read(oet_snapshot[i].offset));
		return -ENODEV;
	}
	/* Non-strict still requires an enabled ARGB1555 layer and an idle latch. */
	index = oet_snapshot_index(OET_GFX_SRC_INFO);
	if ((oet.expected[index] & OET_IFMT_MASK) != OET_IFMT_ARGB1555)
		return -ENODEV;
	oet.saved_src_info = oet.expected[index];
	index = oet_snapshot_index(OET_G0_UPD);
	if (oet.expected[index] & 1U)
		return -EBUSY;
	if (!strict)
		for (i = 0; i < ARRAY_SIZE(oet_snapshot); i++)
			pr_info("oet_fb: live[%u] off=0x%05x value=0x%08x\n", i,
				oet_snapshot[i].offset, oet.expected[i]);

	/* The guard makes these the observed values; do not sample MMIO again. */
	for (i = 0; i < ARRAY_SIZE(oet_data_offsets); i++)
		oet.saved[i] = oet.expected[oet_snapshot_index(oet_data_offsets[i])];

	target[0] = lower_32_bits(oet.dma);
	target[1] = upper_32_bits(oet.dma);
	target[2] = oet.pitch >> 4; /* SDK stores pitch / 16 */
	target[3] = OET_FULL_RESO;
	target[4] = OET_FULL_RESO;
	target[5] = OET_FULL_ORIGIN;
	target[6] = OET_FULL_RESO;
	target[7] = OET_FULL_ORIGIN;
	target[8] = OET_FULL_RESO;

	if (oet.fmt != OET_FMT_ARGB1555 &&
	    !oet_program_format(oet_ifmt(), oet.expected)) {
		oet_enter_fault("format");
		return -EIO;
	}
	if (!oet_program_data(target, oet.expected)) {
		oet_enter_fault("apply-regup");
		return -EIO;
	}
	oet.programmed = true;
	return 0;
}

static void oet_restore(void)
{
	if (oet.fault || !oet.programmed)
		return;
	if (!oet_program_data(oet.saved, oet.expected)) {
		oet_enter_fault("restore");
		return;
	}
	if (oet.fmt != OET_FMT_ARGB1555 &&
	    !oet_program_format(oet.saved_src_info, oet.expected)) {
		oet_enter_fault("restore-format");
		return;
	}
	/* The format word is not latched by the data path; latch it explicitly. */
	if (oet.fmt != OET_FMT_ARGB1555 && !oet_trigger_regup(oet.expected)) {
		oet_enter_fault("restore-regup");
		return;
	}
	oet.programmed = false;
	pr_info("OET_FB_RESTORED restored=1\n");
}

static int __init oet_fb_init(void)
{
	struct fb_info *info;
	u64 dma_start, dma_end;
	int ret;

	mutex_init(&oet.lock);
	ret = oet_parse_format();
	if (ret)
		return ret;
	if (buffers < 1 || buffers > OET_MAX_BUFFERS) {
		pr_err("oet_fb: buffers must be 1..%u\n", OET_MAX_BUFFERS);
		return -EINVAL;
	}
	oet.pitch = OET_WIDTH * oet.bpp;             /* 1200 or 2400: 16-byte multiples */
	oet.frame_bytes = (size_t)oet.pitch * OET_HEIGHT;
	oet.bytes = oet.frame_bytes * buffers;

	/* Same allocator and range guard as the validated colour test. */
	oet.cpu = dma_alloc_coherent(NULL, oet.bytes, &oet.dma, GFP_KERNEL);
	if (!oet.cpu)
		return -ENOMEM;
	dma_start = (u64)oet.dma;
	dma_end = dma_start + (u64)oet.bytes;
	pr_info("OET_FB_DMA addr=%pad bytes=%zu frames=%u pitch=%u format=%s\n",
		&oet.dma, oet.bytes, buffers, oet.pitch, format);
	if ((dma_start & 0xfULL) || dma_start > U32_MAX || dma_end < dma_start ||
	    dma_start < OET_DMA_MIN || dma_end > OET_DMA_MAX) {
		pr_err("OET_FB_FAIL stage=dma-range\n");
		ret = -ERANGE;
		goto err_free;
	}

	if (!request_mem_region(OET_VOU_BASE, OET_VOU_WINDOW, "oet_fb")) {
		pr_err("OET_FB_FAIL stage=vou-region (another GFX0 owner loaded?)\n");
		ret = -EBUSY;
		goto err_free;
	}
	oet.vou = ioremap(OET_VOU_BASE, OET_VOU_WINDOW);
	if (!oet.vou) {
		pr_err("OET_FB_FAIL stage=vou-map\n");
		ret = -ENOMEM;
		goto err_region;
	}

	/* Fill before repointing so the first scanned frame is never garbage. */
	oet_draw_initial();

	mutex_lock(&oet.lock);
	ret = oet_program_initial();
	mutex_unlock(&oet.lock);
	if (ret)
		goto err_unmap;

	info = framebuffer_alloc(0, NULL);
	if (!info) {
		ret = -ENOMEM;
		goto err_restore;
	}
	info->fbops = &oet_fb_ops;
	info->flags = FBINFO_DEFAULT | FBINFO_HWACCEL_YPAN;
	info->pseudo_palette = oet.pseudo_palette;
	info->screen_base = oet.cpu;
	info->screen_size = oet.bytes;

	strlcpy(info->fix.id, "oet_fb", sizeof(info->fix.id));
	info->fix.type = FB_TYPE_PACKED_PIXELS;
	info->fix.visual = FB_VISUAL_TRUECOLOR;
	info->fix.accel = FB_ACCEL_NONE;
	info->fix.smem_start = (unsigned long)oet.dma;
	info->fix.smem_len = oet.bytes;
	info->fix.line_length = oet.pitch;
	info->fix.xpanstep = 0;
	info->fix.ypanstep = 1;
	info->fix.ywrapstep = 0;

	info->var.xres = OET_WIDTH;
	info->var.yres = OET_HEIGHT;
	info->var.xres_virtual = OET_WIDTH;
	info->var.yres_virtual = OET_HEIGHT * buffers;
	info->var.height = -1;
	info->var.width = -1;
	info->var.activate = FB_ACTIVATE_NOW;
	info->var.vmode = FB_VMODE_NONINTERLACED;
	oet_set_bitfields(&info->var);

	ret = register_framebuffer(info);
	if (ret) {
		pr_err("OET_FB_FAIL stage=register err=%d\n", ret);
		goto err_release;
	}
	oet.info = info;
	pr_info("OET_FB_READY fb%d addr=%pad %ux%u pitch=%u frames=%u format=%s\n",
		info->node, &oet.dma, OET_WIDTH, OET_HEIGHT, oet.pitch, buffers, format);
	return 0;

err_release:
	framebuffer_release(info);
err_restore:
	mutex_lock(&oet.lock);
	oet_restore();
	mutex_unlock(&oet.lock);
err_unmap:
	if (oet.fault)
		return 0; /* fault latch: stay loaded and pinned; buffer/mappings kept */
	iounmap(oet.vou);
	oet.vou = NULL;
err_region:
	release_mem_region(OET_VOU_BASE, OET_VOU_WINDOW);
err_free:
	dma_free_coherent(NULL, oet.bytes, oet.cpu, oet.dma);
	oet.cpu = NULL;
	return ret;
}

static void __exit oet_fb_exit(void)
{
	if (oet.info) {
		unregister_framebuffer(oet.info);
		framebuffer_release(oet.info);
		oet.info = NULL;
	}
	mutex_lock(&oet.lock);
	oet_restore();
	mutex_unlock(&oet.lock);
	if (oet.fault)
		return; /* unreachable in practice: the fault latch holds a module ref */
	iounmap(oet.vou);
	release_mem_region(OET_VOU_BASE, OET_VOU_WINDOW);
	dma_free_coherent(NULL, oet.bytes, oet.cpu, oet.dma);
}

module_init(oet_fb_init);
module_exit(oet_fb_exit);

MODULE_DESCRIPTION("OET-213H 600x1024 fbdev over VO GFX0 (validated repoint sequence)");
MODULE_LICENSE("GPL");
