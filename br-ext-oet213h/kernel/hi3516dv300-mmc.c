// SPDX-License-Identifier: GPL-2.0-or-later
/* Clean controller operations; board activation awaits clock/pad integration. */
#include <linux/errno.h>
#include <linux/delay.h>
#include <linux/io.h>
#include <linux/mmc/host.h>
#include "dw_mmc.h"
#include "hi3516dv300-mmc.h"
#include "hi3516dv300-tuning.h"

#define OET_MMC_PHASE 0x108
#define OET_MMC_PHASE_MASK 0x03870000U
#define OET_MMC_DTO_FIX BIT(23)

static int oet_dv300_mmc_check(struct dw_mci *host)
{
    u32 status;
    if (!host || !host->regs)
        return -EINVAL;
    /* OBSERVED identity: runtime-evidence mmc_identity_audit_20260909.
     * This intentionally does not claim support for other revisions.
     */
    if (mci_readl(host, VERID) != 0x5342290a ||
        mci_readl(host, HCON) != 0x00c43cc1)
        return -ENODEV;
    /* Supplemental idle checks, not a substitute for caller ownership.
     * DV300 00B06 pp.12-87/98/102/103; observed isolated lab experiments.
     */
    status = mci_readl(host, STATUS);
    if (!(status & BIT(2)) ||
        (status & (GENMASK(29, 17) | 0x6f0)) ||
        (mci_readl(host, CMD) & BIT(31)) ||
        (mci_readl(host, CTRL) & 7) ||
        (mci_readl(host, BMOD) & (BIT(7) | BIT(0))) ||
        (mci_readl(host, IDSTS) & GENMASK(16, 13)))
        return -EBUSY;
    return 0;
}

int oet_dv300_mmc_prepare(struct dw_mci *host)
{
    u32 gpio;
    int ret = oet_dv300_mmc_check(host);

    if (ret)
        return ret;
    /* OBSERVED 256 32-bit words: mmc_fifo_capacity_20260909.
     * Refuse conflicting platform data instead of silently overriding it.
     */
    if (host->fifo_depth && host->fifo_depth != 256)
        return -EINVAL;
    /* OBSERVED source: public HIMCI init sets DTO_FIX_BYPASS at GPIO bit23.
     * Observed board snapshots already have this bit set. No other GPIO
     * bits or global power-switch/pad registers are changed here.
     */
    gpio = mci_readl(host, GPIO);
    mci_writel(host, GPIO, gpio | OET_MMC_DTO_FIX);
    if (!(mci_readl(host, GPIO) & OET_MMC_DTO_FIX))
        return -EIO;
    host->fifo_depth = 256;
    return 0;
}

/* DOCUMENTED: DV300 00B06 p.12-72 clock-stop sequence checks idle,
 * writes MMC_CTRL=0, then permits the caller to disable the CRG clock.
 * Our additional identity/FIFO/IDMAC checks deliberately reject uncertain
 * state. This is not an active-transfer abort or a clock-disable operation.
 */
int oet_dv300_mmc_quiesce(struct dw_mci *host)
{
    int ret = oet_dv300_mmc_check(host);

    if (ret)
        return ret;
    mci_writel(host, CTRL, 0);
    if (mci_readl(host, CTRL) != 0)
        return -EIO;
    /* Read back both the disabled enables and the idle state. Exclusive
     * ownership is still required; reads cannot serialize another actor.
     */
    return oet_dv300_mmc_check(host);
}

int oet_dv300_mmc_set_phase(struct dw_mci *host, unsigned int sample_degrees,
                          unsigned int drive_degrees)
{
    unsigned int word;
    int ret;

    /* Validate before even reading MMIO. */
    if (oet_mmc_phase_word(0, sample_degrees, drive_degrees, &word))
        return -EINVAL;
    ret = oet_dv300_mmc_check(host);
    if (ret)
        return ret;
    oet_mmc_phase_word(readl(host->regs + OET_MMC_PHASE), sample_degrees,
                       drive_degrees, &word);
    writel(word, host->regs + OET_MMC_PHASE);
    if ((readl(host->regs + OET_MMC_PHASE) & OET_MMC_PHASE_MASK) !=
        (word & OET_MMC_PHASE_MASK))
        return -EIO;
    return 0;
}

/* DOCUMENTED mode bit: DV300 00B06 p.12-101. OBSERVED public HIMCI
 * source waits 5..5.5 ms after selecting 3.3 V. This checks controller mode,
 * not the physical VCCQ rail. Only initial, already clock-stopped use is
 * supported here; live 1.8 V transitions need a separate qualified sequence.
 */
int oet_dv300_mmc_initial_voltage(struct dw_mci *host)
{
    u32 uhs;
    int ret = oet_dv300_mmc_check(host);

    if (ret)
        return ret;
    if (mci_readl(host, CLKENA) & BIT(0))
        return -EBUSY;
    uhs = mci_readl(host, UHS_REG);
    mci_writel(host, UHS_REG, uhs & ~BIT(0));
    usleep_range(5000, 5500);
    if (mci_readl(host, UHS_REG) & BIT(0))
        return -EIO;
    if (mci_readl(host, CLKENA) & BIT(0))
        return -EBUSY;
    return oet_dv300_mmc_check(host);
}
