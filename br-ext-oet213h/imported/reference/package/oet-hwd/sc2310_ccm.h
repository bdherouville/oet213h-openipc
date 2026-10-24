#ifndef OET_SC2310_CCM_H
#define OET_SC2310_CCM_H
#include <stdint.h>

/* Factory SC2310_4801C09P calibration, ISP Colour Management 2026-09-13.
 * Numeric extraction SHA256 1e874b9ad5d0d025a63e31f0285d6e68d676c157169cf590001dc46abbc92527.
 * Interpolate signed Q8 coefficients, then encode ISP sign/magnitude.
 * Temperature is supplied by the caller; this does not estimate an illuminant. */
static unsigned sc2310_ccm(unsigned kelvin, uint16_t matrix[9])
{
    static const unsigned temperatures[] = {2534, 2926, 4617, 5758, 6764};
    static const int coefficients[5][9] = {
        {366,-105,-5, -117,437,-64, -84,-575,915},
        {376,-109,-11, -124,448,-68, -1,-361,618},
        {441,-156,-29, -77,503,-170, 20,-254,490},
        {422,-187,21, -79,469,-134, 5,-247,498},
        {432,-200,24, -67,461,-138, 5,-214,465}
    };
    if (kelvin < temperatures[0]) kelvin = temperatures[0];
    if (kelvin > temperatures[4]) kelvin = temperatures[4];
    unsigned high = 1;
    while (high < 4 && kelvin > temperatures[high]) ++high;
    int span = temperatures[high] - temperatures[high - 1];
    int offset = kelvin - temperatures[high - 1];
    for (unsigned row = 0; row < 3; ++row) {
        int sum = 0;
        for (unsigned col = 0; col < 3; ++col) {
            unsigned i = row * 3 + col;
            int value;
            if (col == 2) value = 256 - sum; /* Preserve neutral row gain exactly. */
            else {
                int numerator = coefficients[high - 1][i] * (span - offset)
                              + coefficients[high][i] * offset;
                value = numerator < 0 ? -((-numerator + span / 2) / span)
                                      : (numerator + span / 2) / span;
                sum += value;
            }
            matrix[i] = value < 0 ? 0x8000u | (unsigned)-value : (unsigned)value;
        }
    }
    return kelvin;
}
#endif
