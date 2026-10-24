/* oet-probe camera: the board-proven SC2310 RAW path, compiled unchanged from
 * br-ext-oet213h/imported/reference/package/oet-hwd/sensor_native_id.c with OET_PUBLIC_MODE,
 * OET_MIPI_RX and OET_VI_CAPTURE: ID read, MIPI RX0, VI RAW dump, sensor mode, one frame saved
 * to ./frame.raw, stream off, cleanup. The mode table is csrc/sc2310_public_mode.h. */
#define OET_PUBLIC_MODE
#define OET_MIPI_RX
#define OET_VI_CAPTURE
/* Attempt 3: in offline mode the pipe drops every frame unless the ISP back end runs (2026-10-24: IntCnt 35, LostFrame 33). */
#define OET_ISP_CAPTURE
#define OET_ISP_SHARPEN_PERCENT 25 /* camera_settings.h default */
#include <stdio.h>
#include "hi_common.h"
#include "hi_comm_vi.h"
#include "mpi_vi.h"

/* Diagnostic: if no frame arrives, print the VI state before the reference code tears the pipe down. */
static HI_S32 oet_get_pipe_frame(VI_PIPE pipe, VIDEO_FRAME_INFO_S *frame, HI_S32 ms)
{
    HI_S32 rc = HI_MPI_VI_GetPipeFrame(pipe, frame, ms);
    if (rc != HI_SUCCESS) {
        char line[512];
        FILE *f = fopen("/proc/umap/vi", "r");
        puts("OET_PROBE_VI_STATE_BEGIN");
        while (f && fgets(line, sizeof line, f)) fputs(line, stdout);
        if (f) fclose(f);
        puts("OET_PROBE_VI_STATE_END");
    }
    return rc;
}
#define HI_MPI_VI_GetPipeFrame oet_get_pipe_frame

#define main oet_camera_main
#include "sensor_native_id.c"
