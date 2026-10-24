/* Fixed RX0 path. Lane map {0,2}, 2+2 division is documented in
 * mipi_bringup_main.c / RX0-MODE-LEDGER.md. No private sensor table is used. */
#include "hi_mipi.h"
static int rx_fd = -1;
static combo_dev_t rx_dev;
static int rx_call(unsigned long request, void *argument, const char *name)
{
    int result = ioctl(rx_fd, request, argument);
    printf("OET_MIPI_IOCTL %s rc=%d\n", name, result);
    fflush(stdout);
    return result;
}
static int rx_stop(void)
{
    int result = 0;
    if (rx_fd >= 0) {
        if (rx_call(HI_MIPI_RESET_MIPI, &rx_dev, "reset_rx0_cleanup")) result = 1;
        if (rx_call(HI_MIPI_DISABLE_MIPI_CLOCK, &rx_dev, "disable_rx0_clock")) result = 1;
        if (close(rx_fd)) result = 1;
        rx_fd = -1;
        if (!result) puts("OET_MIPI_RESET_CLOCK_DISABLED");
    }
    return result;
}
static int rx_start(void)
{
    combo_dev_attr_t attr;
    lane_divide_mode_t division = LANE_DIVIDE_MODE_1;
    struct stat info;
    rx_fd = open("/dev/hi_mipi", O_RDWR | O_CLOEXEC | O_NOFOLLOW);
    if (rx_fd < 0 || fstat(rx_fd, &info) || !S_ISCHR(info.st_mode)) return -1;
    memset(&attr, 0, sizeof(attr));
    attr.devno = 0;
    attr.input_mode = INPUT_MODE_MIPI;
    attr.data_rate = MIPI_DATA_RATE_X1;
    attr.img_rect.width = 1920;
    attr.img_rect.height = 1080;
    attr.mipi_attr.input_data_type = DATA_TYPE_RAW_12BIT;
    attr.mipi_attr.wdr_mode = HI_MIPI_WDR_MODE_NONE;
    attr.mipi_attr.lane_id[0] = 0;
    attr.mipi_attr.lane_id[1] = 2;
    attr.mipi_attr.lane_id[2] = -1;
    attr.mipi_attr.lane_id[3] = -1;
    /* sys_config already supplies sensor0 clock and released reset. */
    return rx_call(HI_MIPI_SET_HS_MODE, &division, "divide_2plus2") ||
           rx_call(HI_MIPI_ENABLE_MIPI_CLOCK, &rx_dev, "enable_rx0_clock") ||
           rx_call(HI_MIPI_RESET_MIPI, &rx_dev, "reset_rx0") ||
           rx_call(HI_MIPI_SET_DEV_ATTR, &attr, "attributes_raw12_1920x1080_lanes0_2") ||
           rx_call(HI_MIPI_UNRESET_MIPI, &rx_dev, "release_rx0");
}
static int rx_observe(void)
{
    char buffer[4096];
    size_t total = 0;
    ssize_t count;
    struct timespec settle = {.tv_nsec = 200000000L};
    int fd;
    if (nanosleep(&settle, NULL)) return -1;
    fd = open("/proc/umap/mipi_rx", O_RDONLY | O_CLOEXEC);
    if (fd < 0) return -1;
    puts("OET_MIPI_STATUS_BEGIN");
    while ((count = read(fd, buffer, sizeof(buffer))) > 0) {
        total += (size_t)count;
        if (total > 65536 || fwrite(buffer, 1, (size_t)count, stdout) != (size_t)count) {
            close(fd);
            return -1;
        }
    }
    puts("OET_MIPI_STATUS_END");
    return close(fd) || count < 0 ? -1 : 0;
}
