/* SC2310 sensor callbacks for the SDK AE (lib_hiae) and AWB (lib_hiawb), written from
 * docs/spec/cleanroom/sc2310-capture.md (sections 1-4) and sc2310-init.md (section 4).
 * The register encoders come first and need no SDK header, so they can be checked on the host:
 *   gcc -DOET_SC2310_3A_TEST -x c tools/oet-probe/csrc/sc2310_3a.h -o /tmp/t && /tmp/t
 * The reference oet-hwd OET_SDK_AE path is not reused: its limits (1-2x gain, 161-1280 lines),
 * AE defaults and CCM differ from the spec. */
#ifndef OET_SC2310_3A_H
#define OET_SC2310_3A_H
#include <stdint.h>

/* init 4.1: half-lines, clamped to 0xFFFF; 0x3E00 = bits 15:12, 0x3E01 = 11:4, 0x3E02 = 3:0 << 4. */
static void sc2310_expo_regs(unsigned v, uint8_t r[3])
{
    if (v > 0xffff) v = 0xffff;
    r[0] = (v >> 12) & 0x0f;
    r[1] = (v >> 4) & 0xff;
    r[2] = (v & 0x0f) << 4;
}

/* init 4.2: input in 1/64 (0x40 = 1x). Above 0xAE an extra x2.72 stage (coarse bit 0x20) is divided out. */
static void sc2310_again_regs(unsigned a, uint8_t *coarse, uint8_t *fine)
{
    static const uint8_t band[4] = {0x23, 0x27, 0x2f, 0x3f};
    unsigned i, n;
    if (a < 0x80) { *coarse = 0x03; *fine = a & 0xff; return; }
    if (a < 0xae) { *coarse = 0x07; *fine = ((a & 0x1ff) / 2) & 0xff; return; }
    for (i = 0, n = 1; i < 4; ++i, n *= 2)
        if (128.0f * n * 2.72f > (float)a) {
            *coarse = band[i];
            *fine = (unsigned)((float)a / (n * 2.72f)) & 0xff;
            return;
        }
    *coarse = 0x3f;
    *fine = (unsigned)((float)a / (16 * 2.72f)) & 0xff;
}

/* init 4.3: input in 1/128 (0x80 = 1x); the first n of 1, 2, 4, 8, 16 with D < 256n, else 32. */
static void sc2310_dgain_regs(unsigned d, uint8_t *coarse, uint8_t *fine)
{
    static const uint8_t band[5] = {0x00, 0x01, 0x03, 0x07, 0x0f};
    unsigned i, n = 1;
    for (i = 0; i < 5 && d >= 256 * n; ++i) n *= 2;
    *coarse = i < 5 ? band[i] : 0x1f;
    *fine = (d / n) & 0xff;
}

/* capture 1.2 / init 3: VTS = integer part of line_rate / fps, at most 0x7FFF; 0 fps gives 0x7FFF;
 * above 30 or below 0.119 fps gives the default 1126. line_rate is 33780 unless calibrated. */
static unsigned sc2310_vts(double line_rate, double fps)
{
    if (fps == 0) return 0x7fff;
    if (fps > 30 || fps < 0.119) return 0x0466;
    unsigned vts = (unsigned)(line_rate / fps);
    return vts > 0x7fff ? 0x7fff : vts;
}

#ifdef OET_SC2310_3A_TEST
#include <assert.h>
#include <stdio.h>
int main(void)
{
    uint8_t c, f, r[3];
    static const unsigned again[][3] = {
        {0x40, 0x03, 0x40}, {0x7f, 0x03, 0x7f}, {0x80, 0x07, 0x40}, {0xad, 0x07, 0x56},
        {0xae, 0x23, 63}, {348, 0x23, 127}, {349, 0x27, 64}, {696, 0x27, 127}, {697, 0x2f, 64},
        {1392, 0x2f, 127}, {1393, 0x3f, 64}, {2764, 0x3f, 127}};
    for (unsigned i = 0; i < sizeof again / sizeof *again; ++i) {
        sc2310_again_regs(again[i][0], &c, &f);
        assert(c == again[i][1] && f == again[i][2]);
    }
    static const unsigned dgain[][3] = {
        {0x80, 0x00, 0x80}, {0xff, 0x00, 0xff}, {0x100, 0x01, 0x80}, {0x3ff, 0x03, 0xff},
        {0x800, 0x0f, 0x80}, {0xff0, 0x0f, 0xff}, {0x1000, 0x1f, 0x80}};
    for (unsigned i = 0; i < sizeof dgain / sizeof *dgain; ++i) {
        sc2310_dgain_regs(dgain[i][0], &c, &f);
        assert(c == dgain[i][1] && f == dgain[i][2]);
    }
    sc2310_expo_regs(0x08c4, r); /* the sequence's initial 0x00/0x8C/0x40 */
    assert(r[0] == 0x00 && r[1] == 0x8c && r[2] == 0x40);
    sc2310_expo_regs(0x12345, r);
    assert(r[0] == 0x0f && r[1] == 0xff && r[2] == 0xf0);
    assert(sc2310_vts(33780, 25) == 1351 && sc2310_vts(33780, 30) == 1126);
    assert(sc2310_vts(33780, 31) == 0x466 && sc2310_vts(33780, 0) == 0x7fff && sc2310_vts(33780, 1) == 0x7fff);
    assert(sc2310_vts(31520, 25) == 1260);
    puts("OET_SC2310_3A_TEST_PASS");
    return 0;
}
#else
#include <stdlib.h>
#include "hi_comm_sns.h"
#include "mpi_ae.h"
#include "mpi_awb.h"

/* Calibration knobs. capture 1.4: if the clock and registers check out, the real line rate may be
 * about 31520 lines/s, not the library's 33780; that is a value to measure (the probe prints one). */
/* 33750 is the line rate measured on the board (2026-10-25, spec value 33780); OET_SC2310_LINE_RATE overrides it.
 * 30 fps matches the stock firmware ("SC2310 1080P 30fps" in its boot log); OET_SC2310_FPS overrides it. */
static double sc2310_line_rate = 33750;
static float sc2310_fps = 30;
static unsigned sc2310_vts_std = 1351, sc2310_vts_now = 1351;
static unsigned sc2310_expo = 0x08c4, sc2310_again = 0x40, sc2310_dgain = 0x80;
/* capture 1.2 says "line period 29 (inferred us)"; hi_ae_comm.h declares u32HmaxTimes in ns.
 * Default: the same line period in the header's ns. OET_AE_HMAX_US=1 sends the spec's literal 29. */
static int sc2310_hmax_us;

static unsigned sc2310_expo_max(void) { return 2 * sc2310_vts_now - 6; }

static void sc2310_3a_configure(void)
{
    const char *rate = getenv("OET_SC2310_LINE_RATE");
    if (rate && atof(rate) > 1000) sc2310_line_rate = atof(rate);
    const char *fps = getenv("OET_SC2310_FPS");
    if (fps && atof(fps) > 0 && atof(fps) <= 30) sc2310_fps = atof(fps);
    sc2310_hmax_us = getenv("OET_AE_HMAX_US") != NULL;
    sc2310_vts_std = sc2310_vts_now = sc2310_vts(sc2310_line_rate, sc2310_fps);
}

static unsigned sc2310_hmax(void)
{
    double period = 1.0 / (sc2310_fps * sc2310_vts_std);
    return sc2310_hmax_us ? (unsigned)(period * 1e6) : (unsigned)(period * 1e9);
}

/* capture 2.1-2.4 and 2.7, linear mode. Fields the library leaves alone keep the AE's own values. */
static void sc2310_ae_fill(AE_SENSOR_DEFAULT_S *d)
{
    d->au8HistThresh[0] = 0x0d;
    d->au8HistThresh[1] = 0x28;
    d->au8HistThresh[2] = 0x60;
    d->au8HistThresh[3] = 0x80;
    d->u8AeCompensation = 0x38;
    /* Exposure units per 500 ms. The AE's units are the register's half-lines (sc2310_ae_inttime writes them as is),
     * so this is fps * VTS, not fps * VTS / 2: with lines here, the 50 Hz anti-flicker step came out as 5 ms (seen as banding). */
    d->u32LinesPer500ms = (unsigned)(sc2310_fps * sc2310_vts_std);
    d->u32FlickerFreq = 0x3200; /* 50 Hz, 8.8 */
    d->f32Fps = sc2310_fps;
    d->u32HmaxTimes = sc2310_hmax();
    d->u32InitExposure = 76151;
    d->u32FullLinesStd = sc2310_vts_std;
    d->u32FullLinesMax = 0x7fff;
    d->u32FullLines = sc2310_vts_now;
    d->u32MaxIntTime = sc2310_expo_max();
    d->u32MinIntTime = 3;
    d->u32MaxIntTimeTarget = 0xffff;
    d->u32MinIntTimeTarget = 1;
    d->stIntTimeAccu.enAccuType = AE_ACCURACY_LINEAR;
    d->stIntTimeAccu.f32Accuracy = 1;
    d->stIntTimeAccu.f32Offset = 0;
    d->u32MaxAgain = d->u32MaxAgainTarget = 0x0acc;
    d->u32MinAgain = d->u32MinAgainTarget = 0x40;
    d->stAgainAccu.enAccuType = AE_ACCURACY_LINEAR;
    d->stAgainAccu.f32Accuracy = 1.0f / 64;
    d->u32MaxDgain = d->u32MaxDgainTarget = 0x0ff0;
    d->u32MinDgain = d->u32MinDgainTarget = 0x80;
    d->stDgainAccu.enAccuType = AE_ACCURACY_LINEAR;
    d->stDgainAccu.f32Accuracy = 1.0f / 128;
    d->u32ISPDgainShift = 8;
    d->u32MinISPDgainTarget = 0x100;
    d->u32MaxISPDgainTarget = 0x200;
    d->stAERouteAttr.u32TotalNum = 0;
    d->bAERouteExValid = HI_FALSE;
    d->stAERouteAttrEx.u32TotalNum = 0;
    d->enMaxIrisFNO = ISP_IRIS_F_NO_1_0;
    d->enMinIrisFNO = ISP_IRIS_F_NO_32_0;
    d->enAeExpMode = AE_EXP_HIGHLIGHT_PRIOR;
}

static HI_S32 sc2310_ae_default(VI_PIPE pipe, AE_SENSOR_DEFAULT_S *d)
{
    if (pipe != 0 || !d) return HI_FAILURE;
    sc2310_ae_fill(d);
    return HI_SUCCESS;
}

/* capture C6: a frame-rate change recomputes VTS, the line period and the integration maximum. */
static HI_VOID sc2310_ae_fps(VI_PIPE pipe, HI_FLOAT fps, AE_SENSOR_DEFAULT_S *d)
{
    if (pipe != 0 || !d) return;
    sc2310_fps = fps;
    sc2310_vts_std = sc2310_vts_now = sc2310_vts(sc2310_line_rate, fps);
    sc2310_ae_fill(d);
}

/* capture 4: the AE's slow-frame-rate request; full-lines standard stays at the frame-rate VTS. */
static HI_VOID sc2310_ae_slow(VI_PIPE pipe, HI_U32 lines, AE_SENSOR_DEFAULT_S *d)
{
    if (pipe != 0 || !d) return;
    sc2310_vts_now = lines > 0x7fff ? 0x7fff : lines;
    d->u32FullLines = sc2310_vts_now;
    d->u32MaxIntTime = sc2310_expo_max();
}

/* Clamped to 2 x VTS - 6 here as well: capture 1.4 check 3, a longer integration stretches the frame. */
static HI_VOID sc2310_ae_inttime(VI_PIPE pipe, HI_U32 t)
{
    if (pipe != 0) return;
    sc2310_expo = t < 3 ? 3 : t > sc2310_expo_max() ? sc2310_expo_max() : t;
}

static HI_VOID sc2310_ae_gains(VI_PIPE pipe, HI_U32 again, HI_U32 dgain)
{
    if (pipe != 0) return;
    sc2310_again = again < 0x40 ? 0x40 : again > 0x0acc ? 0x0acc : again;
    sc2310_dgain = dgain < 0x80 ? 0x80 : dgain > 0x0ff0 ? 0x0ff0 : dgain;
}

/* capture 2.6: the nine linear-mode registers, in table order. */
static const uint16_t sc2310_table[9] = {0x3e00, 0x3e01, 0x3e02, 0x3e06, 0x3e07, 0x3e08, 0x3e09, 0x320e, 0x320f};
static void sc2310_table_values(uint8_t v[9])
{
    sc2310_expo_regs(sc2310_expo, v);
    sc2310_dgain_regs(sc2310_dgain, &v[3], &v[4]);
    sc2310_again_regs(sc2310_again, &v[5], &v[6]);
    v[7] = sc2310_vts_now >> 8;
    v[8] = sc2310_vts_now & 0xff;
}

/* capture 3.1-3.3. CCM coefficients are 256 = 1.0, sign-magnitude (bit 15 = negative). */
#define SM(x) ((HI_U16)((x) < 0 ? 0x8000 | -(x) : (x)))
static HI_S32 sc2310_awb_default(VI_PIPE pipe, AWB_SENSOR_DEFAULT_S *d)
{
    static const HI_U16 temps[CCM_MATRIX_NUM] = {6420, 4850, 3630, 2525, 2100, 1600, 1400};
    static const int ccm[4][9] = {
        {520, -232, -32, -90, 463, -117, -9, -134, 399},
        {510, -212, -42, -101, 474, -117, 3, -154, 407},
        {435, -151, -28, -163, 494, -75, 6, -272, 522},
        {535, -275, -4, -92, 400, -52, -10, -217, 483}};
    static const HI_U8 saturation[ISP_AUTO_ISO_STRENGTH_NUM] = {
        128, 124, 118, 110, 110, 108, 102, 80, 72, 64, 56, 56, 56, 56, 56, 56};
    static const HI_S32 curve[AWB_CURVE_PARA_NUM] = {-111, 367, 0, 210601, 128, -159498};
    const char *tables = getenv("OET_AWB_CCM_TABLES");
    if (pipe != 0 || !d) return HI_FAILURE;
    memset(d, 0, sizeof(*d));
    d->u16WbRefTemp = 4950;
    d->au16GainOffset[0] = 463;
    d->au16GainOffset[1] = 256;
    d->au16GainOffset[2] = 256;
    d->au16GainOffset[3] = 438;
    memcpy(d->as32WbPara, curve, sizeof(curve));
    d->stAgcTbl.bValid = HI_TRUE;
    memcpy(d->stAgcTbl.au8Saturation, saturation, sizeof(saturation));
    /* Four valid entries; the three identity slots are "unused" (capture 3.3). OET_AWB_CCM_TABLES=7
     * hands all seven to the AWB instead. */
    d->stCcm.u16CCMTabNum = tables && atoi(tables) == 7 ? 7 : 4;
    for (unsigned t = 0; t < CCM_MATRIX_NUM; ++t) {
        d->stCcm.astCCMTab[t].u16ColorTemp = temps[t];
        for (unsigned i = 0; i < 9; ++i)
            d->stCcm.astCCMTab[t].au16CCM[i] = t < 4 ? SM(ccm[t][i]) : (i % 4 ? 0 : 0x100);
    }
    return HI_SUCCESS;
}
#undef SM
#endif
#endif
