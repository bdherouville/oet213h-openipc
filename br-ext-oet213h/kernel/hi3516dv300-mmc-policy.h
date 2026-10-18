/* SPDX-License-Identifier: MIT */
#ifndef OET_HI3516DV300_MMC_POLICY_H
#define OET_HI3516DV300_MMC_POLICY_H

/* Pure CMD6 argument policy for the first 400kHz diagnostic, NOT production.
 * OBSERVED source: pinned mmc.c/mmc_ops.c initial legacy path; captured EXT_CSD
 * rev7/structure2/type57/partition38 and power-class26_360=22. See docs/06.
 * Caller must supply a freshly read, identity-bound EXT_CSD and current host
 * state, and separately gate opcode, data direction, response flags, lifecycle,
 * retries and all other commands. This helper grants no hardware authorization.
 * Return1 admits only the argument; return0 denies. No MMIO or card access.
 */
static inline int oet_mmc_initial_switch_allowed(unsigned int argument,
        const unsigned char *ext, unsigned int ext_bytes,
        unsigned int clock_hz, unsigned int vdd_index,
        unsigned int width_bits, unsigned int legacy_timing)
{
    unsigned int index, value;

    if (!ext || ext_bytes != 512 || clock_hz != 400000 || vdd_index != 21 ||
        (width_bits != 1 && width_bits != 4) || legacy_timing != 1)
        return 0;
    /* Exact acquired diagnostic profile. A changed card/profile needs review.
     * PART_CONFIG writes are unnecessary for its already-selected user area.
     */
    if (ext[192] != 7 || ext[194] != 2 || ext[196] != 0x57 || ext[179] != 0x38)
        return 0;
    /* WRITE_BYTE access3, normal command set1, all reserved argument bits0.
     * RMW/switch-command-set forms never inherit this byte-write admission.
     */
    if ((argument & 0xff0000ffU) != 0x03000001U)
        return 0;
    index = (argument >> 16) & 0xff;
    value = (argument >> 8) & 0xff;
    switch (index) {
    case 175: /* ERASE_GROUP_DEF; core documents reset/power-off loss. */
        return value == 1;
    case 34: /* POWER_ON notification only; shutdown values are not covered. */
        return value == 1;
    case 183: /* Four-bit SDR selection or one-bit verification fallback. */
        return value == 0 || value == 1;
    case 187: /* <=26MHz, VDD21, four-bit power class from acquired table. */
        return width_bits == 4 && ext[203] == 0x22 && value == 2;
    case 161: /* HPI management only if advertised; quirks may disable its use. */
        return (ext[503] & 1) && value == 1;
    case 33: /* CACHE_CTRL only if a nonzero cache capacity was reported. */
        return (ext[249] || ext[250] || ext[251] || ext[252]) && value == 1;
    default:
        /* Includes PART_CONFIG, boot/write-protect, reset-function, sanitize,
         * cache flush, HS_TIMING and any unreviewed field/value.
         */
        return 0;
    }
}

/* Source-shaped data request, copied/validated by a future kernel adapter.
 * OBSERVED pinned core.h/mmc_ops.c: R1|SPI_R1|ADTC=0xb5, READ=0x200.
 * The SPI response annotation is present even on this native host; it does
 * not authorize SPI operations. Only EXT_CSD and single-sector user reads.
 */
struct oet_mmc_read_shape {
    unsigned int opcode, argument, command_flags, data_flags;
    unsigned int block_bytes, blocks, sg_entries, sg_bytes;
    unsigned int has_sbc, has_stop;
};

struct oet_mmc_read_window {
    unsigned int first_sector, sector_count, card_sectors;
    unsigned int remaining_requests;
};

static inline int oet_mmc_single_read_shape(const struct oet_mmc_read_shape *r)
{
    return r && r->command_flags == 0xb5 && r->data_flags == 0x200 &&
           r->block_bytes == 512 && r->blocks == 1 && r->sg_entries == 1 &&
           r->sg_bytes == 512 && !r->has_sbc && !r->has_stop;
}

static inline int oet_mmc_cid_matches(const unsigned int *expected,
                                     const unsigned int *observed)
{
    unsigned int any = 0, i;
    if (!expected || !observed)
        return 0;
    for (i = 0; i < 4; ++i) {
        if (expected[i] != observed[i])
            return 0;
        any |= expected[i];
    }
    return any != 0;
}

/* Metadata bootstrap only, after fresh CID matching and card selection.
 * Allows one EXT_CSD attempt per token; never admits CMD17 or CMD6. The caller
 * owns a separate <=64-attempt budget and validates response/data completion.
 * Capacity is not yet known and no user-sector window is implied.
 */
static inline int oet_mmc_admit_bootstrap_ext_csd(const unsigned int *expected_cid,
        const unsigned int *observed_cid, unsigned int *remaining_attempts,
        const struct oet_mmc_read_shape *request)
{
    if (!remaining_attempts || !*remaining_attempts || *remaining_attempts > 64 ||
        !oet_mmc_cid_matches(expected_cid, observed_cid) ||
        !oet_mmc_single_read_shape(request) || request->opcode != 8 ||
        request->argument)
        return 0;
    --*remaining_attempts;
    return 1;
}

/* DERIVED diagnostic limits: <=16 sectors in the reviewed user-area window,
 * <=64 admitted data requests including retries/EXT_CSD reads. No successful
 * completion is inferred. Caller owns/serializes the budget and must establish
 * card identity, block addressing, selected user partition and lifecycle stage.
 * Rejected requests leave the budget unchanged; admitted attempts consume one.
 */
static inline int oet_mmc_admit_initial_read(struct oet_mmc_read_window *window,
                                            const struct oet_mmc_read_shape *request)
{
    if (!window || !request || !window->remaining_requests ||
        window->remaining_requests > 64 || !window->sector_count ||
        window->sector_count > 16 || window->first_sector >= window->card_sectors ||
        window->sector_count > window->card_sectors - window->first_sector)
        return 0;
    if (!oet_mmc_single_read_shape(request))
        return 0;
    if (request->opcode == 8) {
        if (request->argument)
            return 0;
    } else if (request->opcode == 17) {
        if (request->argument < window->first_sector ||
            request->argument - window->first_sector >= window->sector_count)
            return 0;
    } else {
        return 0;
    }
    --window->remaining_requests;
    return 1;
}
/* Bind an unused read window to fresh card metadata. Expected CID/capacity
 * come from reviewed private evidence, never a model-name match. CID words
 * use the same numeric order as native mmc_command.resp[0..3]. This compares
 * identity; it is not cryptographic authentication or proof of capture freshness.
 * OBSERVED pinned mmc.c: EXT_CSD SEC_CNT[212..215] is little endian.
 * DOCUMENTED by pinned MMC headers/core: OCR bit31 ready, bit30 sector mode,
 * bit21 the selected 3.3-3.4V OCR range. This is not a rail measurement.
 * Caller owns initialization/selection, current bus state and fresh responses.
 * Existing bound windows cannot be rebound; failures do not mutate state.
 */
static inline int oet_mmc_bind_read_window(struct oet_mmc_read_window *window,
        const unsigned int *expected_cid, const unsigned int *observed_cid,
        unsigned int ocr, const unsigned char *ext, unsigned int ext_bytes,
        unsigned int expected_sectors)
{
    unsigned int sectors;

    if (!window || !expected_cid || !observed_cid || !ext || ext_bytes != 512 ||
        window->card_sectors || !window->remaining_requests ||
        window->remaining_requests > 64 || !window->sector_count ||
        window->sector_count > 16 || !expected_sectors)
        return 0;
    if (!oet_mmc_cid_matches(expected_cid, observed_cid) ||
        (ocr & 0xc0200000U) != 0xc0200000U)
        return 0;
    /* Exact reviewed card profile and user-area partition access0. No switch
     * command is authorized to fix a mismatch. Timing/width are caller-owned.
     */
    if (ext[192] != 7 || ext[194] != 2 || ext[196] != 0x57 || ext[179] != 0x38)
        return 0;
    sectors = (unsigned int)ext[212] | ((unsigned int)ext[213] << 8) |
              ((unsigned int)ext[214] << 16) | ((unsigned int)ext[215] << 24);
    if (sectors != expected_sectors || window->first_sector >= sectors ||
        window->sector_count > sectors - window->first_sector)
        return 0;
    window->card_sectors = sectors;
    return 1;
}
/* Initial native control-command progression, prior to metadata reads.
 * OBSERVED pinned mmc_ops.c/core.h: CMD0 c0, CMD1 e1, CID/CSD07,
 * RCA/select15; CMD13 uses R1|SPI_R2|AC195. RCA1 matches mmc.c.
 * DERIVED diagnostic restriction: no retries except bounded CMD1 readiness;
 * <=250 CMD1 attempts, <=1000ms elapsed since first CMD1 (caller clock).
 * Caller serializes admission/completion, supplies actual completion errors
 * and raw response words, and owns bus mode, timing, buffers and retirement.
 */
enum oet_mmc_boot_stage {
    OET_MMC_BOOT_IDLE, OET_MMC_BOOT_OCR, OET_MMC_BOOT_CID,
    OET_MMC_BOOT_RCA, OET_MMC_BOOT_CSD, OET_MMC_BOOT_SELECT,
    OET_MMC_BOOT_STATUS, OET_MMC_BOOT_METADATA, OET_MMC_BOOT_FAILED
};
struct oet_mmc_boot_flow {
    enum oet_mmc_boot_stage stage;
    unsigned int inflight, token, cmd1_remaining, ocr;
};

/* Zero return denies and permanently fails this flow. Successful admission
 * returns a generation token which must accompany exactly one completion.
 * Initialize stage IDLE, inflight/token/ocr0, cmd1_remaining1..250 once.
 */
static inline unsigned int oet_mmc_admit_boot_command(struct oet_mmc_boot_flow *f,
        const struct oet_mmc_read_shape *r, unsigned int cmd1_elapsed_ms)
{
    static const unsigned int opcodes[] = {0, 1, 2, 3, 9, 7, 13};
    static const unsigned int flags[] = {0xc0, 0xe1, 7, 0x15, 7, 0x15, 0x195};
    unsigned int argument;
    if (!f)
        return 0;
    if (!r || (unsigned int)f->stage > OET_MMC_BOOT_STATUS || f->inflight ||
        f->token >= 256 || r->data_flags || r->block_bytes || r->blocks ||
        r->sg_entries || r->sg_bytes || r->has_sbc || r->has_stop)
        goto failed;
    argument = f->stage == OET_MMC_BOOT_OCR ? 0x40300000U :
               f->stage >= OET_MMC_BOOT_RCA ? 0x10000U : 0;
    if (r->opcode != opcodes[f->stage] || r->command_flags != flags[f->stage] ||
        r->argument != argument)
        goto failed;
    if (f->stage == OET_MMC_BOOT_OCR) {
        if (!f->cmd1_remaining || f->cmd1_remaining > 250 || cmd1_elapsed_ms >= 1000)
            goto failed;
        --f->cmd1_remaining;
    }
    f->inflight = 1;
    return ++f->token;
failed:
    f->stage = OET_MMC_BOOT_FAILED;
    return 0;
}

static inline int oet_mmc_complete_boot_command(struct oet_mmc_boot_flow *f,
        unsigned int token, int command_error, const unsigned int *response,
        const unsigned int *expected_cid, const unsigned int *expected_csd,
        unsigned int cmd1_elapsed_ms)
{
    if (!f)
        return 0;
    if ((unsigned int)f->stage > OET_MMC_BOOT_STATUS || !f->inflight || !token ||
        token != f->token || command_error || !response)
        goto failed;
    f->inflight = 0;
    switch (f->stage) {
    case OET_MMC_BOOT_OCR:
        if (cmd1_elapsed_ms >= 1000)
            goto failed;
        if (!(response[0] & 0x80000000U)) {
            if (!f->cmd1_remaining)
                goto failed;
            return 1; /* Still in OCR; caller delays before another attempt. */
        }
        if ((response[0] & 0xc0200000U) != 0xc0200000U)
            goto failed;
        f->ocr = response[0];
        break;
    case OET_MMC_BOOT_CID:
        if (!oet_mmc_cid_matches(expected_cid, response))
            goto failed;
        break;
    case OET_MMC_BOOT_CSD:
        if (!oet_mmc_cid_matches(expected_csd, response))
            goto failed;
        break;
    case OET_MMC_BOOT_RCA:
    case OET_MMC_BOOT_SELECT:
    case OET_MMC_BOOT_STATUS:
        /* Conservative diagnostic: error/locked/erase/switch/exception/app
         * status refuses progression. No guessed pre/post command state for
         * CMD3/7: a following CMD13 proves READY_FOR_DATA and TRAN instead.
         */
        if (response[0] & 0xffffa0e0U)
            goto failed;
        if (f->stage == OET_MMC_BOOT_STATUS &&
            (response[0] & 0x1f00U) != 0x900U)
            goto failed;
        break;
    default:
        break;
    }
    f->stage = (enum oet_mmc_boot_stage)(f->stage + 1);
    return 1;
failed:
    f->stage = OET_MMC_BOOT_FAILED;
    return 0;
}
#endif
