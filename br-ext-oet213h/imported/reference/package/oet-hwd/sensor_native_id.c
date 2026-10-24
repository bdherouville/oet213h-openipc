#define _POSIX_C_SOURCE 200809L
/* Fixed SC2310 ID reader after qualified sys_config supplies clock/reset/pads.
 * The optional OET_PUBLIC_MODE build additionally programs the pinned public
 * mode, verifies geometry and stops streaming. No bus scan or MMIO.
 * ID addresses derive from sensor_id.c; mode table retains its GPLv2 notice. */
#include <fcntl.h>
#include <linux/i2c-dev.h>
#include <linux/i2c.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>
#ifdef OET_SDK_AE
#include "camera_settings.h"
static int read_id(int fd, uint16_t reg, uint8_t *value);
#endif
#ifdef OET_PUBLIC_MODE
#include <signal.h>
#include <time.h>
static volatile sig_atomic_t stopped;
static int preview_live;
#ifdef OET_JPEG_CAPTURE
static int capture_timed;
#ifdef OET_JPEG_SHEET
static unsigned capture_shots = 4;
#else
static unsigned capture_shots = 1;
#endif
#ifdef OET_JPEG_PORTRAIT
static int capture_portrait = 1;
#else
static int capture_portrait;
#endif
#endif
#include "sc2310_public_mode.h"
#ifdef OET_MIPI_RX
#include "mipi_native_rx.h"
#ifdef OET_VI_CAPTURE
#include "vi_native_capture.h"
#endif
#endif
static void stop_requested(int number) { (void)number; stopped = 1; }
static int write_register(int fd, uint16_t reg, uint8_t value)
{
    uint8_t bytes[3] = {reg >> 8, reg & 255, value};
    struct i2c_msg message = {.addr = 0x30, .flags = 0, .len = 3, .buf = bytes};
    struct i2c_rdwr_ioctl_data request = {.msgs = &message, .nmsgs = 1};
    return ioctl(fd, I2C_RDWR, &request) == 1 ? 0 : -1;
}
#endif

static int read_id(int fd, uint16_t reg, uint8_t *value)
{
    uint8_t address[2] = {reg >> 8, reg & 255};
    struct i2c_msg messages[2] = {
        {.addr = 0x30, .flags = 0, .len = 2, .buf = address},
        {.addr = 0x30, .flags = I2C_M_RD, .len = 1, .buf = value}
    };
    struct i2c_rdwr_ioctl_data request = {.msgs = messages, .nmsgs = 2};
    return ioctl(fd, I2C_RDWR, &request) == 2 ? 0 : -1;
}

int main(int argc, char **argv)
{
    struct stat info;
    unsigned long capabilities;
    uint8_t high = 0, low = 0;
    int fd, result = 1;
    int mode_trial = 0;
#ifdef OET_PUBLIC_MODE
    mode_trial = argc == 2 && !strcmp(argv[1], "--mode-trial");
#ifdef OET_FB_PREVIEW
    preview_live = argc == 2 && !strcmp(argv[1], "--preview");
    if (preview_live) mode_trial = 1;
#endif
#ifdef OET_JPEG_CAPTURE
    if (argc == 3 && !strcmp(argv[1], "--capture")) {
        if (!strcmp(argv[2], "portrait")) capture_shots = 1;
        else if (!strcmp(argv[2], "sheet")) capture_shots = 4;
        else return 2;
        capture_portrait = 1;
        capture_timed = 1;
        mode_trial = 1;
        printf("OET_CAPTURE_REQUEST format=%s shots=%u\n", argv[2], capture_shots);
    }
#endif
#endif
    if (argc == 1) {
        puts("OET_SENSOR_ID_PLAN i2c-0 addr=0x30 registers=0x3107,0x3108 no-device-access");
        return 0;
    }
    if (!mode_trial && (argc != 2 || strcmp(argv[1], "--read-id"))) return 2;
#ifdef OET_SDK_AE
    if(mode_trial && camera_settings_load()) { fputs("OET_CAMERA_SETTINGS_INVALID\n",stderr);return 2; }
#endif
#ifdef OET_PUBLIC_MODE
    if (mode_trial) {
        struct sigaction action = {.sa_handler = stop_requested};
        sigemptyset(&action.sa_mask);
        if (sigaction(SIGALRM, &action, NULL) || sigaction(SIGTERM, &action, NULL) ||
            sigaction(SIGINT, &action, NULL)) return 1;
    }
#endif
#ifdef OET_FB_PREVIEW
    alarm(preview_live ? 0 : 25);
#else
    alarm(8);
#endif
    fd = open("/dev/i2c-0", O_RDWR | O_CLOEXEC | O_NOFOLLOW);
    if (fd < 0) { perror("open i2c-0"); return 1; }
    if (fstat(fd, &info) || !S_ISCHR(info.st_mode) ||
        major(info.st_rdev) != 89 || minor(info.st_rdev) != 0) goto out;
    if (ioctl(fd, I2C_FUNCS, &capabilities) || !(capabilities & I2C_FUNC_I2C)) goto out;
    if (read_id(fd, 0x3107, &high) || read_id(fd, 0x3108, &low)) {
        perror("SC2310 combined ID read");
        goto out;
    }
    printf("OET_SENSOR_ID bus=0 address=0x30 reg3107=0x%02x reg3108=0x%02x\n", high, low);
    result = high == 0x23 && low == 0x11 ? 0 : 1;
    if (!result) puts("OET_SENSOR_SC2310_IDENTIFIED");
#ifdef OET_PUBLIC_MODE
    if (!result && mode_trial) {
        unsigned i;
        uint8_t value = 255;
        static const struct { uint16_t reg; uint8_t value; } expected[] = {
            {0x0100, 1}, {0x3031, 12}, {0x3208, 7}, {0x3209, 128},
            {0x320a, 4}, {0x320b, 56}, {0x320e, 0x05}, {0x320f, 0x47}
        };
        result = 1;
#ifdef OET_MIPI_RX
        if (rx_start()) goto mode_cleanup;
#ifdef OET_VI_CAPTURE
        if (vi_start()) goto mode_cleanup;
#endif
#endif
        for (i = 0; i < sizeof(public_mode) / sizeof(public_mode[0]); ++i) {
            if (stopped) goto mode_cleanup;
            if (public_mode[i].reg == SC2310_REG_END) break;
            if (public_mode[i].reg == SC2310_REG_DELAY) {
                struct timespec delay = {.tv_nsec = public_mode[i].value * 1000000L};
                if (nanosleep(&delay, NULL)) goto mode_cleanup;
            } else {
                unsigned char programmed = public_mode[i].value;
#ifdef OET_EXPOSURE_LINES
                /* Linear mode encoding from pinned sc2310_set_integration_time.
                 * The mode already sets 3314=04, valid for 300 > 0xa0 lines.
                 * Override these existing writes before the stream-on record. */
                const unsigned expo = OET_EXPOSURE_LINES * 2;
                if (public_mode[i].reg == 0x3e00) programmed = (expo >> 12) & 0x0f;
                if (public_mode[i].reg == 0x3e01) programmed = (expo >> 4) & 0xff;
                if (public_mode[i].reg == 0x3e02) programmed = (expo & 0x0f) << 4;
#endif
                if (write_register(fd, public_mode[i].reg, programmed)) {
                    fprintf(stderr, "OET_SENSOR_MODE_WRITE_FAILED index=%u reg=0x%04x\n", i, public_mode[i].reg);
                    goto mode_cleanup;
                }
            }
        }
        printf("OET_SENSOR_MODE_PROGRAMMED records=%u\n", i);
        for (i = 0; i < sizeof(expected) / sizeof(expected[0]); ++i) {
            if (stopped || read_id(fd, expected[i].reg, &value)) goto mode_cleanup;
            printf("OET_SENSOR_MODE_READ reg=0x%04x value=0x%02x\n", expected[i].reg, value);
            if (value != expected[i].value) goto mode_cleanup;
        }
        puts("OET_SENSOR_MODE_READBACK_OK RAW12_1920x1080");
#ifdef OET_EXPOSURE_LINES
        const unsigned expo = OET_EXPOSURE_LINES * 2;
        const unsigned char exposure_bytes[3] = {(expo >> 12) & 0x0f, (expo >> 4) & 0xff, (expo & 0x0f) << 4};
        for (i = 0; i < 3; ++i) {
            if (read_id(fd, 0x3e00 + i, &value) || value != exposure_bytes[i]) goto mode_cleanup;
            printf("OET_SENSOR_EXPOSURE_READ reg=0x%04x value=0x%02x\n", 0x3e00 + i, value);
        }
        printf("OET_SENSOR_EXPOSURE_VERIFIED lines=%u\n", OET_EXPOSURE_LINES);
#endif
#ifdef OET_MIPI_RX
        if (rx_observe()) goto mode_cleanup;
#ifdef OET_VI_CAPTURE
        if (vi_capture()) goto mode_cleanup;
#endif
#endif
        result = 0;
mode_cleanup:
        if (write_register(fd, 0x0100, 0) || read_id(fd, 0x0100, &value) || value != 0) {
            puts("OET_SENSOR_STREAM_STOP_FAILED");
            result = 1;
        } else puts("OET_SENSOR_STREAM_STOPPED");
#ifdef OET_MIPI_RX
#ifdef OET_VI_CAPTURE
        if (vi_cleanup()) result = 1;
#endif
        if (rx_stop()) result = 1;
#endif
        /* A live stream normally ends on request; preserve any capture/cleanup failure. */
        if (stopped && !preview_live) result = 1;
    }
#endif
out:
    if (close(fd)) result = 1;
    return result;
}
