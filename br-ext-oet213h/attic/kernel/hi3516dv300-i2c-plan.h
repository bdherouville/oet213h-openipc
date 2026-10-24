/* SPDX-License-Identifier: MIT */
#ifndef OET_HI3516DV300_I2C_PLAN_H
#define OET_HI3516DV300_I2C_PLAN_H

/* Pure command planning, no MMIO or device binding.
 * DOCUMENTED: DV300 00B06 pp.12-2/3,12-17,12-19/20 command opcodes,
 * address-byte packing and finite jumps. Source hash and interpretation:
 * analysis/runtime-evidence.json:hibvt_manual_semantics_20260909.
 * DERIVED: combine the Goodix register write/read into one program. Tests
 * establish logical sequencing only; silicon/wire behavior remains unverified.
 * The future driver must validate I2C flags/buffers before calling this API.
 */
#define OET_I2C_PLAN_MAX_BYTES 4096U /* bounded diagnostic policy, not FIFO size */
#define OET_I2C_PLAN_SLOTS 32U

struct oet_i2c_plan {
    unsigned int commands[OET_I2C_PLAN_SLOTS];
    unsigned int count;
    unsigned int address_word;
    unsigned int loop[2];
    unsigned int destination[2];
    unsigned int tx_bytes;
    unsigned int rx_bytes;
    unsigned int messages;
};

/* Non-reserved 7-bit addresses only. One read, one write, or a two-byte
 * register write followed by a read at the same address. Zero-length messages
 * and other combined shapes are unsupported. Failure leaves *out unchanged.
 */
static inline int oet_i2c_make_plan(unsigned int address, unsigned int tx,
                                  unsigned int rx, struct oet_i2c_plan *out)
{
    struct oet_i2c_plan plan = {0};
    unsigned int read_loop;

    if (!out || address < 0x08U || address > 0x77U || (!tx && !rx) ||
        tx > OET_I2C_PLAN_MAX_BYTES || rx > OET_I2C_PLAN_MAX_BYTES ||
        (tx && rx && tx != 2U))
        return -1;

    plan.address_word = (address << 1) | (tx ? 0U : 1U);
    if (tx && rx)
        plan.address_word |= ((address << 1) | 1U) << 8;
    plan.tx_bytes = tx;
    plan.rx_bytes = rx;
    plan.messages = tx && rx ? 2U : 1U;
    plan.commands[plan.count++] = 0x01U; /* START */
    plan.commands[plan.count++] = 0x05U; /* address byte1 */
    plan.commands[plan.count++] = 0x13U; /* receive ACK */
    if (tx) {
        plan.destination[0] = plan.count;
        plan.loop[0] = tx - 1U;
        plan.commands[plan.count++] = 0x1dU; /* TX FIFO -> data byte1 */
        plan.commands[plan.count++] = 0x09U; /* send data byte1 */
        plan.commands[plan.count++] = 0x13U;
        plan.commands[plan.count++] = 0x18U; /* finite jump1 */
    }
    if (tx && rx) {
        plan.commands[plan.count++] = 0x1eU; /* repeated START */
        plan.commands[plan.count++] = 0x04U; /* address byte2 */
        plan.commands[plan.count++] = 0x13U;
    }
    if (rx) {
        read_loop = tx ? 1U : 0U;
        if (rx > 1U) {
            plan.destination[read_loop] = plan.count;
            plan.loop[read_loop] = rx - 2U;
            plan.commands[plan.count++] = 0x12U; /* receive byte */
            plan.commands[plan.count++] = 0x16U; /* send ACK */
            plan.commands[plan.count++] = 0x18U + read_loop;
        }
        plan.commands[plan.count++] = 0x12U;
        plan.commands[plan.count++] = 0x17U; /* final receive NACK */
    }
    plan.commands[plan.count++] = 0x1fU; /* only final STOP */
    plan.commands[plan.count++] = 0x00U; /* engine EXIT, distinct from STOP */
    *out = plan;
    return 0;
}
#endif
