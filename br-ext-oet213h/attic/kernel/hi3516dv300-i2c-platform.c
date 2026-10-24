// SPDX-License-Identifier: GPL-2.0-only
/*
 * Diagnostic-only Linux adapter for the documented HiBVT I2C command engine.
 *
 * The controller registers and 50 MHz / 100 kHz setup are DOCUMENTED in
 * Hi3516DV300 User Guide 00B06.  The physical reset, pinmux and attached
 * devices are UNKNOWN; the compatible below is intentionally absent from the
 * active device tree until those evidence gates are satisfied.
 */
#include <linux/clk.h>
#include <linux/device.h>
#include <linux/delay.h>
#include <linux/i2c.h>
#include <linux/io.h>
#include <linux/ktime.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/property.h>
#include <linux/resource.h>
#include <linux/slab.h>
#include <linux/units.h>

#include "hi3516dv300-i2c-poll.h"

#define OET_HIBVT_MIN_RESOURCE_SIZE 0xecU
#define OET_HIBVT_DEADLINE_US       1000000U
#define OET_HIBVT_I2C3_BASE          0x120b3000U
#define OET_HIBVT_I2C0_BASE          0x120b0000U
#define OET_HIBVT_I2C0_RESOURCE_SIZE 0x1000U
#define OET_HIBVT_CTRL2              0xd4U
#define OET_HIBVT_FIFO_STAT          0xd8U
#define OET_HIBVT_CTRL1_IDLE_MASK    (OET_HIBVT_CTRL1_DMA_MASK | OET_HIBVT_CTRL1_START)
#define OET_HIBVT_CTRL2_RELEASE_MASK 0x11000100U
#define OET_HIBVT_CTRL2_RELEASE      0x11000000U
#define OET_HIBVT_CTRL2_INPUT_MASK   0x00110000U
#define OET_HIBVT_PAD_LOW_MASK       0x000000ffU
#define OET_HIBVT_PAD_SETUP_VALUE    0x00000511U
#define OET_HIBVT_PAD_INPUT_WAIT_US  1000U
#define OET_HIBVT_PAD_INPUT_MAX_POLLS 100U

/* OBSERVED: console-auth-20260909T094453Z.bin, SHA-256
 * 0753e32712ead2a054a82e0ffdcf82880f0760b6f873e9711b16600c36893489,
 * read the pad words below while the stock touch path was active. The CRG110
 * mask is DOCUMENTED by the Hi3516DV300 manual: bits 14 and 22 select I2C3's
 * clock/reset state. These read-only checks do not establish pad bitfields,
 * reset, or IRQ routing, which remain UNKNOWN.
 */
struct oet_hibvt_pad_guard {
	resource_size_t address;
	u32 mask;
	u32 expected;
};

static const struct oet_hibvt_pad_guard oet_hibvt_i2c3_guard[] = {
	{ 0x120101b8U, 0x00404000U, 0x00004000U },
	{ 0x112f008cU, 0xffffffffU, 0x00000511U },
	{ 0x112f0090U, 0xffffffffU, 0x00000511U },
	{ 0x112f0034U, 0xffffffffU, 0x00000470U },
};

/* OBSERVED: CAMERA-I2C0-TRANSITION.md records the accepted RAM predecessor
 * with I2C0 pads as GPIO (0x400), a released idle controller, and CRG110
 * 0x0007f81f.  The CRG110 mask is DOCUMENTED: bit 11 is I2C0's gate and
 * bit 19 is its active-high reset request.  This profile intentionally has
 * no sensor clock/reset fields and never writes CRG110.
 */
static const struct oet_hibvt_pad_guard oet_hibvt_i2c0_guard[] = {
	{ 0x120101b8U, 0x00080800U, 0x00000800U },
	{ 0x114f0074U, 0xffffffffU, 0x00000400U }, /* SCL */
	{ 0x114f0078U, 0xffffffffU, 0x00000400U }, /* SDA */
};

struct oet_hibvt_i2c {
	struct i2c_adapter adap;
	struct clk *clk;
	void __iomem *base;
	void __iomem *pad_regs[ARRAY_SIZE(oet_hibvt_i2c3_guard)];
	bool camera_i2c0;
	bool controller_touched;
	struct oet_hibvt_poll_backend backend;
	struct oet_hibvt_poll_config config;
	struct oet_hibvt_poll_context context;
};

static int oet_hibvt_recheck_i2c0(struct device *dev,
				   struct oet_hibvt_i2c *i2c);
static bool oet_hibvt_i2c0_crg_accessible(struct device *dev,
					    struct oet_hibvt_i2c *i2c);

static int oet_hibvt_read(void *opaque, u32 offset, u32 *value)
{
	struct oet_hibvt_i2c *i2c = opaque;

	if (i2c->camera_i2c0 &&
	    !oet_hibvt_i2c0_crg_accessible(i2c->adap.dev.parent, i2c))
		return i2c->context.io_error ? i2c->context.io_error : -ENODEV;
	*value = readl(i2c->base + offset);
	return 0;
}

static int oet_hibvt_write(void *opaque, u32 offset, u32 value)
{
	struct oet_hibvt_i2c *i2c = opaque;

	if (i2c->camera_i2c0 &&
	    !oet_hibvt_i2c0_crg_accessible(i2c->adap.dev.parent, i2c))
		return i2c->context.io_error ? i2c->context.io_error : -ENODEV;
	writel(value, i2c->base + offset);
	return 0;
}

static u64 oet_hibvt_now_us(void *opaque)
{
	return ktime_to_us(ktime_get());
}

static void oet_hibvt_sleep_us(void *opaque, u32 usec)
{
	usleep_range(usec, usec + 1U);
}

static int oet_hibvt_disable(struct oet_hibvt_i2c *i2c, u32 *raw)
{
	u32 glb;
	int ret;

	*raw = 0;
	if (i2c->context.io_error)
		return i2c->context.io_error;
	ret = oet_hibvt_read(i2c, OET_HIBVT_GLB, &glb);
	if (ret)
		return ret;
	ret = oet_hibvt_write(i2c, OET_HIBVT_GLB, glb & ~OET_HIBVT_GLB_ENABLE);
	if (ret)
		return ret;
	ret = oet_hibvt_write(i2c, OET_HIBVT_INTR_EN, 0);
	if (ret)
		return ret;
	ret = oet_hibvt_read(i2c, OET_HIBVT_GLB, &glb);
	if (ret)
		return ret;
	ret = oet_hibvt_read(i2c, OET_HIBVT_INTR_RAW, raw);
	if (ret)
		return ret;
	ret = oet_hibvt_write(i2c, OET_HIBVT_INTR_RAW, OET_HIBVT_RAW_CLEAR_MASK);
	if (ret)
		return ret;
	if (glb & OET_HIBVT_GLB_ENABLE)
		return -EIO;
	ret = oet_hibvt_read(i2c, OET_HIBVT_CTRL1, &glb);
	if (ret)
		return ret;
	ret = oet_hibvt_write(i2c, OET_HIBVT_CTRL1,
		glb & ~(OET_HIBVT_CTRL1_DMA_MASK | OET_HIBVT_CTRL1_START));
	if (ret)
		return ret;

	return 0;
}

static int oet_hibvt_validate_msg(const struct i2c_msg *msg)
{
	if (msg->flags & ~(I2C_M_RD | I2C_M_DMA_SAFE))
		return -EOPNOTSUPP;
	if (msg->addr < 0x08 || msg->addr > 0x77 || !msg->len ||
	    msg->len > OET_I2C_PLAN_MAX_BYTES || !msg->buf)
		return -EINVAL;

	return 0;
}

static int oet_hibvt_xfer(struct i2c_adapter *adap, struct i2c_msg *msgs,
			 int num)
{
	struct oet_hibvt_i2c *i2c = i2c_get_adapdata(adap);
	const u8 *tx = NULL;
	u8 *rx = NULL;
	u32 tx_len = 0;
	u32 rx_len = 0;
	int ret;

	if (!msgs || (num != 1 && num != 2))
		return -EOPNOTSUPP;

	ret = oet_hibvt_validate_msg(&msgs[0]);
	if (ret)
		return ret;
	if (num == 2) {
		ret = oet_hibvt_validate_msg(&msgs[1]);
		if (ret)
			return ret;
		if ((msgs[0].flags & I2C_M_RD) ||
		    !(msgs[1].flags & I2C_M_RD) ||
		    msgs[0].addr != msgs[1].addr || msgs[0].len != 2)
			return -EOPNOTSUPP;
		tx = msgs[0].buf;
		tx_len = msgs[0].len;
		rx = msgs[1].buf;
		rx_len = msgs[1].len;
	} else if (msgs[0].flags & I2C_M_RD) {
		rx = msgs[0].buf;
		rx_len = msgs[0].len;
	} else {
		tx = msgs[0].buf;
		tx_len = msgs[0].len;
	}
	if (i2c->context.io_error)
		return i2c->context.io_error;
	if (i2c->camera_i2c0 &&
	    oet_hibvt_recheck_i2c0(adap->dev.parent, i2c))
		return -ENODEV;

	ret = oet_hibvt_poll_xfer(&i2c->context, &i2c->config,
				  &i2c->backend, msgs[0].addr, tx, tx_len, rx, rx_len);
	return ret ? ret : num;
}

static u32 oet_hibvt_functionality(struct i2c_adapter *adap)
{
	return I2C_FUNC_I2C;
}

static const struct i2c_algorithm oet_hibvt_algorithm = {
	.xfer = oet_hibvt_xfer,
	.functionality = oet_hibvt_functionality,
};

static const struct i2c_adapter_quirks oet_hibvt_quirks = {
	.flags = I2C_AQ_COMB_WRITE_THEN_READ | I2C_AQ_NO_ZERO_LEN,
	.max_num_msgs = 2,
	.max_write_len = OET_I2C_PLAN_MAX_BYTES,
	.max_read_len = OET_I2C_PLAN_MAX_BYTES,
	.max_comb_1st_msg_len = 2,
	.max_comb_2nd_msg_len = OET_I2C_PLAN_MAX_BYTES,
};

static int oet_hibvt_check_i2c3_pads(struct device *dev)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(oet_hibvt_i2c3_guard); ++i) {
		const struct oet_hibvt_pad_guard *check =
			&oet_hibvt_i2c3_guard[i];
		void __iomem *regs;
		u32 actual;

		regs = devm_ioremap(dev, check->address, sizeof(u32));
		if (!regs)
			return dev_err_probe(dev, -ENOMEM,
				"could not map I2C3 guard %#llx\n",
				(unsigned long long)check->address);
		actual = readl(regs);
		if ((actual & check->mask) != check->expected) {
			dev_err(dev,
				"I2C3 guard %#llx read %#x, expected %#x (mask %#x)\n",
				(unsigned long long)check->address, actual,
				check->expected, check->mask);
			return -ENODEV;
		}
	}

	return 0;
}

static int oet_hibvt_map_i2c3_guard(struct device *dev, void __iomem **regs)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(oet_hibvt_i2c3_guard); ++i) {
		regs[i] = devm_ioremap(dev, oet_hibvt_i2c3_guard[i].address,
					 sizeof(u32));
		if (!regs[i])
			return dev_err_probe(dev, -ENOMEM,
				"could not map I2C3 guard %#llx\n",
				(unsigned long long)oet_hibvt_i2c3_guard[i].address);
	}

	return 0;
}

static bool oet_hibvt_controller_released(struct device *dev,
					  struct oet_hibvt_i2c *i2c, u32 *ctrl2_out)
{
	u32 glb = readl(i2c->base + OET_HIBVT_GLB);
	u32 ctrl1 = readl(i2c->base + OET_HIBVT_CTRL1);
	u32 ctrl2 = readl(i2c->base + OET_HIBVT_CTRL2);

	*ctrl2_out = ctrl2;

	if (!(glb & OET_HIBVT_GLB_ENABLE) &&
		!(ctrl1 & OET_HIBVT_CTRL1_IDLE_MASK) &&
		(ctrl2 & OET_HIBVT_CTRL2_RELEASE_MASK) == OET_HIBVT_CTRL2_RELEASE)
		return true;
	dev_err(dev, "I2C3 setup requires released controller: GLB %#x CTRL1 %#x CTRL2 %#x\n",
		glb, ctrl1, ctrl2);
	return false;
}

static bool oet_hibvt_pad_profile(struct device *dev, void __iomem **regs,
				  u32 sda, u32 scl,
				  u32 gpio0_6)
{
	u32 crg = readl(regs[0]);
	u32 actual_sda;
	u32 actual_scl;
	u32 actual_gpio0_6;

	if ((crg & 0x00404000U) != 0x00004000U) {
		dev_err(dev, "I2C3 setup profile rejected CRG %#x\n", crg);
		return false;
	}
	actual_sda = readl(regs[1]);
	actual_scl = readl(regs[2]);
	actual_gpio0_6 = readl(regs[3]);
	if (actual_sda == sda && actual_scl == scl && actual_gpio0_6 == gpio0_6) {
		dev_info(dev, "I2C3 setup profile CRG %#x SDA %#x SCL %#x GPIO0_6 %#x\n",
			 crg, actual_sda, actual_scl, actual_gpio0_6);
		return true;
	}
	dev_err(dev, "I2C3 setup profile CRG %#x SDA %#x SCL %#x GPIO0_6 %#x\n",
		crg, actual_sda, actual_scl, actual_gpio0_6);
	return false;
}

static int oet_hibvt_wait_i2c3_inputs(struct device *dev,
				      struct oet_hibvt_i2c *i2c)
{
	u64 start = oet_hibvt_now_us(i2c);
	u64 last = start;
	u32 last_ctrl2 = 0;
	unsigned int polls;

	for (polls = 0; polls < OET_HIBVT_PAD_INPUT_MAX_POLLS; ++polls) {
		u32 ctrl2;
		u64 now = oet_hibvt_now_us(i2c);

		if (now < last || now - start >= OET_HIBVT_PAD_INPUT_WAIT_US)
			break;
		last = now;
		if (!oet_hibvt_controller_released(dev, i2c, &ctrl2))
			return -ENODEV;
		last_ctrl2 = ctrl2;
		now = oet_hibvt_now_us(i2c);
		if (now < last || now - start >= OET_HIBVT_PAD_INPUT_WAIT_US)
			break;
		last = now;
		if ((ctrl2 & OET_HIBVT_CTRL2_INPUT_MASK) == OET_HIBVT_CTRL2_INPUT_MASK)
			return 0;
		oet_hibvt_sleep_us(i2c, 10U);
	}

	dev_err(dev, "I2C3 setup input admission timed out: CTRL2 %#x\n", last_ctrl2);
	return -ETIMEDOUT;
}

/* This opt-in path is limited to the observed U-Boot predecessor profile.
 * OpenHarmony pin_hi35xx.h:28-32 and pin_hi35xx.c:129-172 document the
 * low-byte function/strength fields used below. CTRL2 release fields are
 * DOCUMENTED in Hi3516DV300 User Guide 00B06; they show controller intent,
 * not electrical line voltage.
 */
static int oet_hibvt_setup_i2c3_pads(struct device *dev,
				      struct oet_hibvt_i2c *i2c)
{
	u32 value;
	u32 ctrl2;
	unsigned int round;
	int ret;

	ret = oet_hibvt_map_i2c3_guard(dev, i2c->pad_regs);
	if (ret)
		return ret;
	i2c->clk = devm_clk_get(dev, NULL);
	if (IS_ERR(i2c->clk))
		return dev_err_probe(dev, PTR_ERR(i2c->clk), "clock unavailable\n");
	if (clk_get_rate(i2c->clk) != OET_HIBVT_POLL_PCLK_HZ)
		return dev_err_probe(dev, -EINVAL, "expected 50 MHz clock\n");

	for (round = 0; round < 2; ++round)
		if (!oet_hibvt_pad_profile(dev, i2c->pad_regs, 0x00000500U, 0x00000500U,
						    0x00000400U) ||
		    !oet_hibvt_controller_released(dev, i2c, &ctrl2))
			return -ENODEV;
		else
			dev_info(dev, "I2C3 setup round %u accepted: GLB %#x CTRL1 %#x CTRL2 %#x\n",
				 round + 1U, readl(i2c->base + OET_HIBVT_GLB),
				 readl(i2c->base + OET_HIBVT_CTRL1), ctrl2);

	value = readl(i2c->pad_regs[2]);
	if (value != 0x00000500U) {
		dev_err(dev, "I2C3 setup SCL changed before write: %#x\n", value);
		return -ENODEV;
	}
	writel((value & ~OET_HIBVT_PAD_LOW_MASK) | 0x11U, i2c->pad_regs[2]);
	value = readl(i2c->pad_regs[2]);
	if (value != OET_HIBVT_PAD_SETUP_VALUE) {
		dev_err(dev, "I2C3 setup SCL readback %#x, expected %#x\n", value,
			OET_HIBVT_PAD_SETUP_VALUE);
		return -ENODEV;
	}
	if (!oet_hibvt_pad_profile(dev, i2c->pad_regs, 0x00000500U,
					 OET_HIBVT_PAD_SETUP_VALUE, 0x00000400U) ||
	    !oet_hibvt_controller_released(dev, i2c, &ctrl2))
		return -ENODEV;

	value = readl(i2c->pad_regs[1]);
	if (value != 0x00000500U) {
		dev_err(dev, "I2C3 setup SDA changed before write: %#x\n", value);
		return -ENODEV;
	}
	writel((value & ~OET_HIBVT_PAD_LOW_MASK) | 0x11U, i2c->pad_regs[1]);
	value = readl(i2c->pad_regs[1]);
	if (value != OET_HIBVT_PAD_SETUP_VALUE) {
		dev_err(dev, "I2C3 setup SDA readback %#x, expected %#x\n", value,
			OET_HIBVT_PAD_SETUP_VALUE);
		return -ENODEV;
	}
	if (!oet_hibvt_pad_profile(dev, i2c->pad_regs, OET_HIBVT_PAD_SETUP_VALUE,
					 OET_HIBVT_PAD_SETUP_VALUE, 0x00000400U) ||
	    !oet_hibvt_controller_released(dev, i2c, &ctrl2))
		return -ENODEV;

	ret = oet_hibvt_wait_i2c3_inputs(dev, i2c);
	if (ret)
		return ret;
	return oet_hibvt_pad_profile(dev, i2c->pad_regs, OET_HIBVT_PAD_SETUP_VALUE,
				      OET_HIBVT_PAD_SETUP_VALUE, 0x00000400U) &&
		oet_hibvt_controller_released(dev, i2c, &ctrl2) &&
		(ctrl2 & OET_HIBVT_CTRL2_INPUT_MASK) ==
			OET_HIBVT_CTRL2_INPUT_MASK ? 0 : -ENODEV;
}

static int oet_hibvt_recheck_i2c3_pads(struct device *dev,
					struct oet_hibvt_i2c *i2c)
{
	u32 ctrl2;

	if (!oet_hibvt_pad_profile(dev, i2c->pad_regs,
				  OET_HIBVT_PAD_SETUP_VALUE,
				  OET_HIBVT_PAD_SETUP_VALUE, 0x00000400U) ||
	    !oet_hibvt_controller_released(dev, i2c, &ctrl2) ||
	    (ctrl2 & OET_HIBVT_CTRL2_INPUT_MASK) != OET_HIBVT_CTRL2_INPUT_MASK)
		return -ENODEV;
	dev_info(dev, "I2C3 pad setup accepted: SDA/SCL %#x GPIO0_6 %#x\n",
		 OET_HIBVT_PAD_SETUP_VALUE, 0x00000400U);
	return 0;
}

static int oet_hibvt_map_i2c0_guard(struct device *dev, void __iomem **regs)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(oet_hibvt_i2c0_guard); ++i) {
		regs[i] = devm_ioremap(dev, oet_hibvt_i2c0_guard[i].address,
					 sizeof(u32));
		if (!regs[i])
			return dev_err_probe(dev, -ENOMEM,
				"could not map I2C0 guard %#llx\n",
				(unsigned long long)oet_hibvt_i2c0_guard[i].address);
	}

	return 0;
}

static bool oet_hibvt_i2c0_crg_accessible(struct device *dev,
					    struct oet_hibvt_i2c *i2c)
{
	u32 crg;

	if (i2c->context.io_error)
		return false;
	if (!i2c->pad_regs[0]) {
		i2c->context.io_error = -ENODEV;
		i2c->context.failed = 1U;
		return false;
	}
	crg = readl(i2c->pad_regs[0]);

	if ((crg & oet_hibvt_i2c0_guard[0].mask) ==
	    oet_hibvt_i2c0_guard[0].expected)
		return true;
	dev_err(dev, "I2C0 inherited CRG guard rejected %#x\n", crg);
	i2c->context.io_error = -ENODEV;
	i2c->context.failed = 1U;
	return false;
}

/*
 * Which pad fields decide that these two balls are still wired to this
 * controller. DOCUMENTED layout, from OpenHarmony pin_hi35xx.h and recorded in
 * work/private/re-20260910/gpio-pinmux-registers.json: [3:0] function select,
 * [7:4] drive strength, [9:8] pull, bit 10 always set by the vendor.
 *
 * Drive strength is deliberately excluded. It is a board tuning choice that
 * does not change which pins the controller reaches, and another driver may
 * legitimately set it: OBSERVED 2026-09-10, the media stack's sys_config
 * rewrites these two pads from 0x412 to 0x422 at init, changing only that
 * nibble. A whole-word comparison rejected every transfer afterwards with
 * -ENODEV, before a START was ever emitted, while the sensor was still
 * perfectly reachable.
 */
#define OET_HIBVT_PAD_WIRING_MASK	0x70FU

static bool oet_hibvt_i2c0_pads_ready(struct device *dev,
				      struct oet_hibvt_i2c *i2c, u32 scl, u32 sda)
{
	return oet_hibvt_i2c0_crg_accessible(dev, i2c) &&
		(readl(i2c->pad_regs[1]) & OET_HIBVT_PAD_WIRING_MASK) ==
			(scl & OET_HIBVT_PAD_WIRING_MASK) &&
		(readl(i2c->pad_regs[2]) & OET_HIBVT_PAD_WIRING_MASK) ==
			(sda & OET_HIBVT_PAD_WIRING_MASK);
}

static bool oet_hibvt_i2c0_predecessor(struct device *dev,
					struct oet_hibvt_i2c *i2c, u32 scl, u32 sda)
{
	u32 glb;
	u32 ctrl1;
	u32 ctrl2;
	u32 stat;
	u32 raw;
	u32 intr_en;

	if (!oet_hibvt_i2c0_pads_ready(dev, i2c, scl, sda))
		return false;

	glb = readl(i2c->base + OET_HIBVT_GLB);
	ctrl1 = readl(i2c->base + OET_HIBVT_CTRL1);
	ctrl2 = readl(i2c->base + OET_HIBVT_CTRL2);
	stat = readl(i2c->base + OET_HIBVT_FIFO_STAT);
	raw = readl(i2c->base + OET_HIBVT_INTR_RAW);
	intr_en = readl(i2c->base + OET_HIBVT_INTR_EN);
	if (glb == 0 && ctrl1 == 0 && ctrl2 == 0x11110011U &&
	    stat == 0x000a0000U && raw == 0 && intr_en == 0)
		return true;
	dev_err(dev,
		"I2C0 predecessor rejected: GLB %#x CTRL1 %#x CTRL2 %#x STAT %#x RAW %#x EN %#x\n",
		glb, ctrl1, ctrl2, stat, raw, intr_en);
	return false;
}

/* After pad transition, this operational predicate admits only documented
 * controller-idle fields plus the observed post-transfer SDA-hold GLB value
 * (0xa00).  FIFO/RAW are not a post-transfer admission contract.
 */
static bool oet_hibvt_i2c0_owned_idle(struct device *dev,
				      struct oet_hibvt_i2c *i2c, bool require_inputs)
{
	u32 glb;
	u32 ctrl1;
	u32 ctrl2;
	u32 intr_en;

	if (!oet_hibvt_i2c0_pads_ready(dev, i2c, 0x00000412U,
				      0x00000412U))
		return false;
	glb = readl(i2c->base + OET_HIBVT_GLB);
	ctrl1 = readl(i2c->base + OET_HIBVT_CTRL1);
	ctrl2 = readl(i2c->base + OET_HIBVT_CTRL2);
	intr_en = readl(i2c->base + OET_HIBVT_INTR_EN);
	if ((glb == 0 || glb == 0x00000a00U) &&
	    !(ctrl1 & OET_HIBVT_CTRL1_IDLE_MASK) &&
	    (ctrl2 & OET_HIBVT_CTRL2_RELEASE_MASK) == OET_HIBVT_CTRL2_RELEASE &&
	    !intr_en && (!require_inputs ||
	    (ctrl2 & OET_HIBVT_CTRL2_INPUT_MASK) == OET_HIBVT_CTRL2_INPUT_MASK))
		return true;
	dev_err(dev, "I2C0 owned idle rejected: GLB %#x CTRL1 %#x CTRL2 %#x EN %#x\n",
		glb, ctrl1, ctrl2, intr_en);
	return false;
}

static bool oet_hibvt_i2c0_transition_idle(struct device *dev,
					   struct oet_hibvt_i2c *i2c, u32 scl, u32 sda)
{
	u32 glb;
	u32 ctrl1;
	u32 ctrl2;
	u32 intr_en;

	if (!oet_hibvt_i2c0_pads_ready(dev, i2c, scl, sda))
		return false;
	glb = readl(i2c->base + OET_HIBVT_GLB);
	ctrl1 = readl(i2c->base + OET_HIBVT_CTRL1);
	ctrl2 = readl(i2c->base + OET_HIBVT_CTRL2);
	intr_en = readl(i2c->base + OET_HIBVT_INTR_EN);
	if (!glb && !(ctrl1 & OET_HIBVT_CTRL1_IDLE_MASK) &&
	    (ctrl2 & OET_HIBVT_CTRL2_RELEASE_MASK) == OET_HIBVT_CTRL2_RELEASE &&
	    !intr_en)
		return true;
	dev_err(dev, "I2C0 transition idle rejected: GLB %#x CTRL1 %#x CTRL2 %#x EN %#x\n",
		glb, ctrl1, ctrl2, intr_en);
	return false;
}

static int oet_hibvt_wait_i2c0_inputs(struct device *dev,
				      struct oet_hibvt_i2c *i2c)
{
	u64 start = oet_hibvt_now_us(i2c);
	u64 last = start;
	u32 last_ctrl2 = 0;
	unsigned int polls;

	for (polls = 0; polls < OET_HIBVT_PAD_INPUT_MAX_POLLS; ++polls) {
		u32 ctrl2;
		u64 now = oet_hibvt_now_us(i2c);

		if (now < last || now - start >= OET_HIBVT_PAD_INPUT_WAIT_US)
			break;
		last = now;
		/* CRG/pad reads precede every controller read in this bounded wait. */
		if (!oet_hibvt_i2c0_pads_ready(dev, i2c, 0x00000412U,
					      0x00000412U))
			return -ENODEV;
		if (!oet_hibvt_controller_released(dev, i2c, &ctrl2))
			return -ENODEV;
		last_ctrl2 = ctrl2;
		now = oet_hibvt_now_us(i2c);
		if (now < last || now - start >= OET_HIBVT_PAD_INPUT_WAIT_US)
			break;
		last = now;
		if ((ctrl2 & OET_HIBVT_CTRL2_INPUT_MASK) == OET_HIBVT_CTRL2_INPUT_MASK)
			return 0;
		oet_hibvt_sleep_us(i2c, 10U);
	}

	dev_err(dev, "I2C0 input admission timed out: CTRL2 %#x\n", last_ctrl2);
	return -ETIMEDOUT;
}

static int oet_hibvt_setup_i2c0_pads(struct device *dev,
				      struct oet_hibvt_i2c *i2c)
{
	u32 value;
	unsigned int round;
	int ret;

	ret = oet_hibvt_map_i2c0_guard(dev, i2c->pad_regs);
	if (ret)
		return ret;
	i2c->clk = devm_clk_get(dev, NULL);
	if (IS_ERR(i2c->clk))
		return dev_err_probe(dev, PTR_ERR(i2c->clk), "clock unavailable\n");
	if (clk_get_rate(i2c->clk) != OET_HIBVT_POLL_PCLK_HZ)
		return dev_err_probe(dev, -EINVAL, "expected inherited 50 MHz clock\n");

	for (round = 0; round < 2; ++round)
		if (!oet_hibvt_i2c0_predecessor(dev, i2c, 0x00000400U,
					     0x00000400U))
			return -ENODEV;

	value = readl(i2c->pad_regs[1]);
	if (value != 0x00000400U)
		return -ENODEV;
	writel((value & ~OET_HIBVT_PAD_LOW_MASK) | 0x12U, i2c->pad_regs[1]);
	if (readl(i2c->pad_regs[1]) != 0x00000412U)
		return -ENODEV;
	if (!oet_hibvt_i2c0_transition_idle(dev, i2c, 0x00000412U,
						 0x00000400U))
		return -ENODEV;

	value = readl(i2c->pad_regs[2]);
	if (value != 0x00000400U)
		return -ENODEV;
	writel((value & ~OET_HIBVT_PAD_LOW_MASK) | 0x12U, i2c->pad_regs[2]);
	if (readl(i2c->pad_regs[2]) != 0x00000412U)
		return -ENODEV;
	if (!oet_hibvt_i2c0_transition_idle(dev, i2c, 0x00000412U,
						 0x00000412U))
		return -ENODEV;

	ret = oet_hibvt_wait_i2c0_inputs(dev, i2c);
	if (ret)
		return ret;
	return oet_hibvt_i2c0_owned_idle(dev, i2c, true) ? 0 : -ENODEV;
}

static int oet_hibvt_recheck_i2c0(struct device *dev,
				   struct oet_hibvt_i2c *i2c)
{
	if (!oet_hibvt_i2c0_owned_idle(dev, i2c, true))
		return -ENODEV;
	return 0;
}

static void oet_hibvt_cleanup_i2c0(struct device *dev,
				   struct oet_hibvt_i2c *i2c, const char *where)
{
	u32 raw;

	if (!i2c->controller_touched)
		return;
	if (i2c->context.io_error || !oet_hibvt_i2c0_crg_accessible(dev, i2c)) {
		dev_err(dev, "I2C0 CRG guard drifted; refusing %s cleanup\n", where);
		return;
	}
	if (oet_hibvt_disable(i2c, &raw)) {
		if (i2c->context.io_error)
			dev_err(dev, "I2C0 access lost during %s cleanup; quiescence unknown\n",
				where);
		else
			dev_err(dev, "I2C0 controller remained enabled during %s cleanup; raw %#x\n",
				where, raw);
	}
}

static int oet_hibvt_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct oet_hibvt_i2c *i2c;
	struct resource *res;
	u32 bus_hz, raw;
	unsigned long pclk_hz;
	bool pad_setup;
	bool camera_pad_setup;
	bool camera_i2c0;
	int ret;

	ret = device_property_read_u32(dev, "clock-frequency", &bus_hz);
	if (ret)
		return dev_err_probe(dev, ret, "missing clock-frequency\n");
	if (bus_hz != OET_HIBVT_POLL_BUS_HZ)
		return dev_err_probe(dev, -EINVAL, "unsupported bus rate %u\n", bus_hz);

	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res)
		return dev_err_probe(dev, -EINVAL, "requires I2C controller resource\n");
	camera_i2c0 = res->start == OET_HIBVT_I2C0_BASE &&
		resource_size(res) == OET_HIBVT_I2C0_RESOURCE_SIZE;
	if (!camera_i2c0 &&
	    (res->start != OET_HIBVT_I2C3_BASE ||
	     resource_size(res) < OET_HIBVT_MIN_RESOURCE_SIZE))
		return dev_err_probe(dev, -EINVAL, "requires I2C3 or exact I2C0 resource\n");

	i2c = devm_kzalloc(dev, sizeof(*i2c), GFP_KERNEL);
	if (!i2c)
		return -ENOMEM;
	i2c->base = devm_platform_ioremap_resource(pdev, 0);
	if (IS_ERR(i2c->base))
		return PTR_ERR(i2c->base);
	pad_setup = device_property_read_bool(dev,
			"uniview,oet213h-touch-pad-setup");
	camera_pad_setup = device_property_read_bool(dev,
			"uniview,oet213h-camera-i2c0-pad-setup");
	if (camera_i2c0 && (pad_setup || !camera_pad_setup))
		return dev_err_probe(dev, -EINVAL,
			"I2C0 requires only camera pad setup property\n");
	if (!camera_i2c0 && camera_pad_setup)
		return dev_err_probe(dev, -EINVAL,
			"camera pad setup property requires exact I2C0 resource\n");
	i2c->camera_i2c0 = camera_i2c0;
	if (camera_i2c0) {
		ret = oet_hibvt_setup_i2c0_pads(dev, i2c);
		if (ret)
			return ret;
	} else if (pad_setup) {
		ret = oet_hibvt_setup_i2c3_pads(dev, i2c);
		if (ret)
			return ret;
	} else {
		ret = oet_hibvt_check_i2c3_pads(dev);
		if (ret)
			return ret;
		i2c->clk = devm_clk_get(dev, NULL);
		if (IS_ERR(i2c->clk))
			return dev_err_probe(dev, PTR_ERR(i2c->clk), "clock unavailable\n");
	}
	if (!camera_i2c0) {
		ret = clk_prepare_enable(i2c->clk);
		if (ret)
			return dev_err_probe(dev, ret, "could not enable clock\n");
	}
	pclk_hz = clk_get_rate(i2c->clk);
	if (pclk_hz != OET_HIBVT_POLL_PCLK_HZ) {
		ret = dev_err_probe(dev, -EINVAL, "expected 50 MHz clock, got %lu Hz\n",
				    pclk_hz);
		goto err_disable_clk;
	}

	i2c->backend.opaque = i2c;
	i2c->backend.read = oet_hibvt_read;
	i2c->backend.write = oet_hibvt_write;
	i2c->backend.now_us = oet_hibvt_now_us;
	i2c->backend.sleep_us = oet_hibvt_sleep_us;
	i2c->config.pclk_hz = OET_HIBVT_POLL_PCLK_HZ;
	i2c->config.bus_hz = OET_HIBVT_POLL_BUS_HZ;
	i2c->config.deadline_us = OET_HIBVT_DEADLINE_US;

	/* The first controller write still needs the full observed predecessor,
	 * rather than the looser owned-controller predicate used after transfers.
	 */
	if (camera_i2c0 && !oet_hibvt_i2c0_predecessor(dev, i2c,
						  0x00000412U, 0x00000412U)) {
		ret = -ENODEV;
		goto err_disable_clk;
	}
	if (camera_i2c0)
		i2c->controller_touched = true;
	ret = oet_hibvt_disable(i2c, &raw);
	if (ret) {
		if (i2c->context.io_error)
			dev_err(dev, "controller access lost; quiescence unknown\n");
		else
			dev_err(dev, "controller remained enabled; raw status %#x\n", raw);
		goto err_disable_clk;
	}
	if (raw)
		dev_warn(dev, "cleared latched controller status %#x before registration\n",
			 raw);
	if (camera_i2c0) {
		ret = oet_hibvt_recheck_i2c0(dev, i2c);
		if (ret)
			goto err_disable_clk;
	} else if (pad_setup) {
		ret = oet_hibvt_recheck_i2c3_pads(dev, i2c);
		if (ret) {
			/* A stable inherited clock/reset state permits one final quiesce.
			 * Do not touch the controller if that state has drifted.
			 */
			if ((readl(i2c->pad_regs[0]) & 0x00404000U) == 0x00004000U &&
			    oet_hibvt_disable(i2c, &raw))
				dev_err(dev, "controller remained enabled during final setup unwind; raw status %#x\n",
					raw);
			goto err_disable_clk;
		}
	}

	strscpy(i2c->adap.name, "oet-hibvt-i2c-diagnostic",
		sizeof(i2c->adap.name));
	i2c->adap.owner = THIS_MODULE;
	i2c->adap.algo = &oet_hibvt_algorithm;
	i2c->adap.quirks = &oet_hibvt_quirks;
	i2c->adap.retries = 0;
	i2c->adap.timeout = usecs_to_jiffies(OET_HIBVT_DEADLINE_US);
	i2c->adap.dev.parent = dev;
	i2c->adap.dev.of_node = dev->of_node;
	i2c->adap.dev.fwnode = dev_fwnode(dev);
	i2c_set_adapdata(&i2c->adap, i2c);
	platform_set_drvdata(pdev, i2c);
	ret = i2c_add_adapter(&i2c->adap);
	if (ret)
		goto err_disable_controller;

	return 0;

err_disable_controller:
	if (!camera_i2c0 && oet_hibvt_disable(i2c, &raw))
		dev_err(dev, "controller remained enabled during probe unwind; raw status %#x\n",
			raw);
err_disable_clk:
	if (camera_i2c0)
		oet_hibvt_cleanup_i2c0(dev, i2c, "probe unwind");
	else
		clk_disable_unprepare(i2c->clk);
	return ret;
}

static void oet_hibvt_remove(struct platform_device *pdev)
{
	struct oet_hibvt_i2c *i2c = platform_get_drvdata(pdev);
	u32 raw;

	i2c_del_adapter(&i2c->adap);
	if (i2c->camera_i2c0)
		oet_hibvt_cleanup_i2c0(&pdev->dev, i2c, "remove");
	else {
		if (oet_hibvt_disable(i2c, &raw))
			dev_err(&pdev->dev, "controller remained enabled at remove; raw status %#x\n",
				raw);
		clk_disable_unprepare(i2c->clk);
	}
}

static const struct of_device_id oet_hibvt_of_match[] = {
	{ .compatible = "uniview,oet213h-hibvt-i2c-diagnostic" },
	{ }
};
MODULE_DEVICE_TABLE(of, oet_hibvt_of_match);

static struct platform_driver oet_hibvt_driver = {
	.probe = oet_hibvt_probe,
	.remove = oet_hibvt_remove,
	.driver = {
		.name = "oet213h-hibvt-i2c-diagnostic",
		.of_match_table = oet_hibvt_of_match,
	},
};
module_platform_driver(oet_hibvt_driver);

MODULE_DESCRIPTION("Bounded diagnostic adapter for the HiBVT I2C controller");
MODULE_LICENSE("GPL");
