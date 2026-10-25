/* oet-probe camera (SC2310 with the SDK AE/AWB) and camera2 (the second sensor, SC2232).
 * Same order as the board-proven reference path (csrc/camera.c): MIPI RX, VB/SYS, VI dev and
 * offline pipe with RAW dump and an NV21 channel, ISP back end, sensor mode, one RAW frame,
 * stream off, cleanup. Every step prints "<tag> <step> rc=..." so a hardware run shows where it
 * stops. Specs: docs/spec/cleanroom/{sc2310-init,sc2310-capture,sensor2}.md. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <linux/i2c-dev.h>
#include <linux/i2c.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include "hi_common.h"
#include "hi_comm_vb.h"
#include "hi_comm_vi.h"
#include "mpi_sys.h"
#include "mpi_vb.h"
#include "mpi_vi.h"
#include "mpi_isp.h"
#include "hi_mipi.h"
#include "sc2310_3a.h"
#include "sc2310_public_mode.h"
#include "sc2232_mode.h"

struct cam {
    const char *tag, *raw_path;
    int bus, mipi_dev, vi_dev, pipe, raw10, own_sensor, sdk3a;
    int rotation, antiflicker_hz; /* ROTATION_E of VI chn 0 (0 = none), mains Hz (0 = leave the filter off): oetd only */
    short lanes[4];
    SENSOR_ID id;
    uint8_t depth; /* 0x3031: 0x0C on the 12-bit SC2310 sequence, 0x0A on the 10-bit SC2232 one */
    unsigned vts, window, alarm_s;
};

static const struct cam *cam;
static volatile sig_atomic_t stopped;
static int i2c = -1, ae_i2c = -1, mipi = -1;
static int st_vb, st_sys, st_dev, st_pipe, st_run, st_dump, st_chn, st_rx;
static int st_isp_sns, st_ae_sns, st_awb_sns, st_ae, st_awb, st_mem, st_thread;
static volatile int sensor_ready;
static unsigned ae_batches, ae_errors;
static ALG_LIB_S ae_lib, awb_lib;
static pthread_t isp_thread;

static void on_signal(int n) { (void)n; stopped = 1; }

static int step(HI_S32 rc, const char *name)
{
    printf("%s %s rc=0x%08x\n", cam->tag, name, (unsigned)rc);
    fflush(stdout);
    return rc != HI_SUCCESS;
}

static void dump_proc(const char *path, const char *label)
{
    char line[512];
    FILE *f = fopen(path, "r");
    printf("%s %s_begin\n", cam->tag, label);
    while (f && fgets(line, sizeof line, f)) fputs(line, stdout);
    if (f) fclose(f);
    printf("%s %s_end\n", cam->tag, label);
}

/* ---- sensor I2C: 7-bit 0x30, 16-bit register, 8-bit data (init 2, sensor2 2) ---- */
static int reg_write(int fd, uint16_t reg, uint8_t value)
{
    uint8_t b[3] = {reg >> 8, reg & 255, value};
    struct i2c_msg m = {.addr = 0x30, .len = 3, .buf = b};
    struct i2c_rdwr_ioctl_data r = {.msgs = &m, .nmsgs = 1};
    return ioctl(fd, I2C_RDWR, &r) == 1 ? 0 : -1;
}

static int reg_read(int fd, uint16_t reg, uint8_t *value)
{
    uint8_t a[2] = {reg >> 8, reg & 255};
    struct i2c_msg m[2] = {{.addr = 0x30, .len = 2, .buf = a}, {.addr = 0x30, .flags = I2C_M_RD, .len = 1, .buf = value}};
    struct i2c_rdwr_ioctl_data r = {.msgs = m, .nmsgs = 2};
    return ioctl(fd, I2C_RDWR, &r) == 2 ? 0 : -1;
}

/* Diagnostic for a silent sensor: which 7-bit addresses ACK a 16-bit-address register read (read-only). */
static void i2c_scan(int fd, const char *tag)
{
    printf("%s i2c_scan", tag);
    for (uint16_t addr = 0x08; addr < 0x78; ++addr) {
        uint8_t a[2] = {0x31, 0x07}, v = 0;
        struct i2c_msg m[2] = {{.addr = addr, .len = 2, .buf = a}, {.addr = addr, .flags = I2C_M_RD, .len = 1, .buf = &v}};
        struct i2c_rdwr_ioctl_data r = {.msgs = m, .nmsgs = 2};
        if (ioctl(fd, I2C_RDWR, &r) == 2) printf(" 0x%02x(3107=0x%02x)", addr, v);
    }
    puts("");
}

static int i2c_open(int bus)
{
    char path[16];
    snprintf(path, sizeof path, "/dev/i2c-%d", bus);
    return open(path, O_RDWR | O_CLOEXEC);
}

/* ---- 32-bit register access through /dev/mem; reads map the page read-only ---- */
static int mem_access(uint32_t addr, uint32_t *value, int write)
{
    long page = sysconf(_SC_PAGESIZE);
    int fd = open("/dev/mem", (write ? O_RDWR : O_RDONLY) | O_SYNC | O_CLOEXEC);
    if (fd < 0) return -1;
    void *map = mmap(NULL, page, write ? PROT_READ | PROT_WRITE : PROT_READ, MAP_SHARED, fd, addr & ~(page - 1));
    close(fd);
    if (map == MAP_FAILED) return -1;
    volatile uint32_t *r = (volatile uint32_t *)((char *)map + (addr & (page - 1)));
    if (write) *r = *value;
    else *value = *r;
    munmap(map, page);
    return 0;
}

#define CRG_SENSOR 0x120100f0u
/* capture 1.1: selector code to sensor clock (public Hi3516CV500 documentation) */
static const char *clock_mhz(unsigned sel)
{
    static const char *mhz[16] = {"74.25", "72", "54", "50", "24", "24", "24", "24",
                                  "37.125", "36", "27", "25", "12", "12", "12", "12"};
    return mhz[sel & 15];
}

static int crg_report(uint32_t *out)
{
    uint32_t v;
    if (mem_access(CRG_SENSOR, &v, 0)) {
        puts("OET_CRG_SENSOR_CLOCK read_failed=/dev/mem");
        return 1;
    }
    printf("OET_CRG_SENSOR_CLOCK reg=0x%08x value=0x%08x sns0_cken=%u sns0_rst=%u sns0_sel=0x%x sns0_mhz=%s "
           "sns1_cken=%u sns1_rst=%u sns1_sel=0x%x sns1_mhz=%s\n", CRG_SENSOR, v, v & 1, (v >> 1) & 1,
           (v >> 2) & 15, clock_mhz(v >> 2), (v >> 6) & 1, (v >> 7) & 1, (v >> 8) & 15, clock_mhz(v >> 8));
    fflush(stdout);
    if (out) *out = v;
    return 0;
}

int oet_crg_report(void) { return crg_report(NULL); }

/* ---- sensor 1 clock select and pads (sensor2 3.1, 3.2); restored on cleanup ---- */
static struct { uint32_t addr, want, orig; int changed; } pads[] = {
    {0x114f0070, 0x671}, /* sensor 1 clock pad */
    {0x114f0060, 0x662}, /* sensor reset pads as kgpio's sensor_cfg_mux writes them (sensor2.md §8) */
    {0x114f0064, 0x672}, /* sensor 2 reset (inferred, §8) */
    {0x114f007c, 0x412}, /* I2C1 SCL */
    {0x114f0080, 0x512}, /* I2C1 SDA */
    {0x111f0018, 0x501}, /* I2C2 pads, as the stock pin mux sets them (sensor2.md §8): sensor 2 may sit on I2C2 */
    {0x111f001c, 0x501},
};
static uint32_t crg_orig, misc_orig;
static int misc_changed;
static int crg_read, crg_changed;

static int sensor1_setup(void)
{
    uint32_t v;
    if (crg_report(&crg_orig)) return 1;
    crg_read = 1;
    for (unsigned i = 0; i < sizeof pads / sizeof *pads; ++i) {
        if (mem_access(pads[i].addr, &pads[i].orig, 0)) return step(-1, "pad_read");
        v = pads[i].want;
        if (pads[i].orig != v && mem_access(pads[i].addr, &v, 1)) return step(-1, "pad_write");
        pads[i].changed = pads[i].orig != pads[i].want;
        mem_access(pads[i].addr, &v, 0);
        printf("%s pad addr=0x%08x was=0x%03x now=0x%03x expected=0x%03x\n", cam->tag, pads[i].addr,
               pads[i].orig, v, pads[i].want);
        if (v != pads[i].want) step(-1, "pad_readback_mismatch"); /* reported; the ID read decides */
    }
    if (mem_access(0x114f006c, &v, 0) == 0) printf("%s pad addr=0x114f006c sensor0_clock=0x%03x\n", cam->tag, v);
    /* sensor2.md §8: kgpio also sets bit 7 of 0x12090000 before the sensors start. */
    if (mem_access(0x12090000, &misc_orig, 0) == 0) {
        v = misc_orig | 0x80;
        if (v != misc_orig && mem_access(0x12090000, &v, 1) == 0) misc_changed = 1;
        mem_access(0x12090000, &v, 0);
        printf("%s misc addr=0x12090000 was=0x%08x now=0x%08x\n", cam->tag, misc_orig, v);
    }
    v = (crg_orig & ~0xf00u) | (0xau << 8); /* sensor 1 clock select, bits 11:8 = 0xA: 27 MHz */
    if (v != crg_orig) {
        if (mem_access(CRG_SENSOR, &v, 1)) return step(-1, "crg_sns1_sel_write");
        crg_changed = 1;
    }
    if (crg_report(&v) || ((v >> 8) & 15) != 0xa) return step(-1, "crg_sns1_sel_27mhz");
    return step(0, "crg_sns1_sel_27mhz");
}

static void sensor1_restore(void)
{
    uint32_t v;
    for (unsigned i = sizeof pads / sizeof *pads; i-- > 0;)
        if (pads[i].changed) mem_access(pads[i].addr, &pads[i].orig, 1);
    if (misc_changed) mem_access(0x12090000, &misc_orig, 1);
    /* Bits 6-11 (sensor 1 enable, reset, select) back to what sys_config left. */
    if (crg_read && (crg_changed || st_rx)) {
        if (mem_access(CRG_SENSOR, &v, 0) == 0) {
            v = (v & ~0xfc0u) | (crg_orig & 0xfc0u);
            mem_access(CRG_SENSOR, &v, 1);
        }
    }
    crg_report(NULL);
}

/* ---- MIPI RX ---- */
static int rx_call(unsigned long request, void *arg, const char *name)
{
    int rc = ioctl(mipi, request, arg);
    printf("%s mipi_%s rc=%d\n", cam->tag, name, rc);
    fflush(stdout);
    return rc != 0;
}

/* For the second sensor, sensor2 3.3: RX clock, RX reset, sensor clock, sensor reset, attribute,
 * 20 ms, release RX, release sensor. Sensor 0's clock and reset come from sys_config. */
static int rx_start(void)
{
    combo_dev_attr_t a;
    lane_divide_mode_t division = LANE_DIVIDE_MODE_1;
    combo_dev_t dev = cam->mipi_dev;
    sns_clk_source_t clock = 1;
    sns_rst_source_t reset = 1;
    char name[64];
    mipi = open("/dev/hi_mipi", O_RDWR | O_CLOEXEC);
    if (mipi < 0) return step(-1, "mipi_open");
    memset(&a, 0, sizeof a);
    a.devno = dev;
    a.input_mode = INPUT_MODE_MIPI;
    a.data_rate = MIPI_DATA_RATE_X1;
    a.img_rect.width = 1920;
    a.img_rect.height = 1080;
    a.mipi_attr.input_data_type = cam->raw10 ? DATA_TYPE_RAW_10BIT : DATA_TYPE_RAW_12BIT;
    a.mipi_attr.wdr_mode = HI_MIPI_WDR_MODE_NONE;
    memcpy(a.mipi_attr.lane_id, cam->lanes, sizeof cam->lanes);
    snprintf(name, sizeof name, "attr_dev%d_raw%d_lanes%d_%d", cam->mipi_dev, cam->raw10 ? 10 : 12,
             cam->lanes[0], cam->lanes[1]);
    if (rx_call(HI_MIPI_SET_HS_MODE, &division, "hs_mode_2plus2") ||
        rx_call(HI_MIPI_ENABLE_MIPI_CLOCK, &dev, "enable_rx_clock") ||
        rx_call(HI_MIPI_RESET_MIPI, &dev, "reset_rx")) return 1;
    st_rx = 1;
    if (cam->own_sensor && (rx_call(HI_MIPI_ENABLE_SENSOR_CLOCK, &clock, "enable_sensor1_clock") ||
                            rx_call(HI_MIPI_RESET_SENSOR, &reset, "assert_sensor1_reset"))) return 1;
    if (rx_call(HI_MIPI_SET_DEV_ATTR, &a, name)) return 1;
    if (cam->own_sensor) usleep(20000);
    if (rx_call(HI_MIPI_UNRESET_MIPI, &dev, "release_rx")) return 1;
    if (cam->own_sensor && rx_call(HI_MIPI_UNRESET_SENSOR, &reset, "release_sensor1_reset")) return 1;
    return 0;
}

static int rx_stop(void)
{
    combo_dev_t dev = cam->mipi_dev;
    int failed = 0;
    if (mipi < 0) return 0;
    if (st_rx) failed |= rx_call(HI_MIPI_RESET_MIPI, &dev, "reset_rx_cleanup") |
                         rx_call(HI_MIPI_DISABLE_MIPI_CLOCK, &dev, "disable_rx_clock");
    close(mipi);
    mipi = -1;
    return failed;
}

/* ---- ISP sensor callbacks. The caller programs the sensor; the ISP kernel writes nothing. ---- */
static HI_VOID sensor_owned_by_caller(VI_PIPE pipe) { (void)pipe; }
static HI_VOID no_pixel_detect(VI_PIPE pipe, HI_BOOL enable) { (void)pipe; (void)enable; }

/* capture 3.4, sensor2 6 (D14): 0xF0 on all four channels, fixed. */
static HI_S32 black_level(VI_PIPE pipe, ISP_CMOS_BLACK_LEVEL_S *b)
{
    (void)pipe;
    memset(b, 0, sizeof *b);
    for (unsigned i = 0; i < ISP_BAYER_CHN_NUM; ++i) b->au16BlackLevel[i] = 0xf0;
    return HI_SUCCESS;
}

static HI_S32 isp_defaults(VI_PIPE pipe, ISP_CMOS_DEFAULT_S *d)
{
    (void)pipe;
    memset(d, 0, sizeof *d);
    d->stSensorMode.u32SensorID = cam->id;
    return HI_SUCCESS;
}

static HI_S32 image_mode(VI_PIPE pipe, ISP_CMOS_SENSOR_IMAGE_MODE_S *m)
{
    (void)pipe;
    return m->u16Width == 1920 && m->u16Height == 1080 && m->f32Fps > 0 && m->f32Fps <= 30 &&
           m->u8SnsMode == 0 ? HI_SUCCESS : HI_FAILURE;
}

static HI_S32 wdr_mode(VI_PIPE pipe, HI_U8 mode) { (void)pipe; return mode == WDR_MODE_NONE ? HI_SUCCESS : HI_FAILURE; }

/* capture 2.6: exposure, gain and VTS together, every change at once, valid two frames later.
 * The boot-loaded oet_isp_i2c bridge only accepts 1-2x gain and 161-1280 lines, so the nine
 * registers go out from this ISP thread over /dev/i2c-0 instead of through the ISP kernel. */
static uint8_t ae_written[9];
static void sc2310_flush(void)
{
    uint8_t v[9];
    if (!sensor_ready || ae_i2c < 0) return;
    sc2310_table_values(v);
    if (ae_batches && !memcmp(v, ae_written, sizeof v)) return;
    for (unsigned i = 0; i < 9; ++i)
        if (reg_write(ae_i2c, sc2310_table[i], v[i])) { ae_errors++; return; }
    memcpy(ae_written, v, sizeof v);
    ae_batches++;
}

static HI_S32 reg_info(VI_PIPE pipe, ISP_SNS_REGS_INFO_S *r)
{
    (void)pipe;
    memset(r, 0, sizeof *r);
    r->enSnsType = ISP_SNS_I2C_TYPE;
    r->unComBus.s8I2cDev = -1;
    r->bConfig = HI_TRUE;
    if (cam->sdk3a) {
        r->u8Cfg2ValidDelayMax = 2;
        sc2310_flush();
    }
    return HI_SUCCESS;
}

/* ---- fixed AE/AWB for camera2: unity everything, no sensor writes (what made sensor 0 work) ---- */
static HI_S32 fixed_exit(HI_S32 id) { (void)id; return HI_SUCCESS; }
static HI_S32 fixed_ae_ctrl(HI_S32 id, HI_U32 command, HI_VOID *value)
{
    (void)id;
    if (command == ISP_AE_INIT_INFO_GET && value) {
        ISP_AE_INIT_INFO_S *initial = value;
        initial->u32IspDgain = 256;
        initial->u32Iso = 100;
    }
    return HI_SUCCESS;
}
static HI_S32 fixed_awb_ctrl(HI_S32 id, HI_U32 command, HI_VOID *value) { (void)id; (void)command; (void)value; return HI_SUCCESS; }
static HI_S32 fixed_ae_init(HI_S32 id, const ISP_AE_PARAM_S *param) { (void)id; (void)param; return HI_SUCCESS; }
static HI_S32 fixed_ae_run(HI_S32 id, const ISP_AE_INFO_S *info, ISP_AE_RESULT_S *r, HI_S32 reserved)
{
    (void)id; (void)info; (void)reserved;
    memset(r, 0, sizeof *r);
    r->u32IspDgain = 256;
    r->u32Again = r->u32Dgain = 1024;
    r->u32Iso = 100;
    r->u8AERunInterval = 1;
    for (unsigned i = 0; i < AE_INT_TIME_NUM; ++i) r->u32IntTime[i] = 1;
    for (unsigned i = 0; i < WDR_MAX_FRAME_NUM; ++i) r->au32WDRGain[i] = 256;
    return HI_SUCCESS;
}
static HI_S32 fixed_awb_run(HI_S32 id, const ISP_AWB_INFO_S *info, ISP_AWB_RESULT_S *r, HI_S32 reserved)
{
    (void)id; (void)info; (void)reserved;
    memset(r, 0, sizeof *r);
    for (unsigned i = 0; i < 4; ++i) r->au32WhiteBalanceGain[i] = 0x10000;
    for (unsigned i = 0; i < 9; ++i) r->au16ColorMatrix[i] = i % 4 ? 0 : 0x100;
    r->u32ColorTemp = 5000;
    r->u8Saturation = 128;
    return HI_SUCCESS;
}
static HI_S32 fixed_awb_init(HI_S32 id, const ISP_AWB_PARAM_S *param, ISP_AWB_RESULT_S *r)
{
    (void)param;
    return fixed_awb_run(id, NULL, r, 0);
}

static void *isp_run(void *unused)
{
    (void)unused;
    step(HI_MPI_ISP_Run(cam->pipe), "isp_run_returned");
    return NULL;
}

/* Board-proven BGGR (camera.md: correct colour); sc2310-init 5 infers RGGB. OET_BAYER selects. */
static ISP_BAYER_FORMAT_E bayer(void)
{
    const char *b = getenv("OET_BAYER");
    if (!b) return BAYER_BGGR;
    return !strcmp(b, "rggb") ? BAYER_RGGB : !strcmp(b, "grbg") ? BAYER_GRBG : !strcmp(b, "gbrg") ? BAYER_GBRG : BAYER_BGGR;
}

/* Mains anti-flicker on the running ISP: hz 50 or 60, 0 = off. oetd only. */
int oet_cam_antiflicker(int hz)
{
    ISP_EXPOSURE_ATTR_S e;
    HI_S32 rg = HI_MPI_ISP_GetExposureAttr(cam->pipe, &e), rs = rg;
    if (rg == HI_SUCCESS) {
        e.stAuto.stAntiflicker.bEnable = hz ? HI_TRUE : HI_FALSE;
        if (hz) e.stAuto.stAntiflicker.u8Frequency = hz;
        e.stAuto.stAntiflicker.enMode = ISP_ANTIFLICKER_NORMAL_MODE;
        rs = HI_MPI_ISP_SetExposureAttr(cam->pipe, &e);
        rg = HI_MPI_ISP_GetExposureAttr(cam->pipe, &e);
    }
    printf("OET_VIDEO antiflicker hz=%d set_rc=0x%08x get_rc=0x%08x readback en=%d hz=%d mode=%d\n", hz, (unsigned)rs,
           (unsigned)rg, e.stAuto.stAntiflicker.bEnable, e.stAuto.stAntiflicker.u8Frequency, e.stAuto.stAntiflicker.enMode);
    fflush(stdout);
    return rs != HI_SUCCESS || rg != HI_SUCCESS;
}

static int isp_start(void)
{
    VI_PIPE p = cam->pipe;
    ISP_SNS_ATTR_INFO_S attr = {.eSensorId = cam->id};
    ISP_SENSOR_REGISTER_S sns = {0};
    ISP_PUB_ATTR_S pub = {0};
    sns.stSnsExp.pfn_cmos_sensor_init = sensor_owned_by_caller;
    sns.stSnsExp.pfn_cmos_sensor_exit = sensor_owned_by_caller;
    sns.stSnsExp.pfn_cmos_set_pixel_detect = no_pixel_detect;
    sns.stSnsExp.pfn_cmos_get_isp_black_level = black_level;
    sns.stSnsExp.pfn_cmos_get_isp_default = isp_defaults;
    sns.stSnsExp.pfn_cmos_get_sns_reg_info = reg_info;
    sns.stSnsExp.pfn_cmos_set_image_mode = image_mode;
    sns.stSnsExp.pfn_cmos_set_wdr_mode = wdr_mode;
    ae_lib.s32Id = awb_lib.s32Id = p;
    if (step(HI_MPI_ISP_SensorRegCallBack(p, &attr, &sns), "isp_register_sensor")) return 1;
    st_isp_sns = 1;
    if (cam->sdk3a) {
        /* The SDK sample order: sensor callbacks first, then the AE and AWB libraries. */
        AE_SENSOR_REGISTER_S ae = {.stSnsExp = {
            .pfn_cmos_get_ae_default = sc2310_ae_default, .pfn_cmos_fps_set = sc2310_ae_fps,
            .pfn_cmos_slow_framerate_set = sc2310_ae_slow, .pfn_cmos_inttime_update = sc2310_ae_inttime,
            .pfn_cmos_gains_update = sc2310_ae_gains}};
        AWB_SENSOR_REGISTER_S awb = {.stSnsExp.pfn_cmos_get_awb_default = sc2310_awb_default};
        snprintf(ae_lib.acLibName, sizeof ae_lib.acLibName, "%s", HI_AE_LIB_NAME);
        snprintf(awb_lib.acLibName, sizeof awb_lib.acLibName, "%s", HI_AWB_LIB_NAME);
        if (step(HI_MPI_AE_SensorRegCallBack(p, &ae_lib, &attr, &ae), "ae_register_sensor")) return 1;
        st_ae_sns = 1;
        if (step(HI_MPI_AWB_SensorRegCallBack(p, &awb_lib, &attr, &awb), "awb_register_sensor")) return 1;
        st_awb_sns = 1;
        if (step(HI_MPI_AE_Register(p, &ae_lib), "ae_register_hisi_ae_lib")) return 1;
        st_ae = 1;
        if (step(HI_MPI_AWB_Register(p, &awb_lib), "awb_register_hisi_awb_lib")) return 1;
        st_awb = 1;
    } else {
        ISP_AE_REGISTER_S ae = {.stAeExpFunc = {.pfn_ae_init = fixed_ae_init, .pfn_ae_run = fixed_ae_run,
                                                .pfn_ae_ctrl = fixed_ae_ctrl, .pfn_ae_exit = fixed_exit}};
        ISP_AWB_REGISTER_S awb = {.stAwbExpFunc = {.pfn_awb_init = fixed_awb_init, .pfn_awb_run = fixed_awb_run,
                                                   .pfn_awb_ctrl = fixed_awb_ctrl, .pfn_awb_exit = fixed_exit}};
        snprintf(ae_lib.acLibName, sizeof ae_lib.acLibName, "oet_fixed_ae");
        snprintf(awb_lib.acLibName, sizeof awb_lib.acLibName, "oet_fixed_awb");
        if (step(HI_MPI_ISP_AELibRegCallBack(p, &ae_lib, &ae), "register_fixed_ae")) return 1;
        st_ae = 1;
        if (step(HI_MPI_ISP_AWBLibRegCallBack(p, &awb_lib, &awb), "register_fixed_awb")) return 1;
        st_awb = 1;
    }
    if (step(HI_MPI_ISP_MemInit(p), "isp_mem_init")) return 1;
    st_mem = 1;
    pub.stWndRect.u32Width = pub.stSnsSize.u32Width = 1920;
    pub.stWndRect.u32Height = pub.stSnsSize.u32Height = 1080;
    pub.f32FrameRate = cam->raw10 ? 25.0f : sc2310_fps;
    pub.enBayer = bayer();
    pub.enWDRMode = WDR_MODE_NONE;
    printf("%s isp_bayer %d\n", cam->tag, pub.enBayer);
    if (step(HI_MPI_ISP_SetPubAttr(p, &pub), "isp_pub_attr") || step(HI_MPI_ISP_Init(p), "isp_init")) return 1;
    if (cam->sdk3a) {
        /* Fixed frame rate: no slow shutter, so the cadence measures the sensor, not the AE. */
        ISP_EXPOSURE_ATTR_S e;
        if (step(HI_MPI_ISP_GetExposureAttr(p, &e), "ae_attr_get")) return 1;
        e.bByPass = HI_FALSE;
        e.enOpType = OP_TYPE_AUTO;
        e.stAuto.enAEMode = AE_MODE_FIX_FRAME_RATE;
        if (step(HI_MPI_ISP_SetExposureAttr(p, &e), "ae_attr_auto_fix_frame_rate") ||
            step(HI_MPI_ISP_GetExposureAttr(p, &e), "ae_attr_readback")) return 1;
        if (cam->antiflicker_hz && oet_cam_antiflicker(cam->antiflicker_hz) == 0)
            HI_MPI_ISP_GetExposureAttr(p, &e);
        printf("%s ae_attr op=%d mode=%d compensation=%u exptime=%u..%u again=%u..%u dgain=%u..%u ispdgain=%u..%u "
               "antiflicker=%d hmax_ns_or_us=%u line_rate=%.0f vts=%u\n", cam->tag, e.enOpType, e.stAuto.enAEMode,
               e.stAuto.u8Compensation, e.stAuto.stExpTimeRange.u32Min, e.stAuto.stExpTimeRange.u32Max,
               e.stAuto.stAGainRange.u32Min, e.stAuto.stAGainRange.u32Max, e.stAuto.stDGainRange.u32Min,
               e.stAuto.stDGainRange.u32Max, e.stAuto.stISPDGainRange.u32Min, e.stAuto.stISPDGainRange.u32Max,
               e.stAuto.stAntiflicker.bEnable, sc2310_hmax(), sc2310_line_rate, sc2310_vts_std);
    }
    if (pthread_create(&isp_thread, NULL, isp_run, NULL)) return step(-1, "isp_thread");
    st_thread = 1;
    return step(0, cam->sdk3a ? "isp_started_sdk_ae_awb" : "isp_started_fixed_ae_awb");
}

static int isp_stop(void)
{
    VI_PIPE p = cam->pipe;
    int failed = 0;
    if (st_mem) failed |= step(HI_MPI_ISP_Exit(p), "isp_exit");
    if (st_thread && pthread_join(isp_thread, NULL)) failed = 1;
    if (cam->sdk3a) {
        if (st_awb) failed |= step(HI_MPI_AWB_UnRegister(p, &awb_lib), "awb_unregister");
        if (st_ae) failed |= step(HI_MPI_AE_UnRegister(p, &ae_lib), "ae_unregister");
        if (st_awb_sns) failed |= step(HI_MPI_AWB_SensorUnRegCallBack(p, &awb_lib, cam->id), "awb_unregister_sensor");
        if (st_ae_sns) failed |= step(HI_MPI_AE_SensorUnRegCallBack(p, &ae_lib, cam->id), "ae_unregister_sensor");
    } else {
        if (st_awb) failed |= step(HI_MPI_ISP_AWBLibUnRegCallBack(p, &awb_lib), "unregister_fixed_awb");
        if (st_ae) failed |= step(HI_MPI_ISP_AELibUnRegCallBack(p, &ae_lib), "unregister_fixed_ae");
    }
    if (st_isp_sns) failed |= step(HI_MPI_ISP_SensorUnRegCallBack(p, cam->id), "isp_unregister_sensor");
    st_mem = st_thread = st_awb = st_ae = st_awb_sns = st_ae_sns = st_isp_sns = 0;
    return failed;
}

/* ---- VI: dev -> offline pipe (RAW dump) -> channel 0 NV21, as the reference path ---- */
static int vi_start(void)
{
    VB_CONFIG_S vb = {0};
    VI_DEV_ATTR_S dev = {0};
    VI_DEV_BIND_PIPE_S bind = {0};
    VI_PIPE_ATTR_S pipe = {0};
    VI_VPSS_MODE_S mode = {0};
    VI_DUMP_ATTR_S dump = {0};
    VI_CHN_ATTR_S chn = {0};
    HI_MPI_SYS_Exit();
    HI_MPI_VB_Exit();
    vb.u32MaxPoolCnt = 2;
    vb.astCommPool[0].u64BlkSize = 1920 * 1080 * 2;
    vb.astCommPool[0].u32BlkCnt = 3;
    vb.astCommPool[1].u64BlkSize = 1920 * 1080 * 3 / 2;
    vb.astCommPool[1].u32BlkCnt = 8;
    if (step(HI_MPI_VB_SetConfig(&vb), "vb_config") || step(HI_MPI_VB_Init(), "vb_init")) return 1;
    st_vb = 1;
    if (step(HI_MPI_SYS_Init(), "sys_init")) return 1;
    st_sys = 1;
    for (unsigned i = 0; i < VI_MAX_PIPE_NUM; ++i) mode.aenMode[i] = VI_OFFLINE_VPSS_OFFLINE;
    if (step(HI_MPI_SYS_SetVIVPSSMode(&mode), "vi_vpss_mode_offline")) return 1;
    dev.enIntfMode = VI_MODE_MIPI;
    dev.enDataRate = DATA_RATE_X1;
    dev.enWorkMode = VI_WORK_MODE_1Multiplex;
    dev.enScanMode = VI_SCAN_PROGRESSIVE;
    dev.au32ComponentMask[0] = 0xFFF00000;
    dev.enDataSeq = VI_DATA_SEQ_YUYV;
    dev.stSynCfg.enVsync = VI_VSYNC_PULSE;
    dev.stSynCfg.enVsyncNeg = VI_VSYNC_NEG_LOW;
    dev.stSynCfg.enHsync = VI_HSYNC_VALID_SINGNAL;
    dev.stSynCfg.enHsyncNeg = VI_HSYNC_NEG_HIGH;
    dev.stSynCfg.enVsyncValid = VI_VSYNC_VALID_SINGAL;
    dev.stSynCfg.enVsyncValidNeg = VI_VSYNC_VALID_NEG_HIGH;
    dev.enInputDataType = VI_DATA_TYPE_RGB;
    dev.stSize.u32Width = 1920;
    dev.stSize.u32Height = 1080;
    dev.stWDRAttr.enWDRMode = WDR_MODE_NONE;
    dev.stWDRAttr.u32CacheLine = 1080;
    for (unsigned i = 0; i < VI_MAX_ADCHN_NUM; ++i) dev.as32AdChnId[i] = -1;
    if (step(HI_MPI_VI_SetDevAttr(cam->vi_dev, &dev), "vi_dev_attr") || step(HI_MPI_VI_EnableDev(cam->vi_dev), "vi_enable_dev")) return 1;
    st_dev = 1;
    bind.u32Num = 1;
    bind.PipeId[0] = cam->pipe;
    if (step(HI_MPI_VI_SetDevBindPipe(cam->vi_dev, &bind), "vi_bind_dev_pipe")) return 1;
    pipe.enPipeBypassMode = VI_PIPE_BYPASS_NONE;
    pipe.bIspBypass = HI_FALSE;
    pipe.u32MaxW = 1920;
    pipe.u32MaxH = 1080;
    pipe.enPixFmt = cam->raw10 ? PIXEL_FORMAT_RGB_BAYER_10BPP : PIXEL_FORMAT_RGB_BAYER_12BPP;
    pipe.enCompressMode = COMPRESS_MODE_NONE;
    pipe.enBitWidth = cam->raw10 ? DATA_BITWIDTH_10 : DATA_BITWIDTH_12;
    pipe.stNrAttr.enPixFmt = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    pipe.stNrAttr.enBitWidth = DATA_BITWIDTH_8;
    pipe.stNrAttr.enNrRefSource = VI_NR_REF_FROM_RFR;
    pipe.stNrAttr.enCompressMode = COMPRESS_MODE_NONE;
    pipe.stFrameRate.s32SrcFrameRate = pipe.stFrameRate.s32DstFrameRate = -1;
    if (step(HI_MPI_VI_CreatePipe(cam->pipe, &pipe), cam->raw10 ? "vi_create_pipe_raw10" : "vi_create_pipe_raw12")) return 1;
    st_pipe = 1;
    if (step(HI_MPI_VI_StartPipe(cam->pipe), "vi_start_pipe")) return 1;
    st_run = 1;
    dump.bEnable = HI_TRUE;
    dump.u32Depth = 2;
    dump.enDumpType = VI_DUMP_TYPE_RAW;
    if (step(HI_MPI_VI_SetPipeDumpAttr(cam->pipe, &dump), "vi_raw_dump_on")) return 1;
    st_dump = 1;
    chn.stSize.u32Width = 1920;
    chn.stSize.u32Height = 1080;
    chn.enPixelFormat = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    chn.enDynamicRange = DYNAMIC_RANGE_SDR8;
    chn.enVideoFormat = VIDEO_FORMAT_LINEAR;
    chn.enCompressMode = COMPRESS_MODE_NONE;
    chn.u32Depth = 1;
    chn.stFrameRate.s32SrcFrameRate = chn.stFrameRate.s32DstFrameRate = -1;
    if (step(HI_MPI_VI_SetChnAttr(cam->pipe, 0, &chn), "vi_chn_attr_nv21")) return 1;
    if (cam->rotation && step(HI_MPI_VI_SetChnRotation(cam->pipe, 0, cam->rotation), "vi_chn_rotation")) return 1;
    if (step(HI_MPI_VI_EnableChn(cam->pipe, 0), "vi_enable_chn")) return 1;
    st_chn = 1;
    return isp_start();
}

static int vi_stop(void)
{
    VI_DUMP_ATTR_S dump = {0};
    int failed = isp_stop();
    if (st_dump) failed |= step(HI_MPI_VI_SetPipeDumpAttr(cam->pipe, &dump), "vi_raw_dump_off");
    if (st_chn) failed |= step(HI_MPI_VI_DisableChn(cam->pipe, 0), "vi_disable_chn");
    if (st_run) failed |= step(HI_MPI_VI_StopPipe(cam->pipe), "vi_stop_pipe");
    if (st_pipe) failed |= step(HI_MPI_VI_DestroyPipe(cam->pipe), "vi_destroy_pipe");
    if (st_dev) failed |= step(HI_MPI_VI_DisableDev(cam->vi_dev), "vi_disable_dev");
    if (st_sys) failed |= step(HI_MPI_SYS_Exit(), "sys_exit");
    if (st_vb) failed |= step(HI_MPI_VB_Exit(), "vb_exit");
    st_dump = st_chn = st_run = st_pipe = st_dev = st_sys = st_vb = 0;
    return failed;
}

static void pipe_status(VI_PIPE_STATUS_S *s)
{
    HI_S32 rc = HI_MPI_VI_QueryPipeStatus(cam->pipe, s);
    printf("%s vi_pipe_status rc=0x%08x enable=%d int_cnt=%u fps=%u lost=%u vb_fail=%u size=%ux%u\n", cam->tag,
           (unsigned)rc, s->bEnable, s->u32IntCnt, s->u32FrameRate, s->u32LostFrame, s->u32VbFail,
           s->stSize.u32Width, s->stSize.u32Height);
    fflush(stdout);
}

/* ---- sensor mode ---- */
static int program(void)
{
    const struct { uint16_t reg; uint8_t value; } *table = cam->raw10 ? (const void *)sc2232_mode : (const void *)public_mode;
    unsigned count = cam->raw10 ? sizeof sc2232_mode / sizeof *sc2232_mode : sizeof public_mode / sizeof *public_mode - 1;
    const struct { uint16_t reg; uint8_t value; } expected[] = {
        {0x0100, 1}, {0x3031, cam->depth}, {0x320e, cam->vts >> 8}, {0x320f, cam->vts & 255}};
    uint8_t value;
    for (unsigned i = 0; i < count; ++i) {
        uint8_t v = table[i].reg == 0x320e ? cam->vts >> 8 : table[i].reg == 0x320f ? cam->vts & 255 : table[i].value;
        if (stopped) return 1;
        if (reg_write(i2c, table[i].reg, v)) {
            printf("%s mode_write_failed index=%u reg=0x%04x\n", cam->tag, i, table[i].reg);
            return 1;
        }
    }
    printf("%s mode_programmed writes=%u vts=%u\n", cam->tag, count, cam->vts);
    /* The sequence writes VTS only before streaming; write it again now that the sensor streams,
     * in case the standby write does not latch (capture 1.4 check 2). */
    if (reg_write(i2c, 0x320e, cam->vts >> 8) || reg_write(i2c, 0x320f, cam->vts & 255)) return step(-1, "vts_rewrite_after_stream_on");
    step(0, "vts_rewrite_after_stream_on");
    for (unsigned i = 0; i < sizeof expected / sizeof *expected; ++i) {
        if (reg_read(i2c, expected[i].reg, &value)) return step(-1, "mode_read");
        printf("%s mode_read reg=0x%04x value=0x%02x expected=0x%02x\n", cam->tag, expected[i].reg, value, expected[i].value);
        if (value != expected[i].value) return step(-1, "mode_readback");
    }
    return step(0, "mode_readback_ok");
}

static int rx_observe(void)
{
    usleep(200000);
    dump_proc("/proc/umap/mipi_rx", "mipi_status");
    return 0;
}

static int bounded_mmap(uint64_t phys, size_t bytes, void **out)
{
    if (phys < 0x90000000ULL || phys > 0x94000000ULL - bytes) return 1;
    *out = HI_MPI_SYS_Mmap(phys, bytes);
    return *out == NULL;
}

static int write_file(const char *path, const void *data, size_t bytes)
{
    size_t done = 0;
    int fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd < 0) return 1;
    while (done < bytes) {
        ssize_t n = write(fd, (const char *)data + done, bytes - done);
        if (n <= 0) break;
        done += (size_t)n;
    }
    if (close(fd) || done != bytes) { unlink(path); return 1; }
    return 0;
}

static int raw_capture(void)
{
    VIDEO_FRAME_INFO_S f = {0};
    VI_DUMP_ATTR_S off = {0};
    const unsigned min_stride = cam->raw10 ? 2400 : 2880;
    void *pixels;
    int result = 1;
    if (step(HI_MPI_VI_GetPipeFrame(cam->pipe, &f, 1200), "get_raw_frame")) {
        dump_proc("/proc/umap/vi", "vi_state");
        return 1;
    }
    printf("%s raw_frame width=%u height=%u stride=%u format=%d compression=%d bits=%d pts=%llu\n", cam->tag,
           f.stVFrame.u32Width, f.stVFrame.u32Height, f.stVFrame.u32Stride[0], f.stVFrame.enPixelFormat,
           f.stVFrame.enCompressMode, cam->raw10 ? 10 : 12, (unsigned long long)f.stVFrame.u64PTS);
    size_t bytes = (size_t)f.stVFrame.u32Stride[0] * 1080;
    if (f.stVFrame.u32Width == 1920 && f.stVFrame.u32Height == 1080 &&
        f.stVFrame.enPixelFormat == (cam->raw10 ? PIXEL_FORMAT_RGB_BAYER_10BPP : PIXEL_FORMAT_RGB_BAYER_12BPP) &&
        f.stVFrame.enCompressMode == COMPRESS_MODE_NONE && f.stVFrame.u32Stride[0] >= min_stride &&
        f.stVFrame.u32Stride[0] <= 4096 && !bounded_mmap(f.stVFrame.u64PhyAddr[0], bytes, &pixels)) {
        result = write_file(cam->raw_path, pixels, bytes);
        if (!result) printf("%s raw_saved path=%s bytes=%zu\n", cam->tag, cam->raw_path, bytes);
        result |= step(HI_MPI_SYS_Munmap(pixels, bytes), "raw_unmap");
    }
    result |= step(HI_MPI_VI_ReleasePipeFrame(cam->pipe, &f), "raw_release");
    /* Dump off before the NV21 loop, as the reference does. */
    if (!step(HI_MPI_VI_SetPipeDumpAttr(cam->pipe, &off), "vi_raw_dump_off")) st_dump = 0;
    return result;
}

/* ---- camera: NV21 cadence window, AE/AWB state, and the frame-rate readbacks ---- */
static int save_nv21(const VIDEO_FRAME_INFO_S *f, const char *path)
{
    int fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600), failed = fd < 0;
    for (unsigned plane = 0; !failed && plane < 2; ++plane) {
        size_t stride = f->stVFrame.u32Stride[plane];
        unsigned rows = plane ? 540 : 1080;
        unsigned char *data;
        if (stride < 1920 || stride > 4096 || bounded_mmap(f->stVFrame.u64PhyAddr[plane], stride * rows, (void **)&data)) { failed = 1; break; }
        for (unsigned row = 0; row < rows && !failed; ++row)
            failed = write(fd, data + row * stride, 1920) != 1920;
        failed |= HI_MPI_SYS_Munmap(data, stride * rows) != HI_SUCCESS;
    }
    if (fd >= 0 && close(fd)) failed = 1;
    if (failed) unlink(path);
    else printf("%s nv21_saved path=%s bytes=%d\n", cam->tag, path, 1920 * 1080 * 3 / 2);
    return failed;
}

static void ae_report(unsigned index)
{
    ISP_EXP_INFO_S e = {0};
    ISP_WB_INFO_S wb = {0};
    HI_S32 rc = HI_MPI_ISP_QueryExposureInfo(cam->pipe, &e);
    printf("%s ae index=%u rc=0x%08x exp_us=%u again=%u dgain=%u ispdgain=%u iso=%u luma=%u at_max=%d hist_error=%d "
           "sensor_expo=%u again64=%u dgain128=%u batches=%u errors=%u\n", cam->tag, index, (unsigned)rc, e.u32ExpTime,
           e.u32AGain, e.u32DGain, e.u32ISPDGain, e.u32ISO, e.u8AveLum, e.bExposureIsMAX, e.s16HistError,
           sc2310_expo, sc2310_again, sc2310_dgain, ae_batches, ae_errors);
    rc = HI_MPI_ISP_QueryWBInfo(cam->pipe, &wb);
    printf("%s awb index=%u rc=0x%08x gains=%u,%u,%u,%u temp=%u saturation=%u ccm=", cam->tag, index, (unsigned)rc,
           wb.u16Rgain, wb.u16Grgain, wb.u16Gbgain, wb.u16Bgain, wb.u16ColorTemp, wb.u16Saturation);
    for (unsigned i = 0; i < 9; ++i) printf("%s%04x", i ? "," : "", wb.au16CCM[i]);
    printf("\n");
    fflush(stdout);
}

/* capture 1.4: clock selector, VTS, integration against 2 x VTS - 6, cadence over >= 10 s. */
static int fps_diagnosis(double pts_fps, unsigned gaps)
{
    uint32_t crg = 0;
    uint8_t r[7], vts_h = 0, vts_l = 0;
    VI_PIPE_STATUS_S s = {0};
    int crg_ok = !crg_report(&crg);
    int failed = reg_read(i2c, 0x320e, &vts_h) | reg_read(i2c, 0x320f, &vts_l);
    for (unsigned i = 0; i < 7; ++i) failed |= reg_read(i2c, 0x3e00 + i + (i >= 3 ? 3 : 0), &r[i]);
    unsigned vts = vts_h << 8 | vts_l, expo = (r[0] & 15) << 12 | r[1] << 4 | r[2] >> 4;
    printf("%s sensor_read rc=%d 320e=0x%02x 320f=0x%02x vts=%u 3e00=0x%02x 3e01=0x%02x 3e02=0x%02x expo_half_lines=%u "
           "3e06=0x%02x 3e07=0x%02x 3e08=0x%02x 3e09=0x%02x\n", cam->tag, failed, vts_h, vts_l, vts, r[0], r[1], r[2],
           expo, r[3], r[4], r[5], r[6]);
    pipe_status(&s);
    unsigned sel = (crg >> 2) & 15;
    int stretch = vts >= 3 && expo > 2 * vts - 6;
    double line_rate = pts_fps * vts;
    printf("OET_SC2310_FPS crg_ok=%d sns0_sel=0x%x sns0_mhz=%s vts=%u expected_vts=%u expo=%u expo_max=%u stretch=%d "
           "pts_fps=%.3f vi_fps=%u lost=%u pts_gaps=%u measured_line_rate=%.0f vts_for_25fps=%u\n", crg_ok, sel,
           clock_mhz(sel), vts, cam->vts, expo, vts >= 3 ? 2 * vts - 6 : 0, stretch, pts_fps, s.u32FrameRate,
           s.u32LostFrame, gaps, line_rate, (unsigned)(line_rate / 25));
    /* Calibration knob: if the clock reads 27 MHz, VTS latched and nothing stretched or dropped,
     * the remaining cause is the line rate itself (capture 1.4, last paragraph). */
    if (crg_ok && sel == 0xa && vts == cam->vts && !stretch && !gaps && (pts_fps < 24.9 || pts_fps > 25.1))
        printf("OET_SC2310_LINE_RATE_SUGGEST OET_SC2310_LINE_RATE=%.0f\n", line_rate);
    fflush(stdout);
    return failed;
}

static int color_window(void)
{
    VIDEO_FRAME_INFO_S f;
    uint64_t first = 0, last = 0, max_gap = 0;
    unsigned gaps = 0, n = cam->window;
    for (unsigned i = 0; i < n; ++i) {
        int failed = 0;
        if (stopped) return step(-1, "stopped");
        HI_S32 rc = HI_MPI_VI_GetChnFrame(cam->pipe, 0, &f, 1200);
        if (rc != HI_SUCCESS) {
            printf("%s get_nv21_frame index=%u rc=0x%08x\n", cam->tag, i, (unsigned)rc);
            dump_proc("/proc/umap/vi", "vi_state");
            return 1;
        }
        uint64_t pts = f.stVFrame.u64PTS;
        if (i == 0) first = pts;
        else {
            uint64_t gap = pts - last;
            if (gap > max_gap) max_gap = gap;
            if (gap > 60000) gaps++; /* 1.5 frames at 25 fps */
        }
        last = pts;
        if (f.stVFrame.u32Width != 1920 || f.stVFrame.u32Height != 1080 ||
            f.stVFrame.enPixelFormat != PIXEL_FORMAT_YVU_SEMIPLANAR_420) failed = step(-1, "nv21_geometry");
        if (!failed && i % 50 == 0) ae_report(i);
        if (!failed && i == n - 1) failed = save_nv21(&f, "frame.nv21");
        failed |= HI_MPI_VI_ReleaseChnFrame(cam->pipe, 0, &f) != HI_SUCCESS;
        if (failed) return 1;
    }
    double seconds = (last - first) / 1e6, fps = seconds > 0 ? (n - 1) / seconds : 0;
    printf("%s cadence frames=%u window_s=%.3f pts_fps=%.3f max_gap_us=%llu gaps_over_60ms=%u\n", cam->tag, n,
           seconds, fps, (unsigned long long)max_gap, gaps);
    ae_report(n);
    return fps_diagnosis(fps, gaps);
}

/* ---- the run ---- */
static int identified;

/* Everything up to a streaming sensor: I2C, MIPI RX, sensor id, VI/ISP, sensor mode. A failure
 * returns 1 and leaves what was started for tear_down. */
static int bring_up(const struct cam *c)
{
    uint8_t high = 0, low = 0;
    cam = c;
    identified = 0;
    i2c = i2c_open(c->bus);
    if (step(i2c < 0 ? -1 : 0, c->bus ? "open_i2c1" : "open_i2c0")) return 1;
    if (c->sdk3a) {
        ae_i2c = i2c_open(c->bus);
        if (step(ae_i2c < 0 ? -1 : 0, "open_ae_i2c")) return 1;
    }
    if (c->own_sensor && sensor1_setup()) return 1;
    if (rx_start()) return 1;
    if (c->own_sensor) usleep(20000);
    if (reg_read(i2c, 0x3107, &high) || reg_read(i2c, 0x3108, &low)) {
        step(-1, "sensor_id_read");
        if (!c->own_sensor) return 1;
        /* Sensor 1: retry after a longer reset release, then scan the bus before giving up. */
        int ok = 0;
        for (unsigned ms = 100; ms <= 300 && !ok; ms += 200) {
            usleep(ms * 1000);
            ok = !reg_read(i2c, 0x3107, &high) && !reg_read(i2c, 0x3108, &low);
            printf("%s sensor_id_retry after_ms=%u ok=%d\n", c->tag, ms, ok);
        }
        if (!ok) {
            /* Hypothesis: sensor 2 is on another bus than I2C1 (stock muxes i2c0, i2c2 and i2c3, not i2c1). */
            for (int bus = 0; bus <= 2; ++bus) {
                int fd = bus == c->bus ? i2c : i2c_open(bus);
                printf("%s scan_bus=%d ", c->tag, bus);
                if (fd >= 0) i2c_scan(fd, c->tag); else puts("open_failed");
                if (fd >= 0 && fd != i2c) close(fd);
            }
            return 1;
        }
    }
    identified = 1;
    /* SC2310 answers 0x23/0x11. The SC2232 value is not in the stock code (sensor2 1);
     * 0x22/0x32 is the public report, so it is printed, not enforced. */
    printf("%s sensor_id bus=%d address=0x30 reg3107=0x%02x reg3108=0x%02x expected=%s\n", c->tag, c->bus, high, low,
           c->raw10 ? "0x22,0x32(unverified)" : "0x23,0x11");
    if (!c->raw10 && (high != 0x23 || low != 0x11)) return 1;
    if (vi_start() || program()) return 1;
    sensor_ready = 1;
    return 0;
}

static int tear_down(void)
{
    uint8_t value = 255;
    int result = 0;
    sensor_ready = 0;
    if (identified) {
        if (reg_write(i2c, 0x0100, 0) || reg_read(i2c, 0x0100, &value) || value) result |= step(-1, "stream_stop");
        else step(0, "stream_stopped");
    }
    result |= vi_stop() | rx_stop();
    if (cam->own_sensor) sensor1_restore();
    if (ae_i2c >= 0) close(ae_i2c);
    if (i2c >= 0) close(i2c);
    ae_i2c = i2c = -1;
    return result;
}

static int run(const struct cam *c)
{
    struct sigaction action = {.sa_handler = on_signal};
    int result = 1;
    stopped = 0;
    sigemptyset(&action.sa_mask);
    sigaction(SIGINT, &action, NULL);
    sigaction(SIGTERM, &action, NULL);
    sigaction(SIGALRM, &action, NULL);
    alarm(c->alarm_s);
    if (bring_up(c)) goto out;
    if (rx_observe() || raw_capture()) goto out;
    if (c->window && color_window()) goto out;
    if (!c->window) {
        VI_PIPE_STATUS_S s = {0};
        pipe_status(&s);
    }
    result = 0;
out:
    result |= tear_down();
    alarm(0);
    if (stopped) result = 1;
    printf("%s %s\n", c->tag, result ? "FAILED" : "OK");
    fflush(stdout);
    return result;
}

/* oetd: the same sensor sequence as oet_camera_auto, left streaming. VI channel 0 of pipe 0 is
 * 1920x1080 NV21 and the caller binds it. No signals, no alarm, no RAW dump read. oet_sys_shared
 * (mpp_shim.c) tells the audio calls that SYS and VB belong to the camera. */
extern int oet_sys_shared;
#define OET_CAM_ROTATION ROTATION_0 /* VI chn rotation: no frames reach VPSS with ROTATION_270 (attempt 1); video.c rotates in VPSS */
#define OET_MAINS_HZ 50 /* 50 or 60 */
static struct cam oetd_cam = {.tag = "OET_CAM", .raw_path = "frame.raw", .bus = 0, .mipi_dev = 0, .vi_dev = 0,
                              .pipe = 0, .sdk3a = 1, .lanes = {0, 2, -1, -1}, .id = 2310, .depth = 0x0c,
                              .rotation = OET_CAM_ROTATION, .antiflicker_hz = OET_MAINS_HZ};

int oet_cam_start(void)
{
    sc2310_3a_configure();
    oetd_cam.vts = sc2310_vts_std;
    stopped = 0;
    if (bring_up(&oetd_cam)) {
        tear_down();
        return 1;
    }
    oet_sys_shared = 1;
    return 0;
}

int oet_cam_stop(void)
{
    oet_sys_shared = 0;
    return tear_down();
}

/* camera: SC2310 on I2C0, MIPI RX0 lanes {0,2}, VI dev 0 / pipe 0, RAW12, SDK AE/AWB.
 * 250 NV21 frames: 10 s at 25 fps, the window capture 1.4 check 4 asks for. */
int oet_camera_auto(void)
{
    sc2310_3a_configure();
    struct cam c = {.tag = "OET_CAM", .raw_path = "frame.raw", .bus = 0, .mipi_dev = 0, .vi_dev = 0, .pipe = 0,
                    .sdk3a = 1, .lanes = {0, 2, -1, -1}, .id = 2310, .depth = 0x0c, .vts = sc2310_vts_std,
                    .window = 250, .alarm_s = 40};
    return run(&c);
}

/* camera2: SC2232 on I2C1, MIPI RX1, VI dev 1 / pipe 2 (the pipe the stock library ties to it),
 * RAW10, fixed AE/AWB. Lanes {1,3} by default (sensor2 4: the free lanes with 2+2 division);
 * lanes01 selects the stock override {0,1}. The open RX driver maps both to PHY lanes 1 and 3. */
int oet_camera2(int lanes01)
{
    struct cam c = {.tag = "OET_CAM2", .raw_path = "frame2.raw", .bus = 1, .mipi_dev = 1, .vi_dev = 1, .pipe = 2,
                    .raw10 = 1, .own_sensor = 1, .lanes = {1, 3, -1, -1}, .id = 2232, .depth = 0x0a, .vts = 1351,
                    .alarm_s = 15};
    if (lanes01) c.lanes[0] = 0, c.lanes[1] = 1;
    return run(&c);
}
