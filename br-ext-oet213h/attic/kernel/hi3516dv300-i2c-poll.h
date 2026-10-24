/* SPDX-License-Identifier: MIT */
/*
 * Bounded PIO polling core for the HiBVT I2C command engine.
 *
 * DOCUMENTED register semantics: Hi3516DV300 User Guide 00B06 pp.12-13,
 * 12-15, 12-19/20 and 12-25.  This is deliberately not an MMIO backend or
 * an I2C adapter.  A future adapter owns serialization and must provide
 * validated callbacks for the mapped controller instance.
 */
#ifndef OET_HI3516DV300_I2C_POLL_H
#define OET_HI3516DV300_I2C_POLL_H

#ifdef __KERNEL__
#include <linux/errno.h>
#include <linux/types.h>
typedef u8 oet_hibvt_u8;
typedef u32 oet_hibvt_u32;
typedef u64 oet_hibvt_u64;
#else
#include <errno.h>
#include <stdint.h>
typedef uint8_t oet_hibvt_u8;
typedef uint32_t oet_hibvt_u32;
typedef uint64_t oet_hibvt_u64;
#endif

#include "hi3516dv300-i2c-plan.h"

#define OET_HIBVT_POLL_PCLK_HZ 50000000U
#define OET_HIBVT_POLL_BUS_HZ 100000U
#define OET_HIBVT_POLL_FIFO_DEPTH 64U
#define OET_HIBVT_POLL_SERVICE_QUANTUM 16U
#define OET_HIBVT_POLL_MAX_ITERATIONS 65536U

/* Controller offsets, DOCUMENTED by the uploaded DV300 manual. */
#define OET_HIBVT_GLB 0x000U
#define OET_HIBVT_SCL_H 0x004U
#define OET_HIBVT_SCL_L 0x008U
#define OET_HIBVT_DATA1 0x010U
#define OET_HIBVT_TXF 0x020U
#define OET_HIBVT_RXF 0x024U
#define OET_HIBVT_CMD_BASE 0x030U
#define OET_HIBVT_LOOP1 0x0b0U
#define OET_HIBVT_DST1 0x0b4U
#define OET_HIBVT_LOOP2 0x0b8U
#define OET_HIBVT_DST2 0x0bcU
#define OET_HIBVT_TX_WATER 0x0c8U
#define OET_HIBVT_RX_WATER 0x0ccU
#define OET_HIBVT_CTRL1 0x0d0U
#define OET_HIBVT_STAT 0x0d8U
#define OET_HIBVT_INTR_RAW 0x0e0U
#define OET_HIBVT_INTR_EN 0x0e4U

#define OET_HIBVT_GLB_ENABLE 0x00000001U
#define OET_HIBVT_GLB_SDA_HOLD_MASK 0x00ffff00U
#define OET_HIBVT_GLB_SDA_HOLD_50MHZ 0x00000a00U
#define OET_HIBVT_CTRL1_START 0x00000001U
#define OET_HIBVT_CTRL1_DMA_MASK 0x00000300U
#define OET_HIBVT_STAT_RX_NOT_EMPTY 0x00010000U
#define OET_HIBVT_STAT_TX_NOT_FULL 0x00080000U
#define OET_HIBVT_STAT_TX_COUNT_MASK 0x00007f00U
#define OET_HIBVT_RAW_ABORT_ACK 0x00000001U
#define OET_HIBVT_RAW_ABORT_ARB 0x00000800U
#define OET_HIBVT_RAW_ABORT_MASK (OET_HIBVT_RAW_ABORT_ACK | OET_HIBVT_RAW_ABORT_ARB)
#define OET_HIBVT_RAW_EXIT 0x00001000U
#define OET_HIBVT_RAW_CLEAR_MASK 0x00001fffU

struct oet_hibvt_poll_backend {
    void *opaque;
    int (*read)(void *opaque, oet_hibvt_u32 offset, oet_hibvt_u32 *value);
    int (*write)(void *opaque, oet_hibvt_u32 offset, oet_hibvt_u32 value);
    oet_hibvt_u64 (*now_us)(void *opaque);
    void (*sleep_us)(void *opaque, oet_hibvt_u32 usec);
};

struct oet_hibvt_poll_config {
    oet_hibvt_u32 pclk_hz;
    oet_hibvt_u32 bus_hz;
    oet_hibvt_u32 deadline_us;
    oet_hibvt_u32 iteration_limit; /* zero selects OET_HIBVT_POLL_MAX_ITERATIONS */
};

struct oet_hibvt_poll_context {
    oet_hibvt_u32 last_raw;
    oet_hibvt_u32 tx_count;
    oet_hibvt_u32 rx_count;
    oet_hibvt_u32 failed;
    int io_error;
};

static inline int oet_hibvt_poll_callback_result(int ret)
{
    return ret > 0 ? -EIO : ret;
}

static inline int oet_hibvt_poll_read(struct oet_hibvt_poll_context *ctx,
                                      const struct oet_hibvt_poll_backend *b,
                                      oet_hibvt_u32 offset, oet_hibvt_u32 *value)
{
    int ret;

    if (ctx->io_error)
        return ctx->io_error;
    ret = oet_hibvt_poll_callback_result(b->read(b->opaque, offset, value));
    if (ret) {
        ctx->io_error = ret;
        ctx->failed = 1U;
    }
    return ret;
}

static inline int oet_hibvt_poll_write(struct oet_hibvt_poll_context *ctx,
                                       const struct oet_hibvt_poll_backend *b,
                                       oet_hibvt_u32 offset, oet_hibvt_u32 value)
{
    int ret;

    if (ctx->io_error)
        return ctx->io_error;
    ret = oet_hibvt_poll_callback_result(b->write(b->opaque, offset, value));
    if (ret) {
        ctx->io_error = ret;
        ctx->failed = 1U;
    }
    return ret;
}

static inline int oet_hibvt_poll_deadline(const struct oet_hibvt_poll_backend *b,
                                          oet_hibvt_u64 start, oet_hibvt_u64 *last,
                                          oet_hibvt_u32 deadline)
{
    oet_hibvt_u64 now = b->now_us(b->opaque);

    if (now < *last)
        return -EIO;
    *last = now;
    return now - start >= (oet_hibvt_u64)deadline ? -ETIMEDOUT : 0;
}

static inline int oet_hibvt_poll_result_from_raw(oet_hibvt_u32 raw)
{
    return raw & OET_HIBVT_RAW_ABORT_ARB ? -EAGAIN : -EIO;
}

static inline int oet_hibvt_poll_cleanup(struct oet_hibvt_poll_context *ctx,
                                         const struct oet_hibvt_poll_backend *b)
{
    oet_hibvt_u32 glb;

    if (ctx->io_error || oet_hibvt_poll_read(ctx, b, OET_HIBVT_GLB, &glb))
        return ctx->io_error;
    if (oet_hibvt_poll_write(ctx, b, OET_HIBVT_GLB, glb & ~OET_HIBVT_GLB_ENABLE) ||
        oet_hibvt_poll_write(ctx, b, OET_HIBVT_INTR_EN, 0U) ||
        oet_hibvt_poll_read(ctx, b, OET_HIBVT_GLB, &glb))
        return ctx->io_error;
    if (glb & OET_HIBVT_GLB_ENABLE) {
        ctx->failed = 1U;
        if (oet_hibvt_poll_read(ctx, b, OET_HIBVT_INTR_RAW, &glb))
            return ctx->io_error;
        ctx->last_raw |= glb;
        if (oet_hibvt_poll_write(ctx, b, OET_HIBVT_INTR_RAW, OET_HIBVT_RAW_CLEAR_MASK))
            return ctx->io_error;
        return -EIO;
    }
    /* Ordered callbacks make this a status boundary, not an atomic claim. */
    if (oet_hibvt_poll_read(ctx, b, OET_HIBVT_INTR_RAW, &glb))
        return ctx->io_error;
    ctx->last_raw |= glb;
    if (oet_hibvt_poll_write(ctx, b, OET_HIBVT_INTR_RAW, OET_HIBVT_RAW_CLEAR_MASK))
        return ctx->io_error;
    return 0;
}

/*
 * Performs exactly one prevalidated logical transaction.  TX/RX can be a
 * write, read, or the planner's two-byte-write plus read shape.  Errors may
 * leave a prefix of RX in caller memory; tx_count records TXF enqueues and
 * rx_count records caller copies, neither of which proves bus acknowledgement.
 * The transfer deadline is whole-transfer, never per FIFO byte.  The backend
 * must make now_us monotonic and every callback must return in finite time; a
 * backwards clock or iteration-limit expiry fails safely. sleep_us is called
 * between service iterations and may sleep. Finite cleanup may run after the
 * deadline. A backend access error latches io_error and forbids further access,
 * including cleanup; quiescence is then unknown and the context cannot be reused.
 * Success is only decided after cleanup completes without an access error.
 */
static inline int oet_hibvt_poll_xfer(struct oet_hibvt_poll_context *ctx,
                                      const struct oet_hibvt_poll_config *cfg,
                                      const struct oet_hibvt_poll_backend *b,
                                      oet_hibvt_u32 address, const oet_hibvt_u8 *tx,
                                      oet_hibvt_u32 tx_len, oet_hibvt_u8 *rx,
                                      oet_hibvt_u32 rx_len)
{
    struct oet_i2c_plan plan;
    oet_hibvt_u32 raw = 0U, stat, glb, ctrl, limit, iterations = 0U;
    oet_hibvt_u64 start, last_now;
    int result = 0;

#define OET_HIBVT_XFER_READ(_offset, _value) do { \
    result = oet_hibvt_poll_read(ctx, b, (_offset), &(_value)); \
    if (result) goto out; \
} while (0)
#define OET_HIBVT_XFER_WRITE(_offset, _value) do { \
    result = oet_hibvt_poll_write(ctx, b, (_offset), (_value)); \
    if (result) goto out; \
} while (0)

    if (!ctx || !cfg || !b || !b->read || !b->write || !b->now_us || !b->sleep_us ||
        !cfg->deadline_us || cfg->iteration_limit > OET_HIBVT_POLL_MAX_ITERATIONS ||
        cfg->pclk_hz != OET_HIBVT_POLL_PCLK_HZ ||
        cfg->bus_hz != OET_HIBVT_POLL_BUS_HZ || (tx_len && !tx) || (rx_len && !rx))
        return -EINVAL;
    if (oet_i2c_make_plan(address, tx_len, rx_len, &plan))
        return -EINVAL;
    if (ctx->io_error)
        return ctx->io_error;
    if (ctx->failed)
        return -EINVAL;

    ctx->last_raw = 0U;
    ctx->tx_count = 0U;
    ctx->rx_count = 0U;
    limit = cfg->iteration_limit ? cfg->iteration_limit : OET_HIBVT_POLL_MAX_ITERATIONS;
    start = b->now_us(b->opaque);
    last_now = start;

    /* Documented exception ordering first makes stale FIFO state irrelevant. */
    OET_HIBVT_XFER_READ(OET_HIBVT_GLB, glb);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_GLB, glb & ~OET_HIBVT_GLB_ENABLE);
    OET_HIBVT_XFER_READ(OET_HIBVT_GLB, glb);
    if (glb & OET_HIBVT_GLB_ENABLE) {
        ctx->failed = 1U;
        result = -EIO;
        goto out;
    }
    OET_HIBVT_XFER_WRITE(OET_HIBVT_INTR_EN, 0U);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_INTR_RAW, OET_HIBVT_RAW_CLEAR_MASK);
    OET_HIBVT_XFER_READ(OET_HIBVT_CTRL1, ctrl);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_CTRL1,
                          ctrl & ~(OET_HIBVT_CTRL1_DMA_MASK | OET_HIBVT_CTRL1_START));
    OET_HIBVT_XFER_WRITE(OET_HIBVT_SCL_H, 250U);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_SCL_L, 250U);
    OET_HIBVT_XFER_READ(OET_HIBVT_GLB, glb);
    glb = (glb & ~OET_HIBVT_GLB_SDA_HOLD_MASK) | OET_HIBVT_GLB_SDA_HOLD_50MHZ;
    OET_HIBVT_XFER_WRITE(OET_HIBVT_GLB, glb);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_TX_WATER, 32U);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_RX_WATER, 32U);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_DATA1, plan.address_word);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_LOOP1, plan.loop[0]);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_DST1, plan.destination[0]);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_LOOP2, plan.loop[1]);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_DST2, plan.destination[1]);
    for (oet_hibvt_u32 i = 0U; i < plan.count; ++i)
        OET_HIBVT_XFER_WRITE(OET_HIBVT_CMD_BASE + i * 4U, plan.commands[i]);

    result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
    if (result)
        goto out;
    OET_HIBVT_XFER_READ(OET_HIBVT_GLB, glb);
    OET_HIBVT_XFER_WRITE(OET_HIBVT_GLB, glb | OET_HIBVT_GLB_ENABLE);
    result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
    if (result)
        goto out;
    OET_HIBVT_XFER_WRITE(OET_HIBVT_CTRL1, OET_HIBVT_CTRL1_START);

    for (;;) {
        result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
        if (result)
            break;
        if (iterations++ >= limit) {
            result = -ETIMEDOUT;
            break;
        }
        OET_HIBVT_XFER_READ(OET_HIBVT_INTR_RAW, raw);
        ctx->last_raw |= raw;
        if (raw & OET_HIBVT_RAW_ABORT_MASK) {
            result = oet_hibvt_poll_result_from_raw(raw);
            break;
        }
        if (raw & OET_HIBVT_RAW_EXIT)
            goto terminal;
        OET_HIBVT_XFER_READ(OET_HIBVT_STAT, stat);
        result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
        if (result)
            goto out;
        for (oet_hibvt_u32 n = 0U; (stat & OET_HIBVT_STAT_RX_NOT_EMPTY) &&
             ctx->rx_count < rx_len && n < OET_HIBVT_POLL_SERVICE_QUANTUM; ++n) {
            OET_HIBVT_XFER_READ(OET_HIBVT_RXF, raw);
            rx[ctx->rx_count++] = (oet_hibvt_u8)raw;
            result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
            if (result)
                goto out;
            OET_HIBVT_XFER_READ(OET_HIBVT_INTR_RAW, raw);
            ctx->last_raw |= raw;
            if (raw & OET_HIBVT_RAW_ABORT_MASK) {
                result = oet_hibvt_poll_result_from_raw(raw);
                goto out;
            }
            if (raw & OET_HIBVT_RAW_EXIT)
                goto terminal;
            OET_HIBVT_XFER_READ(OET_HIBVT_STAT, stat);
            result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
            if (result)
                goto out;
        }
        for (oet_hibvt_u32 n = 0U; (stat & OET_HIBVT_STAT_TX_NOT_FULL) &&
             ctx->tx_count < tx_len && n < OET_HIBVT_POLL_SERVICE_QUANTUM; ++n) {
            OET_HIBVT_XFER_READ(OET_HIBVT_INTR_RAW, raw);
            ctx->last_raw |= raw;
            if (raw & OET_HIBVT_RAW_ABORT_MASK) {
                result = oet_hibvt_poll_result_from_raw(raw);
                goto out;
            }
            if (raw & OET_HIBVT_RAW_EXIT)
                goto terminal;
            OET_HIBVT_XFER_WRITE(OET_HIBVT_TXF, tx[ctx->tx_count]);
            ++ctx->tx_count;
            result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
            if (result)
                goto out;
            OET_HIBVT_XFER_READ(OET_HIBVT_STAT, stat);
            result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
            if (result)
                goto out;
        }
        OET_HIBVT_XFER_READ(OET_HIBVT_INTR_RAW, raw);
        ctx->last_raw |= raw;
        if (raw & OET_HIBVT_RAW_ABORT_MASK) {
            result = oet_hibvt_poll_result_from_raw(raw);
            break;
        }
        if (raw & OET_HIBVT_RAW_EXIT) {
terminal:
            /* EXIT may coexist with final RX; it permanently stops TX writes. */
            /* The documented FIFO is 64 bytes; drain its finite remainder. */
            for (oet_hibvt_u32 n = 0U; n < OET_HIBVT_POLL_FIFO_DEPTH &&
                 ctx->rx_count < rx_len; ++n) {
                result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
                if (result)
                    goto out;
                OET_HIBVT_XFER_READ(OET_HIBVT_STAT, stat);
                result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
                if (result)
                    goto out;
                if (!(stat & OET_HIBVT_STAT_RX_NOT_EMPTY))
                    break;
                OET_HIBVT_XFER_READ(OET_HIBVT_RXF, raw);
                rx[ctx->rx_count++] = (oet_hibvt_u8)raw;
                result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
                if (result)
                    goto out;
                OET_HIBVT_XFER_READ(OET_HIBVT_INTR_RAW, raw);
                ctx->last_raw |= raw;
                if (raw & OET_HIBVT_RAW_ABORT_MASK) {
                    result = oet_hibvt_poll_result_from_raw(raw);
                    goto out;
                }
            }
            result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
            if (result)
                goto out;
            OET_HIBVT_XFER_READ(OET_HIBVT_INTR_RAW, raw);
            ctx->last_raw |= raw;
            if (raw & OET_HIBVT_RAW_ABORT_MASK) {
                result = oet_hibvt_poll_result_from_raw(raw);
                goto out;
            }
            OET_HIBVT_XFER_READ(OET_HIBVT_STAT, stat);
            result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
            if (result)
                goto out;
            if (ctx->tx_count != tx_len || ctx->rx_count != rx_len ||
                (stat & OET_HIBVT_STAT_TX_COUNT_MASK))
                result = -EIO;
            goto out;
        }
        b->sleep_us(b->opaque, 1U);
    }

out:
    if (ctx->io_error)
        result = ctx->io_error;
    else if (oet_hibvt_poll_cleanup(ctx, b) && !result)
        result = -EIO;
    if (!result)
        result = oet_hibvt_poll_deadline(b, start, &last_now, cfg->deadline_us);
    if (!result && (ctx->last_raw & OET_HIBVT_RAW_ABORT_MASK))
        result = oet_hibvt_poll_result_from_raw(ctx->last_raw);
    if (ctx->io_error)
        result = ctx->io_error;
#undef OET_HIBVT_XFER_READ
#undef OET_HIBVT_XFER_WRITE
    return result;
}

#endif
