/* SPDX-License-Identifier: GPL-2.0-or-later */
#ifndef OET_HI3516DV300_MMC_H
#define OET_HI3516DV300_MMC_H
struct dw_mci;

/* Experimental controller operations. The caller must own the controller exclusively,
 * have its clocks enabled, and serialize against all requests/DMA. These are
 * not probe registration, card access, pin control or a complete host driver.
 * The isolated MMC candidate links the adapter; the stable diagnostic does not.
 */
int oet_dv300_mmc_prepare(struct dw_mci *host);
/* Only a zero result establishes the sampled idle/CTRL-cleared condition.
 * On failure the caller must not infer permission to gate clocks or recovery.
 * Does not restore previous CTRL, abort transfers, reset or disable clocks.
 */
int oet_dv300_mmc_quiesce(struct dw_mci *host);
int oet_dv300_mmc_set_phase(struct dw_mci *host, unsigned int sample_degrees,
                          unsigned int drive_degrees);
/* Initial 3.3 V controller mode only; card clock must already be stopped.
 * Does not control/measure external supplies or program board pads.
 */
int oet_dv300_mmc_initial_voltage(struct dw_mci *host);
#endif
