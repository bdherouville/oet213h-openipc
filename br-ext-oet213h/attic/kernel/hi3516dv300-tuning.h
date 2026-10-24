/* SPDX-License-Identifier: MIT */
#ifndef OET_HI3516DV300_TUNING_H
#define OET_HI3516DV300_TUNING_H

/* DOCUMENTED: DV300 00B06 p.12-106, sample[18:16], drive[25:23].
 * Caller supplies degrees explicitly; no calibrated/default phase is inferred.
 * Keep unrelated fields unchanged. Invalid input leaves the output untouched.
 */
static inline int oet_mmc_phase_word(unsigned int previous,
                                     unsigned int sample_degrees,
                                     unsigned int drive_degrees,
                                     unsigned int *word)
{
    if (!word || sample_degrees > 315 || drive_degrees > 315 ||
        sample_degrees % 45 || drive_degrees % 45)
        return -1;
    *word = (previous & ~0x03870000U) |
            ((sample_degrees / 45) << 16) | ((drive_degrees / 45) << 23);
    return 0;
}

/* DOCUMENTED: DV300 guide 00B06, 12-106, has eight 45-degree phases.
 * Pure selection policy: the caller supplies an experimentally acquired pass
 * bitmap. No register access, timing-mode assumption or board calibration.
 * Choose the center of the longest circular passing window; equal candidates
 * choose the lowest phase index. All-pass has no measured edge, so returns 0.
 * Return -1 for no passing phase and -2 for input outside the eight-bit domain.
 * A successful result is not proof of signal margin or stable card operation.
 */
static inline int oet_mmc_select_phase(unsigned int pass_mask)
{
    unsigned int start, length, best_length = 0, best_phase = 8;

    if (pass_mask > 255)
        return -2;
    if (!pass_mask)
        return -1;
    if (pass_mask == 255)
        return 0;

    for (start = 0; start < 8; ++start) {
        unsigned int phase;

        if (!(pass_mask & (1U << start)) ||
            (pass_mask & (1U << ((start + 7) % 8))))
            continue;
        for (length = 1; length < 8; ++length)
            if (!(pass_mask & (1U << ((start + length) % 8))))
                break;
        phase = (start + (length - 1) / 2) % 8;
        /* Both central taps are valid for an even window. */
        if (!(length % 2)) {
            unsigned int other = (phase + 1) % 8;
            if (other < phase)
                phase = other;
        }
        if (length > best_length ||
            (length == best_length && phase < best_phase)) {
            best_length = length;
            best_phase = phase;
        }
    }
    return (int)best_phase;
}
struct oet_mmc_scan_result {
    unsigned int pass_mask;
    unsigned int trials;
    int phase;
    int backend_error;
};

/* trial(context, phase) must set/verify that phase and run one bounded tuning
 * transfer: 0=pass, positive=bad sample, negative=fatal (including timeout).
 * No asynchronous operation may outlive the callback. The adapter owns timeout,
 * controller recovery and restoration on failure. In Linux 7.2.4 dw_mmc,
 * data errors (including CRC errors) call dw_mci_reset before completion.
 * A recoverable bad sample may therefore be returned only after the adapter
 * has re-established all required controller state, not just the phase field.
 * This loop bounds call count,
 * not the wall time of a broken callback. It never applies the selected phase.
 * Scan every requested trial, rejecting a phase if any trial fails. Repetitions
 * are caller policy (1..32), not a measured OET reliability requirement.
 * Returns phase 0..7, -1=no passing phase, -2=invalid input, -3=backend failure.
 * A fatal scan exposes no usable partial bitmap or selected phase.
 */
static inline int oet_mmc_scan_phases(unsigned int repetitions,
                                    int (*trial)(void *, unsigned int),
                                    void *context,
                                    struct oet_mmc_scan_result *result)
{
    unsigned int phase, repeat, mask = 0;

    if (!result)
        return -2;
    result->pass_mask = 0;
    result->trials = 0;
    result->phase = -2;
    result->backend_error = 0;
    if (!trial || repetitions == 0 || repetitions > 32)
        return -2;

    for (phase = 0; phase < 8; ++phase) {
        unsigned int passed = 1;
        for (repeat = 0; repeat < repetitions; ++repeat) {
            int status = trial(context, phase);
            ++result->trials;
            if (status < 0) {
                result->backend_error = status;
                result->phase = -3;
                return -3;
            }
            if (status > 0)
                passed = 0;
        }
        if (passed)
            mask |= 1U << phase;
    }
    result->pass_mask = mask;
    result->phase = oet_mmc_select_phase(mask);
    return result->phase;
}
#endif
