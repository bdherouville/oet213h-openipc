// SPDX-License-Identifier: GPL-2.0-or-later
/* Experimental OET adapter. No active board DT node advertises this binding. */
#include <linux/clk.h>
#include <linux/crc32.h>
#include <linux/ktime.h>
#include <linux/mmc/mmc.h>
#include <linux/pm_runtime.h>
#include <linux/delay.h>
#include <linux/reset.h>
#include <linux/io.h>
#include <linux/iopoll.h>
#include <linux/mmc/host.h>
#include <linux/module.h>
#include <linux/of_address.h>
#include <linux/panic.h>
#include <linux/pinctrl/consumer.h>
#include <linux/platform_device.h>
#include <linux/property.h>
#include <linux/slab.h>
#include "dw_mmc.h"
#include "dw_mmc-pltfm.h"
#include "hi3516dv300-mmc.h"
#include "hi3516dv300-tuning.h"
#include "hi3516dv300-mmc-policy.h"
#include "../core/core.h"

struct oet_mmc_read_diagnostic {
 struct oet_mmc_boot_flow flow;
 struct oet_mmc_read_window window;
 u32 cid[4], csd[4], observed_cid[4], sectors;
 unsigned int metadata_attempts, token;
 ktime_t ocr_started;
 struct mmc_request *pending;
 void *buffer;
 bool checking_status;
};

struct oet_mmc_pad_check {
	void __iomem *regs;
	u32 init[6], legacy[6], hs[6];
};

struct oet_mmc_ios_config {
	struct oet_mmc_read_diagnostic *diagnostic;
	struct oet_mmc_pad_check *pad_check;
	struct pinctrl *pins;
	struct pinctrl_state *init, *legacy, *hs;
	u32 legacy_phase[2], hs_phase[2];
	bool highspeed, enumerate, quiesced, qualify_pads;
};

static int oet_read_phase(struct device *dev, const char *name, u32 *phase)
{
	unsigned int word;
	int ret;

	if (device_property_count_u32(dev, name) != 2)
		return -EINVAL;
	ret = device_property_read_u32_array(dev, name, phase, 2);
	if (ret)
		return ret;
	return oet_mmc_phase_word(0, phase[0], phase[1], &word) ? -EINVAL : 0;
}

/* OBSERVED bank: six acquired pad words at 0x10ff0000 + 4*n. The pinctrl
 * provider retains exclusive write ownership. This alias is only read below;
 * it does not request the provider's region or add a second write interface.
 */
static int oet_mmc_parse_pad_check(struct device *dev,
				struct oet_mmc_ios_config *cfg)
{
	struct device_node *np;
	struct resource res;
	struct oet_mmc_pad_check *check;
	const char *names[] = { "uniview,pads-init", "uniview,pads-legacy",
				"uniview,pads-hs" };
	u32 *values[3], width, mask;
	unsigned int i, j;
	int ret;

	np = of_parse_phandle(dev->of_node, "uniview,pad-readback", 0);
	if (!np)
		return -EINVAL;
	ret = -EINVAL;
	if (!of_device_is_available(np) ||
	    !of_device_is_compatible(np, "pinctrl-single") ||
	    of_property_read_bool(np, "pinctrl-single,bit-per-mux") ||
	    of_property_read_u32(np, "pinctrl-single,register-width", &width) ||
	    width != 32 ||
	    of_property_read_u32(np, "pinctrl-single,function-mask", &mask) ||
	    mask != 0x7f0 || of_address_to_resource(np, 0, &res) ||
	    res.start != 0x10ff0000 || res.end < res.start ||
	    resource_size(&res) < 24)
		goto put_node;
	check = devm_kzalloc(dev, sizeof(*check), GFP_KERNEL);
	if (!check) {
		ret = -ENOMEM;
		goto put_node;
	}
	values[0] = check->init;
	values[1] = check->legacy;
	values[2] = check->hs;
	for (i = 0; i < (cfg->highspeed ? 3 : 2); ++i) {
		if (device_property_count_u32(dev, names[i]) != 6)
			goto put_node;
		ret = device_property_read_u32_array(dev, names[i], values[i], 6);
		if (ret)
			goto put_node;
		ret = -EINVAL;
		for (j = 0; j < 6; ++j)
			if (values[i][j] & ~0x7f0U)
				goto put_node;
	}
	check->regs = devm_ioremap(dev, res.start, 24);
	if (!check->regs) {
		ret = -ENOMEM;
		goto put_node;
	}
	cfg->pad_check = check;
	ret = 0;
put_node:
	of_node_put(np);
	return ret;
}

/* Always read, including when pinctrl_select_state returned a cached success.
 * Expected values come from the reviewed board profile, not timing guesses.
 */
static int oet_mmc_verify_pads(struct oet_mmc_ios_config *cfg,
			       struct pinctrl_state *state)
{
	struct oet_mmc_pad_check *check = cfg->pad_check;
	const u32 *expected;
	unsigned int i;

	if (!check || !check->regs)
		return -EINVAL;
	if (state == cfg->init)
		expected = check->init;
	else if (state == cfg->legacy)
		expected = check->legacy;
	else if (cfg->highspeed && state == cfg->hs)
		expected = check->hs;
	else
		return -EINVAL;
	for (i = 0; i < 6; ++i)
		if ((readl(check->regs + i * 4) & 0x7f0) != expected[i])
			return -EIO;
	return 0;
}

static int oet_mmc_parse_diagnostic(struct device *dev,
		struct oet_mmc_ios_config *cfg, u32 maximum)
{
	struct oet_mmc_read_diagnostic *d;

	if (!device_property_read_bool(dev, "uniview,diagnostic-read"))
		return 0;
	if (cfg->enumerate || cfg->qualify_pads || maximum != 400000 ||
	    device_property_read_bool(dev, "cap-mmc-highspeed"))
		return -EINVAL;
	d = devm_kzalloc(dev, sizeof(*d), GFP_KERNEL);
	if (!d)
		return -ENOMEM;
	if (device_property_count_u32(dev, "uniview,expected-cid") != 4 ||
	    device_property_count_u32(dev, "uniview,expected-csd") != 4 ||
	    device_property_read_u32_array(dev, "uniview,expected-cid", d->cid, 4) ||
	    device_property_read_u32_array(dev, "uniview,expected-csd", d->csd, 4) ||
	    !oet_mmc_cid_matches(d->cid, d->cid) ||
	    !oet_mmc_cid_matches(d->csd, d->csd) ||
	    device_property_read_u32(dev, "uniview,expected-sectors", &d->sectors) ||
	    d->sectors != 7733248 ||
	    device_property_read_u32(dev, "uniview,read-first-sector", &d->window.first_sector) ||
	    device_property_read_u32(dev, "uniview,read-sector-count", &d->window.sector_count) ||
	    !d->window.sector_count || d->window.sector_count > 16 ||
	    d->window.first_sector >= d->sectors ||
	    d->window.sector_count > d->sectors - d->window.first_sector)
		return -EINVAL;
	d->window.remaining_requests = d->window.sector_count;
	d->metadata_attempts = 1;
	d->flow.cmd1_remaining = 250;
	cfg->diagnostic = d;
	return 0;
}

static unsigned int oet_mmc_diag_elapsed(struct oet_mmc_read_diagnostic *d)
{
	s64 elapsed;

	if (!d->ocr_started)
		return 0;
	elapsed = ktime_ms_delta(ktime_get(), d->ocr_started);
	return elapsed < 0 || elapsed > 1000 ? 1000 : (unsigned int)elapsed;
}

static int oet_mmc_diagnostic_request(struct dw_mci *host, struct mmc_request *mrq)
{
	struct oet_mmc_ios_config *cfg = host->priv;
	struct oet_mmc_read_diagnostic *d = cfg->diagnostic;
	struct mmc_ios *ios = &host->mmc->ios;
	struct oet_mmc_read_shape r = {};

	if (!d || d->pending != mrq || !mrq->cmd ||
	    ios->clock != 400000 || host->mmc->actual_clock != 400000 ||
	    ios->bus_width != MMC_BUS_WIDTH_1 || ios->timing != MMC_TIMING_LEGACY ||
	    ios->vdd != 21 || ios->power_mode != MMC_POWER_ON ||
	    ios->signal_voltage != MMC_SIGNAL_VOLTAGE_330)
		return -EPERM;
	r.opcode = mrq->cmd->opcode;
	r.argument = mrq->cmd->arg;
	r.command_flags = mrq->cmd->flags;
	r.has_sbc = !!mrq->sbc;
	r.has_stop = !!mrq->stop;
	if (mrq->data) {
		if (!mrq->data->sg || mrq->data->sg_len != 1 ||
		    sg_virt(mrq->data->sg) != d->buffer)
			return -EPERM;
		r.data_flags = mrq->data->flags;
		r.block_bytes = mrq->data->blksz;
		r.blocks = mrq->data->blocks;
		r.sg_entries = mrq->data->sg_len;
		r.sg_bytes = mrq->data->sg->length;
	}
	if (d->flow.stage < OET_MMC_BOOT_METADATA) {
		d->token = oet_mmc_admit_boot_command(&d->flow, &r, oet_mmc_diag_elapsed(d));
		return d->token ? 0 : -EPERM;
	}
	if (d->flow.stage != OET_MMC_BOOT_METADATA)
		return -EPERM;
	if (d->checking_status)
		return !mrq->data && !r.has_sbc && !r.has_stop && r.opcode == 13 &&
		       r.argument == 0x10000 && r.command_flags == 0x195 ? 0 : -EPERM;
	if (!d->window.card_sectors)
		return oet_mmc_admit_bootstrap_ext_csd(d->cid, d->observed_cid,
			&d->metadata_attempts, &r) ? 0 : -EPERM;
	return r.opcode == 17 && oet_mmc_admit_initial_read(&d->window, &r) ? 0 : -EPERM;
}

static int oet_mmc_diag_command(struct dw_mci *host, u32 opcode, u32 argument,
		u32 flags, bool data_read, u32 *response)
{
	struct oet_mmc_ios_config *cfg = host->priv;
	struct oet_mmc_read_diagnostic *d = cfg->diagnostic;
	struct mmc_command cmd = { .opcode = opcode, .arg = argument, .flags = flags };
	struct mmc_request mrq = { .cmd = &cmd };
	struct mmc_data data = {};
	struct scatterlist sg;
	bool boot = d->flow.stage < OET_MMC_BOOT_METADATA;
	int ret;

	if (data_read) {
		memset(d->buffer, 0, 512);
		sg_init_one(&sg, d->buffer, 512);
		data.blksz = 512;
		data.blocks = 1;
		data.flags = MMC_DATA_READ;
		data.timeout_ns = 1000000000;
		data.sg = &sg;
		data.sg_len = 1;
		mrq.data = &data;
	}
	d->pending = &mrq;
	d->token = 0;
	ret = dw_mci_submit_unregistered_request(host, &mrq, 2000);
	d->pending = NULL;
	if (ret)
		return ret;
	if (boot) {
		if (!oet_mmc_complete_boot_command(&d->flow, d->token, 0, cmd.resp,
				d->cid, d->csd, oet_mmc_diag_elapsed(d)))
			return -EPROTO;
	} else if ((cmd.resp[0] & 0xffffa0e0U) ||
		   (d->checking_status && !mmc_ready_for_data(cmd.resp[0]))) {
		return -EPROTO;
	}
	if (response)
		memcpy(response, cmd.resp, sizeof(cmd.resp));
	return 0;
}

static int oet_mmc_run_diagnostic(struct dw_mci *host)
{
	static const u32 opcodes[] = {0, 1, 2, 3, 9, 7, 13};
	static const u32 flags[] = {0xc0, 0xe1, 7, 0x15, 7, 0x15, 0x195};
	struct oet_mmc_ios_config *cfg = host->priv;
	struct oet_mmc_read_diagnostic *d = cfg->diagnostic;
	struct mmc_host *mmc = host->mmc;
	unsigned int stage, i;
	u32 response[4], argument;
	int ret, finish;

	cfg->quiesced = false;
	if (!d || pm_runtime_enabled(host->dev) || !IS_ERR(mmc->supply.vmmc) ||
	    !IS_ERR(mmc->supply.vqmmc) || mmc->f_min > 400000 || mmc->f_max < 400000)
		return -EOPNOTSUPP;
	d->buffer = kzalloc(512, GFP_KERNEL);
	if (!d->buffer)
		return -ENOMEM;
	mmc_claim_host(mmc);
	mmc->f_init = 400000;
	mmc->ios = (struct mmc_ios) {
		.clock = 0, .vdd = 21, .bus_mode = MMC_BUSMODE_OPENDRAIN,
		.chip_select = MMC_CS_HIGH, .power_mode = MMC_POWER_UP,
		.bus_width = MMC_BUS_WIDTH_1, .timing = MMC_TIMING_LEGACY,
		.signal_voltage = MMC_SIGNAL_VOLTAGE_330, .power_delay_ms = 10,
	};
	mmc->ops->set_ios(mmc, &mmc->ios);
	ret = host->ios_error;
	if (ret)
		goto done;
	ret = mmc->ops->start_signal_voltage_switch(mmc, &mmc->ios);
	if (ret)
		goto done;
	mmc_delay(10);
	mmc->ios.power_mode = MMC_POWER_ON;
	mmc->ios.clock = 400000;
	mmc->ops->set_ios(mmc, &mmc->ios);
	ret = host->ios_error;
	if (ret)
		goto done;
	mmc_delay(10);
	while (d->flow.stage < OET_MMC_BOOT_METADATA) {
		stage = d->flow.stage;
		if (stage == OET_MMC_BOOT_OCR && !d->ocr_started)
			d->ocr_started = ktime_get();
		argument = stage == OET_MMC_BOOT_OCR ? 0x40300000 :
			   stage >= OET_MMC_BOOT_RCA ? 0x10000 : 0;
		ret = oet_mmc_diag_command(host, opcodes[stage], argument, flags[stage], false, response);
		if (ret)
			goto done;
		if (stage == OET_MMC_BOOT_CID)
			memcpy(d->observed_cid, response, sizeof(response));
		if (stage == OET_MMC_BOOT_IDLE || stage == OET_MMC_BOOT_RCA) {
			mmc_delay(1);
			if (stage == OET_MMC_BOOT_IDLE)
				mmc->ios.chip_select = MMC_CS_DONTCARE;
			else
				mmc->ios.bus_mode = MMC_BUSMODE_PUSHPULL;
			mmc->ops->set_ios(mmc, &mmc->ios);
			ret = host->ios_error;
			if (ret)
				goto done;
		}
		if (d->flow.stage == OET_MMC_BOOT_OCR)
			usleep_range(4000, 5000);
	}
	ret = oet_mmc_diag_command(host, 8, 0, 0xb5, true, NULL);
	if (ret)
		goto done;
	if (!oet_mmc_bind_read_window(&d->window, d->cid, d->observed_cid,
			d->flow.ocr, d->buffer, 512, d->sectors)) {
		ret = -EPROTO;
		goto done;
	}
	for (i = 0; i < d->window.sector_count; ++i) {
		ret = oet_mmc_diag_command(host, 17, d->window.first_sector + i, 0xb5, true, NULL);
		if (ret)
			goto done;
		dev_info(host->dev, "OET_MMC_READ sector=%u crc32=%08x\n",
			 d->window.first_sector + i, crc32_le(~0U, d->buffer, 512) ^ ~0U);
	}
	d->checking_status = true;
	ret = oet_mmc_diag_command(host, 13, 0x10000, 0x195, false, NULL);
	d->checking_status = false;
done:
	finish = dw_mci_finish_unregistered_host(host);
	if (finish)
		panic("OET_MMC_DIAGNOSTIC_UNSAFE_EXIT request=%d finish=%d", ret, finish);
	cfg->quiesced = true;
	mmc_release_host(mmc);
	kfree(d->buffer);
	d->buffer = NULL;
	if (!ret)
		dev_info(host->dev, "OET_MMC_READ_DIAGNOSTIC_PASS sectors=%u\n", d->window.sector_count);
	return ret ? ret : -ECANCELED;
}

static int oet_mmc_parse(struct dw_mci *host)
{
	struct device *dev = host->dev;
	struct oet_mmc_ios_config *cfg;
	static const char *const unsupported[] = {
		"mmc-hs200-1_8v", "mmc-hs200-1_2v", "mmc-hs400-1_8v",
		"mmc-hs400-1_2v", "mmc-ddr-1_8v", "mmc-ddr-1_2v",
		"cap-mmc-hw-reset", "full-pwr-cycle"
	};
	u32 width, maximum;
	struct clk *ciu;
	unsigned int i;
	int ret;

	/* No guessed clock/pad defaults; reject the old vendor DT unchanged. */
	if (host->fifo_depth != 256 || !host->rstc ||
	    device_property_read_u32(dev, "bus-width", &width) || width != 4 ||
	    device_property_read_u32(dev, "max-frequency", &maximum) ||
	    !maximum || maximum > 52000000 ||
	    !device_property_read_bool(dev, "non-removable") ||
	    !device_property_read_bool(dev, "no-sd") ||
	    !device_property_read_bool(dev, "no-sdio"))
		return -EINVAL;
	for (i = 0; i < ARRAY_SIZE(unsupported); ++i)
		if (device_property_present(dev, unsupported[i]))
			return -EOPNOTSUPP;
	ciu = devm_clk_get(dev, "ciu");
	if (IS_ERR(ciu))
		return dev_err_probe(dev, PTR_ERR(ciu),
				     "explicit ciu clock required\n");
	cfg = devm_kzalloc(dev, sizeof(*cfg), GFP_KERNEL);
	if (!cfg)
		return -ENOMEM;
	cfg->enumerate = device_property_read_bool(dev, "uniview,allow-card-enumeration");
	cfg->qualify_pads = device_property_read_bool(dev, "uniview,qualify-low-speed-pads");
	if (cfg->qualify_pads && (cfg->enumerate || maximum != 400000 ||
	    device_property_read_bool(dev, "cap-mmc-highspeed")))
		return -EINVAL;
	ret = oet_mmc_parse_diagnostic(dev, cfg, maximum);
	if (ret)
		return ret;
	if (!cfg->enumerate && !cfg->qualify_pads && !cfg->diagnostic) {
		host->priv = cfg;
		return 0;
	}
	cfg->highspeed = device_property_read_bool(dev, "cap-mmc-highspeed");
	ret = oet_read_phase(dev, "clk-phase-legacy", cfg->legacy_phase);
	if (ret)
		return ret;
	if (cfg->highspeed) {
		ret = oet_read_phase(dev, "clk-phase-mmc-hs", cfg->hs_phase);
		if (ret)
			return ret;
	}
	cfg->pins = devm_pinctrl_get(dev);
	if (IS_ERR(cfg->pins))
		return PTR_ERR(cfg->pins);
	cfg->init = pinctrl_lookup_state(cfg->pins, "mmc-init");
	cfg->legacy = pinctrl_lookup_state(cfg->pins, "mmc-legacy");
	if (IS_ERR(cfg->init))
		return PTR_ERR(cfg->init);
	if (IS_ERR(cfg->legacy))
		return PTR_ERR(cfg->legacy);
	if (cfg->highspeed) {
		cfg->hs = pinctrl_lookup_state(cfg->pins, "mmc-hs");
		if (IS_ERR(cfg->hs))
			return PTR_ERR(cfg->hs);
	}
	ret = oet_mmc_parse_pad_check(dev, cfg);
	if (ret)
		return ret;
	host->priv = cfg;
	return 0;
}

static int oet_mmc_checked_ios(struct dw_mci *host, struct mmc_ios *ios)
{
	struct oet_mmc_ios_config *cfg = host->priv;
	struct pinctrl_state *state;
	u32 *phase, value;
	int ret;

	/* Let common core shutdown run; no phase change needed when clock is off. */
	if (ios->power_mode == MMC_POWER_OFF || !ios->clock)
		return 0;
	if (ios->timing == MMC_TIMING_LEGACY) {
		state = ios->clock <= 400000 ? cfg->init : cfg->legacy;
		phase = cfg->legacy_phase;
	} else if (ios->timing == MMC_TIMING_MMC_HS && cfg->highspeed) {
		state = cfg->hs;
		phase = cfg->hs_phase;
	} else {
		return -EOPNOTSUPP;
	}
	/* Core ownership is required. Do not stop an active transfer. */
	/* using_dma records the previous transfer and is not cleared at completion. */
	if (host->mrq || host->cmd || host->data || host->state != STATE_IDLE ||
	    (mci_readl(host, STATUS) & 0x6f0) ||
	    (mci_readl(host, IDSTS) & GENMASK(16, 13)))
		return -EBUSY;
	if (mci_readl(host, BMOD) & BIT(7)) {
		if (!host->dma_ops || !host->dma_ops->stop)
			return -EBUSY;
		host->dma_ops->stop(host);
	}
	ret = readl_poll_timeout(host->regs + SDMMC_CTRL, value, !(value & 7), 10, 500000);
	if (ret)
		return ret;
	ret = readl_poll_timeout(host->regs + SDMMC_BMOD, value, !(value & (BIT(0) | BIT(7))), 10, 500000);
	if (ret)
		return ret;
	ret = oet_dv300_mmc_prepare(host);
	if (ret)
		return ret;
	ret = pinctrl_select_state(cfg->pins, state);
	if (ret)
		return ret;
	ret = oet_mmc_verify_pads(cfg, state);
	if (ret)
		return ret;
	return oet_dv300_mmc_set_phase(host, phase[0], phase[1]);
}

/* First enumeration stage only. High-speed/live voltage switching remains
 * unqualified; never fall through to the generic non330 => 1.8 V behavior.
 * The checked-IOS core latches any failure, including a pinctrl error.
 */
static int oet_mmc_switch_voltage(struct dw_mci *host, struct mmc_ios *ios)
{
	struct oet_mmc_ios_config *cfg = host->priv;
	int ret;

	if (!cfg || (!cfg->enumerate && !cfg->diagnostic) ||
	    ios->signal_voltage != MMC_SIGNAL_VOLTAGE_330 ||
	    ios->power_mode != MMC_POWER_UP || ios->clock ||
	    ios->timing != MMC_TIMING_LEGACY || host->mmc->f_init != 400000)
		return -EOPNOTSUPP;
	/* No independent board VQMMC provider has been identified. Refuse
	 * silently ignoring a newly supplied regulator or guessing its use.
	 */
	if (!IS_ERR(host->mmc->supply.vqmmc))
		return -EOPNOTSUPP;
	if (host->mrq || host->cmd || host->data || host->state != STATE_IDLE)
		return -EBUSY;
	ret = oet_dv300_mmc_initial_voltage(host);
	if (ret)
		return ret;
	ret = pinctrl_select_state(cfg->pins, cfg->init);
	if (ret)
		return ret;
	return oet_mmc_verify_pads(cfg, cfg->init);
}

/* OBSERVED source: public HIMCI himci_sys_ctrl_init holds CRG reset for
 * 100 us. This follows that sequence, not a documented silicon minimum.
 * Physical timing and post-reset state still require qualification.
 */
static int oet_mmc_reset(struct dw_mci *host)
{
	int ret;

	if (!host->rstc)
		return -EINVAL;
	/* Require readable request state before changing it. Status is not
	 * proof of reset completion; controller idle is checked separately.
	 */
	ret = reset_control_status(host->rstc);
	if (ret < 0)
		return ret;
	ret = reset_control_assert(host->rstc);
	if (ret)
		return ret;
	ret = reset_control_status(host->rstc);
	if (ret <= 0)
		return ret < 0 ? ret : -EIO;
	udelay(100);
	ret = reset_control_deassert(host->rstc);
	if (ret)
		return ret;
	ret = reset_control_status(host->rstc);
	return ret < 0 ? ret : (ret ? -EIO : 0);
}

/* Isolated probe experiment, before DMA setup or MMC host registration.
 * No mmc_host/IOS API is used here. No card clock enable or card command.
 * Success reports register programming, never electrical qualification.
 */
static int oet_mmc_qualify_pads(struct dw_mci *host)
{
	struct oet_mmc_ios_config *cfg = host->priv;
	struct oet_mmc_pad_check *check = cfg->pad_check;
	u32 before[6], after;
	unsigned int i;
	int ret;

	if (!check || !check->regs || cfg->enumerate)
		return -EINVAL;
	if (mci_readl(host, CLKENA) & BIT(0))
		return -EBUSY;
	for (i = 0; i < 6; ++i)
		before[i] = readl(check->regs + i * 4);
	ret = oet_dv300_mmc_initial_voltage(host);
	if (ret)
		return ret;
	ret = pinctrl_select_state(cfg->pins, cfg->init);
	if (ret)
		return ret;
	ret = oet_mmc_verify_pads(cfg, cfg->init);
	if (ret)
		return ret;
	for (i = 0; i < 6; ++i) {
		after = readl(check->regs + i * 4);
		if (after != ((before[i] & ~0x7f0U) | check->init[i]))
			return -EIO;
		dev_info(host->dev, "OET_MMC_PAD_WORD index=%u before=%08x after=%08x\n",
			 i, before[i], after);
	}
	if (mci_readl(host, CLKENA) & BIT(0))
		return -EBUSY;
	ret = oet_dv300_mmc_set_phase(host, cfg->legacy_phase[0], cfg->legacy_phase[1]);
	if (ret)
		return ret;
	return (mci_readl(host, CLKENA) & BIT(0)) ? -EBUSY : 0;
}

static int oet_mmc_init(struct dw_mci *host)
{
	struct oet_mmc_ios_config *cfg = host->priv;
	int ret;

	cfg->quiesced = false;
	ret = oet_dv300_mmc_prepare(host);
	if (ret)
		return ret;
	if (!cfg->enumerate && !cfg->diagnostic) {
		if (cfg->qualify_pads) {
			ret = oet_mmc_qualify_pads(host);
			if (ret)
				return ret;
		}
		ret = oet_dv300_mmc_quiesce(host);
		if (ret)
			return ret;
		cfg->quiesced = true;
		if (cfg->qualify_pads)
			dev_info(host->dev, "OET_MMC_PAD_REVIEW_PASS sample=%u drive=%u\n",
				 cfg->legacy_phase[0], cfg->legacy_phase[1]);
		else
			dev_info(host->dev, "OET_MMC_CONTROLLER_ONLY_PASS fifo_depth=%u\n",
				 host->fifo_depth);
		/* The core unwinds clocks before DMA init or mmc_add_host. This
		 * is an intentional diagnostic exit, not a working card driver.
		 */
		return -ECANCELED;
	}
	return 0;
}

/* Diagnostic policy: stop before unqualified clock cleanup. This does not
 * stop inherited DMA or claim physical recovery. See ADR0001. The candidate
 * uses panic timeout0; a fresh stock boot is required after investigation.
 */
static void oet_mmc_abort_probe(struct dw_mci *host, int error)
{
	struct oet_mmc_ios_config *cfg = host->priv;

	if (!cfg->enumerate && !cfg->quiesced)
		panic("OET_MMC_UNSAFE_CLOCK_STOP error=%d; controller state unqualified",
		      error);
}

static const struct dw_mci_drv_data oet_mmc_data = {
	.parse_dt = oet_mmc_parse,
	.abort_probe = oet_mmc_abort_probe,
	.reset_checked = oet_mmc_reset,
	.init = oet_mmc_init,
	.set_ios_checked = oet_mmc_checked_ios,
	.switch_voltage = oet_mmc_switch_voltage,
};

static const struct dw_mci_drv_data oet_mmc_diagnostic_data = {
 .parse_dt = oet_mmc_parse,
 .abort_probe = oet_mmc_abort_probe,
 .reset_checked = oet_mmc_reset,
 .init = oet_mmc_init,
 .set_ios_checked = oet_mmc_checked_ios,
 .switch_voltage = oet_mmc_switch_voltage,
 .request_checked = oet_mmc_diagnostic_request,
 .run_unregistered = oet_mmc_run_diagnostic,
};

static int oet_mmc_probe(struct platform_device *pdev)
{
	return dw_mci_pltfm_register(pdev,
		device_property_read_bool(&pdev->dev, "uniview,diagnostic-read") ?
		&oet_mmc_diagnostic_data : &oet_mmc_data);
}

static const struct of_device_id oet_mmc_match[] = {
	{ .compatible = "uniview,oet213h-dw-mshc-experimental" },
	{}
};
MODULE_DEVICE_TABLE(of, oet_mmc_match);
static struct platform_driver oet_mmc_driver = {
	.probe = oet_mmc_probe,
	.remove = dw_mci_pltfm_remove,
	.driver = { .name = "oet213h-mmc-experimental", .of_match_table = oet_mmc_match },
};
module_platform_driver(oet_mmc_driver);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Experimental OET-213H MMC adapter; clock/pad/transfer qualification pending");
