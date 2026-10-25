# Security review: TekuConcept/HI3516CV500-SDK (2026-10-25)

## Scope and provenance

- Source: `https://github.com/TekuConcept/HI3516CV500-SDK`, shallow clone, one commit
  `f77636f2d7b025a97fd53231689c99e285678431` ("Dev Checkpoint 202105120058", TekuConcept, 2021-05-12).
  Paths below are relative to the clone root.
- Size: about 1188 files (520 `.c`, 396 `.h`, 196 `.S`, 25 `*.info.txt`, CMake, a few txt/json).
  There are no binary files: every file is text (`grep -rLI ''` returns nothing).
- Method: static reading only. Nothing in the tree was built, run or sourced. The greps covered
  credentials and shells, sockets, exec, `/dev/mem`, `ioremap`/`remap_pfn_range`, `copy_from_user`,
  base64, long hex arrays, IP and domain literals. A scanner for base64, IPs, domains and hex density
  ran from outside the tree with `python3 -I`. The hits were then read in context.
- What the tree contains:
  - **Real HiSilicon SDK source** (the parts HiSilicon ships as source): `hi_osal` (osal, mmz,
    himedia), `hifb`, `hi_mipi_rx/tx`, `hi3516cv500_isp`, `hi_pwm`, `hi_piris`, `hi_sensor_i2c/spi`,
    `sys_config`, `hi_cipher` user API, `securec`, headers. These are the only modules that
    `sdk/drivers/CMakeLists.txt` builds (lines 18–180).
  - **Disassembly of vendor binaries**: 196 `.S` files (1.1 M lines) with `*.info.txt` ELF dumps
    (symbols, relocations) of the closed `.ko`/`.so` files (VI, VPSS, VENC, TDE, VO, AIO, ISP 3A,
    svpruntime...). For example `sdk/drivers/hi3516cv500_vpss/hi3516cv500_vpss.S:1-30` starts with a
    file list and a `rodata[]` string table.
  - **Partial decompilation in C**: 59 files say "Reverse Engineered by TekuConcept" (`libraries/mpi`
    ×34, `dnvqe` ×11, `hiae`, `sns_gc2053`, `aacenc/dec`, `drivers/hi3516cv500_aio`,
    `bootrom/bootrom-re`). The driver C under `hi3516cv500_{sys,vpss,vi,vo,tde,...}` is incomplete
    (`hi3516cv500_sys` has 1183 lines of C beside a full `.S`) and the CMake does not build it.
  - **Research material**: a mask-ROM reconstruction (`sdk/bootrom/`), plus a host-side serial
    flasher with a DDR-init SPL (`sdk/fastburn/`).

## Executive summary

1. No backdoor, credential, shell launcher, network code, phone-home or download step was found.
   The only `connect(` is a local serial helper (`sdk/fastburn/fastburn.cpp:82`). No `.S` file
   contains an `svc`/`swi` instruction or a call to exec, socket or `usermodehelper`.
2. The kernel attack surface needs root: every osal device requires `CAP_SYS_RAWIO`+`CAP_SYS_ADMIN`
   to open, and `/dev/mmz_userdev` requires `CAP_SYS_RAWIO`. The real bugs below are therefore
   root → kernel or physical memory, not unprivileged → root.
3. The real bugs are vendor-standard: an MMZ `mmap` with no length bound (it works like `/dev/mem`),
   and a kernel stack overwrite in the `hifb` proc write handler. **The same two patterns are in this
   project's own `oet-s543-media` sources**, so they matter whether or not this SDK is reused.
4. The tree holds two things that are dangerous to run on this board: `fastburn` erases and writes
   NAND, and `sys_config.ko` drives a whole GPIO bank high and applies demo-board pinmux.
5. Legal risk is high. Most of the tree is proprietary HiSilicon/Huawei code with "All rights
   reserved" headers (374 files) or disassembly and decompilation of HiSilicon binaries. There is no
   repository licence. FDK-AAC (Fraunhofer licence, patents) and Mulan PSL v1 code are mixed in.

## Findings

| ID | Severity | File:line | What | Impact | Recommendation |
| --- | --- | --- | --- | --- | --- |
| S1 | High (needs root) | `sdk/drivers/hi_osal/mmz/mmz-userdev.c:763-887` (lookup at 775, "other core" path at 777, `vm_insert_page`/`remap_pfn_range` at 847–879) | `mmz_userdev_mmap` takes the physical offset from `vm_pgoff`. When the offset falls inside **any** MMZ block (any process's, no ownership check), it maps the **full VMA length** and never compares it with the end of the block. Pages that pass `pfn_valid` go through `vm_insert_page`; all others go through `remap_pfn_range`. | Whoever can open `/dev/mmz_userdev` (CAP_SYS_RAWIO, line 141) gets read/write access to physical memory past any MMZ buffer: kernel RAM, other processes, registers. This bypasses `STRICT_DEVMEM`. Not reachable without root. | Do not reuse as is. If MMZ is kept, clamp `size` to `mmb->length - mmb_offset`, require that the block belongs to the caller (`get_mmbinfo`), and keep the device root-only. Same code in the project: `build/oet213h-*-platform/output/build/oet-s543-media-*/kernel/osal/hi3516cv500/mmz/mmz_userdev.c:760-849`. |
| S2 | Medium (needs root) | `sdk/drivers/hifb/hifb_main.c:10186-10229`, bug at **10227** | `hifb_write_proc` copies at most 32 bytes into `char tmp_buf[32]`, then runs `osal_memset(tmp_buf, 0, count)` with the **caller's** `count`. | A write of more than 32 bytes to the hifb proc entry (`/proc/umap/hifbN`, mode 0444, so only root can write it) zeroes the kernel stack past the buffer. The result is a crash, possibly worse. | Use `len`, not `count`. **The same line is in the project's hifb**: `.../oet-s543-media-*/kernel/hifb/hi3516cv500/hifb_main.c:9174`. This is worth a one-line L1 patch if that is the `hifb.ko` running on the board. |
| S3 | High (device safety, not malice) | `sdk/fastburn/fastburn.cpp:389-400`, `402-424` | The host tool pauses the boot ROM, uploads `fastboot.bin` and `u-boot.bin`, then sends `nand erase 0 0x100000; nand write 0x80000000 0 0x100000; reset`. | Writes flash. That breaks the project's "never write flash" rule and is wrong for an eMMC board. It can brick. | Never run it. If any of it is reused, keep only the RAM upload. |
| S4 | Medium (device safety) | `sdk/drivers/sys_config/sys_config.c:770-779` (`ampunmute`), `649-684` (`pinmux`), `820-873` (init), default `sensors=imx327` at `:32` | Loading the module unconditionally rewrites pinmux to HiSilicon demo-board values (I2C0/1, MIPI RX, HDMI). It also sets GPIO bank at `0x120DA000` (GPIO10) to **all 8 pins output, all high**. | On the OET-213H this can drive lights, IR, panel or other lines that the demo-board layout does not match. | Do not load it. Pinmux belongs in this repository's DTS or init. |
| S5 | Medium (needs root) | `sdk/drivers/hi3516cv500_sys/hi3516cv500_sys.S:10735-10760` (`SysMmap`), check in `sdk/drivers/hi_osal/mmz/media-mem.c:992-1009` | `/dev/sys` `mmap` accepts any physical range that lies inside an MMZ zone (or a `map_mmz` zone), whoever owns it. | Any root process can read or write all media buffers (camera frames, framebuffer). This is by design, but it means the media stack has no isolation. | Accept it with root-only nodes. Do not run L3 apps with access to `/dev/sys` or `/dev/mmz_userdev`. Keep that inside oetd. |
| S6 | Low | `sdk/drivers/hi_osal/osal_device.c:207-290` (and compat `314-400`) | The generic ioctl dispatcher allocates and copies `_IOC_SIZE(cmd)` bytes, so the size comes from userspace. Each driver must then switch on the full `cmd` and not just on `_IOC_NR`. The ISP driver checks the pipe index in 141 handlers (out of about 149 `case`s), spot-checked; `ISP_DEV_SET_FD` (`isp.c:6012`) stores an unchecked pipe and relies on those later checks. | If a single handler matches only on the number, it under-reads or over-reads `kbuf`. Needs root (open check at line 87). | When porting a driver, audit its switch statements. |
| S7 | Low | `sdk/drivers/hi_osal/mmz/mmz-userdev.c:695` | The dirty-area check `dirty_phys_start + dirty_size > mmb end` can wrap on 32-bit. | A cache flush over a wild range ends in an oops. Root only. | Check for overflow. |
| S8 | Low | `sdk/drivers/hifb/hifb_dmabuf.c:146-173` | The dma-buf `mmap` ignores `vm_pgoff` and always maps from the base of the framebuffer. The dma-buf core bounds `pgoff + pages` to the buffer size, so nothing outside the buffer is reached. | Functional bug (an offset maps the wrong pages), not a memory-exposure bug. | Note only. |
| S9 | Low / Info | `sdk/libraries/aacenc/aacenc.c:55-84,105-106`, `aacdec/aacdec.c:46,86-87`, `dnvqe/hi_dnvqe_wrap.c:59,246-247`, the same in `upvqe/hi_upvqe_wrap.S:131` | `ChipIdMemMap` opens `/dev/mem` read-write and maps a page of SYS_CTRL to check the vendor ID (an anti-clone check). | It is not a backdoor. It forces `/dev/mem` to stay enabled and these libraries to run as root. | Avoid these libraries, or accept `/dev/mem`. |
| S10 | Info | `sdk/drivers/hi_osal/osal_device.c:859-864` | `osal_call_usermodehelper_force` is exported under `CONFIG_HISI_SNAPSHOT_BOOT`. Nothing in the tree calls it (C or `.S`). | None as found. | Keep `CONFIG_HISI_SNAPSHOT_BOOT` off. |
| S11 | Info | `sdk/drivers/hi_osal/mmz/media-mem.c:1111`, `osal_proc.c:123-125` | The proc entries are created with mode 0, so 0444. Any user can read `/proc/media-mem` and `/proc/umap/*`. | Leaks the physical memory layout and the media state to unprivileged users. | Restrict proc if L3 code runs without privileges. |
| S12 | Info | `sdk/drivers/hi_pwm/pwm.c:385`, `hi_piris/piris.c:426` | `0666` device nodes, but only in the `__HuaweiLite__` (LiteOS) branch. Linux uses a misc device with the default mode. | None on Linux. | Note only. |
| S13 | Low (build hygiene) | `CMake/KernelBuildTools.cmake:14-18,20,198,215-216` | Runs `uname -r` on the host. The default kernel dir is `/lib/module/...` (typo for `modules`). It builds `bash -c "mkdir -p ${...}"`/`ln -sf` from unquoted paths. | Shell injection only with hostile path names. There are no downloads or remote fetches anywhere in the CMake. | Do not use this build. The project has its own. |
| S14 | Info (ABI) | `CMake/ArmhfToolchain.cmake:8-10` | Defaults to `arm-linux-gnueabihf` (hard-float). | Wrong ABI for the board (soft-float calling convention). A functional problem, not a security one. | Note only. |
| S15 | Info | `sdk/fastburn/fastboot/Source/main.c:43` | The DDR init table writes `SEC_BYPASS = 0xa5` to DDRC `0x12061004`. | This is the standard HiSilicon value; DDR security regions are not used. | Note only. |
| L1 | **High (legal)** | whole tree; e.g. headers "Copyright (C) Hisilicon Technologies Co., Ltd. ... All rights reserved" (374 files), "Reverse Engineered by TekuConcept" (59 files), the 196 `.S` disassemblies | Proprietary vendor source, plus disassembly and decompilation of HiSilicon binaries. No `LICENSE` or `COPYING` at the root. Licence declarations conflict: `MODULE_LICENSE("GPL")` on HiSilicon "all rights reserved" files (e.g. `sys_config.c`). | Nothing grants a right to redistribute or reuse it. Mixing it into a public repository creates exposure. | Use it as **reference only**, under the repository's existing clean-room process (`docs/spec/cleanroom/`, the `cleanroom-impl` agent). Copy no code. |
| L2 | Medium (legal) | `sdk/libraries/aacenc/*`, `aacdec/*` (FDK headers, line 1-30) | Fraunhofer FDK AAC licence. AAC patents are licensed through Via Licensing. | Restricts redistribution and needs a patent licence for products. | Avoid it. Opus or PCM need no licence. |
| L3 | Info (legal) | `sdk/libraries/securec/*.c:1-12` | Huawei securec under Mulan PSL v1. | Permissive, but needs attribution. | Fine if reused with its notice. |

## Notable benign items

- **IP-like literals** are all version strings (`2.0.1.0`, `3.0.7.34`, `1.1.1.0`...), found in the
  `.S` files and in `aacenc.c`/`mpi_sys.c`.
- **Domains** come only from licence and author lines: `coscl.org.cn` (Mulan), `vialicensing.com`
  (AAC), `gnu.org`, `bitgate.com` (`common/watchdog.h:5`), `nvidia.com`/`gmail.com` (U-Boot headers
  under `fastburn/fastboot/Include/`). No URL is ever used at runtime.
- **The "base64" hits** are chip-name lists in comments (`Hi3516CV500/Hi3516DV300/...`) and a
  repeated-letter table in `sns_imx327/imx327_cmos.S:8349`.
- **Hex-heavy files**: `sns_gc2053/isp_calibration.c` (18k literals, ISP tuning tables),
  `bootrom/bootrom.cpp` (register and ROM reconstruction), `fastboot/Source/main.c` (DDR/PLL
  register table with named registers). None are encoded payloads.
- **`dlopen`** in `upvqe/hi_audio_dl_work.S:12` loads `libhive_{AEC,ANR,AGC,EQ}.so` by bare name.
  This is the standard vendor plug-in loading, found through the normal library search path.
- **`fopen`** in `mpi_ai.S:2402-2438` is the AI "save audio to file" debug feature, with the path
  chosen by the caller. Most of the 591 `fwrite` calls are `fprintf(stderr, ...)` logging.
- **`hi_cipher`** (user API only, the kernel driver is absent): no hard-coded key, IV or seed. The key
  struct is zeroized after the ioctl (`sys_cipher.c:146-153`). The RNG is the hardware TRNG through an
  ioctl (`mpi_cipher.c:788-796`). Key and IV debug prints compile to nothing
  (`user_osal_lib.h:117`). Minor gap: a failed first `memcpy_s` (`sys_cipher.c:109-113`) returns
  without zeroizing.
- **`hi_mipi_tx`** `SET_CMD`/`GET_CMD` limit the user length to 200 bytes before `kmalloc` and copy
  (`mipi_tx_hal.c:818-829`, `986-1015`). `mipi_rx` checks `devno`. The ISP pro-NR/SHP parameter counts
  are bounded (`isp.c:3433-3448`).
- **`bootrom/bootrom-re/bootloader.c`** is research into the mask ROM: the secure fast boot path
  (`:645`, `:810`), an OTP key load (`:599-601`, the `0x1ACCE551` start magic), SHA-256 and RSA
  registers. It contains no key material. Nothing in the tree attacks secure boot, as far as was read.

## Not covered

- The 1.1 M lines of `.S` disassembly were only grepped: for syscall instructions, risky kernel and
  libc symbols, and strings. They were not audited function by function. Memory-safety bugs in the
  closed VI/VPSS/VENC/TDE/VO/AIO/ISP-3A binaries are therefore **unknown**, and they apply equally to
  the vendor modules the board runs today.
- The decompiled `libraries/mpi/*.c` and the incomplete driver C (`hi3516cv500_{sys,vpss,vi,tde,ao,ai,
  aio,vo,base}`) were only spot-checked. This code is untested reconstruction and may be wrong in ways
  that are hard to see.
- ISP ioctl handlers: the pipe-index checks were counted, not every handler.
- No dynamic testing and no build. No comparison against an official HiSilicon SDK release beyond the
  two cross-checks with this project's `oet-s543-media` sources noted in S1 and S2.
- The legal assessment is an engineer's flag, not legal advice.

## Board check (2026-10-25, our RAM image, boot after the cold-boot run)

```text
crw-rw----    1 root     root       10,  59 /dev/mmz_userdev
crw-rw----    1 root     root      218,   8 /dev/sys
crw-rw----    1 root     root      218,   9 /dev/vb
crw-rw----    1 root     root      218,  20 /dev/isp_dev
crw-rw----    1 root     root      218,  63 /dev/vi
crw-rw----    1 root     root      218,  10 /dev/vpss
crw-------    1 root     root        1,   1 /dev/mem
-r--r--r--    1 root     root             0 /proc/media-mem
```

- S1/S5 need root, and today everything on the image runs as root (oetd, the console shell), so they open no new privilege boundary yet. They matter as
  soon as an L3 app runs as a non-root user: keep these nodes root-only (group root, 0660 as now) and do not add app users to group root.
- `/proc/media-mem` is world-readable (the physical memory layout leak noted as Info).
- S2 is fixed in our media sources (br-ext-oet213h/package/oet-s543-media/0001-hifb-clamp-proc-write-memset.patch); `hifb.ko` is not loaded on the board.
