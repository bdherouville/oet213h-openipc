// SPDX-License-Identifier: GPL-2.0
/*
 * Experimental allocation-only framebuffer candidate.
 *
 * The prepared native 4.9 ARM tree permits a NULL device here: its
 * arch/arm/mm/dma-mapping.c get_coherent_dma_mask() uses DMA_BIT_MASK(32)
 * for NULL.  Its __dma_alloc() returns a CPU-visible allocation mapping and
 * derives the NULL-device DMA address through pfn_to_dma(NULL, ...), which
 * uses __pfn_to_bus().  The same tree has CONFIG_DMA_API_DEBUG disabled.
 * These source facts make this a bounded allocator experiment; they do not
 * establish scanout ownership or any relationship between the returned DMA
 * address and display hardware.
 */
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/types.h>
#include <linux/dma-mapping.h>
#include <linux/errno.h>
#include <linux/init.h>

#include <asm/byteorder.h>

#define OET_FB_WIDTH          600U
#define OET_FB_HEIGHT         1024U
#define OET_FB_BYTES_PER_PIXEL 2U
#define OET_FB_PITCH          (OET_FB_WIDTH * OET_FB_BYTES_PER_PIXEL)
#define OET_FB_BYTES          (OET_FB_PITCH * OET_FB_HEIGHT)
#define OET_FB_DMA_MIN        0x80000000ULL
#define OET_FB_DMA_MAX        0x90000000ULL

static const u16 oet_fb_bars[] __initconst = {
	0x8000, /* opaque black */
	0xfc00, /* opaque red */
	0x83e0, /* opaque green */
	0x801f, /* opaque blue */
	0xffe0, /* opaque yellow */
	0xfc1f, /* opaque magenta */
	0x83ff, /* opaque cyan */
	0xffff, /* opaque white */
};

static u16 __init oet_fb_color(unsigned int x)
{
	return oet_fb_bars[(x * ARRAY_SIZE(oet_fb_bars)) / OET_FB_WIDTH];
}

static void __init oet_fb_fill_pattern(void *cpu)
{
	__le16 *pixels = cpu;
	unsigned int x;
	unsigned int y;

	for (y = 0; y < OET_FB_HEIGHT; y++) {
		for (x = 0; x < OET_FB_WIDTH; x++) {
			u16 pixel = oet_fb_color(x);

			if (!x || !y || x == OET_FB_WIDTH - 1 ||
			    y == OET_FB_HEIGHT - 1)
				pixel = 0xffff;
			pixels[y * OET_FB_WIDTH + x] = cpu_to_le16(pixel);
		}
	}
}

static int __init oet_ram_framebuffer_init(void)
{
	void *cpu;
	dma_addr_t dma;
	u64 dma_start;
	u64 dma_end;

	cpu = dma_alloc_coherent(NULL, OET_FB_BYTES, &dma, GFP_KERNEL);
	if (!cpu)
		return -ENOMEM;

	dma_start = (u64)dma;
	dma_end = dma_start + (u64)OET_FB_BYTES;
	if ((dma_start & 0xfULL) || dma_start > U32_MAX ||
	    dma_end < dma_start ||
	    dma_start < OET_FB_DMA_MIN || dma_end > OET_FB_DMA_MAX) {
		dma_free_coherent(NULL, OET_FB_BYTES, cpu, dma);
		return -ERANGE;
	}

	oet_fb_fill_pattern(cpu);
	wmb();
	pr_info("oet_ram_framebuffer: addr=%pad bytes=1228800 width=600 height=1024 pitch=1200 format=ARGB1555 marker=OET_RAM_FRAMEBUFFER_READY\n",
		&dma);
	return 0;
}

module_init(oet_ram_framebuffer_init);

MODULE_DESCRIPTION("OET-213H experimental coherent ARGB1555 framebuffer allocation");
MODULE_LICENSE("GPL");
