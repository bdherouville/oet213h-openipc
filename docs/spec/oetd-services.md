# oetd services

Layer L2. Status: **spec + implemented, verified on the board**, 2026-10-26 (§4).

Services are generic **client** programs any app can use (go2rtc, a SIP user agent, a Home Assistant
client). The device never runs the server side: a service calls its peer at its IP. This page covers
what the platform gives them:

1. a place for their binaries outside the 16 MB RAM image ([#3](https://github.com/bdherouville/oet213h-openipc/issues/3));
2. a PCM audio stream ([#1](https://github.com/bdherouville/oet213h-openipc/issues/1));
3. an H.264 stream from the hardware encoder ([#2](https://github.com/bdherouville/oet213h-openipc/issues/2)).

Every request is socket-only (`/run/oetd.sock`, root). The editor's CGI allow-list does not pass them.

## 1. Service binaries on oet-data (#3)

The RAM image is 13.9 MB of U-Boot's 16 MiB `CONFIG_SYS_BOOTM_LEN`; a go2rtc ARMv7 release is about
5 MB (v1.9.15: 5,092,480 B). Binaries live on oet-data instead:

| File | Content | Mode |
| --- | --- | --- |
| `oetd/services/<name>/<name>` | the binary | 0755 |
| `oetd/services/<name>/sha256` | the sha256 checked at install | 0644 |
| `oetd/services/<name>/args` | present = enabled; one argv entry per line | 0644 |

- `<name>` is `[a-z0-9_-]{1,32}`.
- `oetd/services/` has its own cap, **64 MiB**. The rest of `oetd/` keeps its 8 MiB.
- Writes go through `data::with_rw`, like every oetd write. oet-data is mounted `ro` but not `noexec`,
  so the binaries run from there.
- oetd starts every enabled service at boot, after the backends. A service that exits is restarted
  5 s later. Its cwd is `/tmp`. Its stdout and stderr go to the console, next to oetd's lines.
- When oetd stops (SIGTERM), it sends SIGTERM to every service.
- The console shows `OETD service <name> started pid N` and `OETD service <name> exited rc=N`.

| Request | Reply / effect |
| --- | --- |
| `service list` | `{"ok":true,"services":[{"name":…,"bytes":…,"sha256":…,"args":[…] or null,"pid":N or null}]}` |
| `service install <name> <staged file> <sha256>` | checks the file's sha256 (`sha256sum`), then copies it to `services/<name>/<name>`. A running instance is killed and restarts on the new binary |
| `service enable <name> [<args>]` | `<args>` is escaped like `ui` text (`\n` between entries). Saves `args`, then (re)starts the service |
| `service disable <name>` | removes `args` and stops the service |
| `service remove <name>` | deletes `services/<name>/` and stops the service |

A binary reaches the device staged in `/tmp`, which is noexec but readable:

```sh
tools/oet push go2rtc_linux_arm /tmp/go2rtc
echo "service install go2rtc /tmp/go2rtc <sha256>" | nc -U /run/oetd.sock
```

## 2. PCM audio stream (#1)

There is no ALSA on the device (no `/dev/snd`, no libasound). Audio exists only through the vendor MPP
(AI/AO/acodec), which oetd owns. oetd exposes it as raw PCM on a socket connection instead.

`stream pcm play|record|duplex <rate>`, with `<rate>` 8000, 16000 or 48000:

- On success oetd replies `{"ok":true}`. From then on the connection carries **S16LE mono** at
  `<rate>`, in 20 ms frames (`rate / 50` samples).
  - `play`: the client's bytes go to the speaker. At the end of the input, oetd drains the queue
    (≤ 2 s) and closes. A last partial frame is padded with silence.
  - `record`: the mic's samples go to the client until it closes. The first 300 ms after the ADC
    starts are dropped (start-up transient, as for the mic meter).
  - `duplex`: both, on the same connection. It ends when either side stops. This is the mode for a
    SIP client.
- The speaker volume is the `speaker` setting (`set speaker volume <db>`); the mic gain is the `mic`
  setting (`set mic gain <db>`). Both apply when the stream opens.
- The amplifier (GPIO50) is on while a `play` or `duplex` stream runs, and the `speaker` value shows
  `"amp":true`.
- One stream at a time. It holds MPP for its whole duration: the mic meter, speaker tones and a
  camera `stream on|off` wait until it ends.
- Errors before the stream starts come back as `{"ok":false,"error":…}`, for example
  `audio open failed`.

## 3. H.264 stream (#2)

`stream h264 [kbps]`, with `kbps` 256..8192, 2048 by default:

- oetd binds VPSS group 0 chn 0 (1920×1080, already enabled for the screen band) to VENC chn 0.
  The encoder settings are the board-proven ones of
  `br-ext-oet213h/imported/reference/package/oet-hwd/venc_native_capture.h`: H.264 baseline, CBR,
  25 fps, GOP 25 (one IDR a second).
- On success oetd replies `{"ok":true}`, then writes the **Annex B elementary stream**, one encoded
  frame at a time, until the client closes. The first frame is an IDR with SPS and PPS.
- The picture is the sensor's **landscape** 1920×1080 frame. The screen rotates it; the stream does not.
- One client at a time: a second one gets `h264: another client has the stream`. go2rtc fans the
  stream out to several viewers.
- The camera must be streaming (`set camera on`): otherwise `h264: the camera is off`.
  `set camera off` ends the H.264 stream first, then stops VPSS.

## 3b. JPEG still (#4)

`stream jpeg [quality]`, with `quality` 1..99, 90 by default:

- One frame of VPSS group 0 chn 0 (the full 1920×1080 landscape frame, as `stream h264`) goes to a
  VENC JPEG channel (chn 1, created and destroyed per picture; needs the `open_jpege` module, which
  `oet-start` loads after the media stack). Works while `stream h264` runs.
- On success oetd replies `{"ok":true}`, writes the JPEG (baseline, JFIF) and closes the connection.
  Errors: `jpeg: the camera is off`, `jpeg: encode failed` (the MPI rc is on the console).
- Not rotated: the app rotates for portrait (the screen shows the frame rotated 90° counter-clockwise).
- Without `open_jpege`, `VENC_CreateChn(PT_JPEG)` oopses the kernel in `venc_check_mpf`, killing the
  caller's thread while it holds the encoder lock (seen 2026-10-28). The JPEG buffer must be
  1920×1088 (jpege: "buffer[2073600] not enough!at least 2088960").

```sh
oetd stream jpeg 90 > shot.jpg
```

## Client: `oetd stream`

`oetd stream <request>` sends `stream <request>`, drops the `{"ok":true}` line, then copies the socket to
stdout and, for `pcm` only, stdin to the socket (other streams never read it, and unread bytes reset the
connection when oetd closes). A refusal goes to stderr, with exit code 1. It is the form for
pipes and `exec:` sources:

```sh
oetd stream pcm play 16000 < clip.s16le
oetd stream pcm record 8000 > call.s16le
oetd stream h264 > cam.h264
```

go2rtc takes the H.264 stream through an exec source; go2rtc detects raw Annex B H.264 on stdout:

```yaml
streams:
  cam: exec:/usr/sbin/oetd stream h264#killsignal=15
```

## 4. Evidence

2026-10-26, RAM image `oet213h-1793018066-ram`, this oetd started over SSH from `/run/oetd-new` in place
of the image's (SIGTERM, then start). Camera at 30.4 fps.

H.264 (5 s, `timeout 5 oetd stream h264 > /run/t.h264`, then `ffprobe` on the host):

```text
-rw-------    1 root     root       1552378 Oct 26 12:45 /run/t.h264
00000000  00 00 00 01 67 42 00 2a  96 35 40 f0 04 4f cb 37  |....gB.*.5@..O.7|
00000010  01 01 01 02 00 00 00 01  68 ce 31 b2 00 00 00 01  |........h.1.....|
00000020  06 e5 01 0d 80 00 00 00  01 65 b8 00 00 0f 16 e0  |.........e......|
stream|codec_name=h264|profile=Baseline|width=1920|height=1080|nb_read_frames=149
```

149 frames in 5 s: the sensor runs at 30 fps, not the reference's 25. The encoder is set to 30 since.

PCM at 16 kHz (`record` 3 s, `play` a 2 s 1 kHz tone, `duplex` with the same tone sent in):

```text
rec_rc=143 bytes=83840                 # timeout ends it; 2.62 s after the open and the 300 ms settle
play_rc=0 secs=3                       # 2 s of tone + open + drain
dup_rc=0 bytes=46720
rec 2.62 s -71 -76 -76 -75 -76 -78 ... # dBFS per 100 ms: the quiet room
dup 1.46 s -66 -50 -50 -50 -50 -50 ... # the speaker's tone heard by the mic
dup peak Hz 1000
```

A 19.4 s `stream pcm record 16000` while a video played next to the device (about -61 dBFS) was
transcribed on the host by Whisper large-v3-turbo, word for word: « Pourquoi, alors qu'un climat stable
était installé, est-ce que la température moyenne de l'atmosphère augmente ? … »

Service (go2rtc v1.9.15 `go2rtc_linux_arm`, 5,092,480 B, staged with `tools/oet push`):

```text
{"ok":false,"error":"/tmp/go2rtc: sha256 is cbffe4075a004e2015fd9d7e324800ab7968b52f49e9ce803361879d5e246028"}   # wrong hash given
{"ok":true}                                                                                                     # right hash
-rwxr-xr-x    1 root     root       5092480 Oct 26 12:47 go2rtc
/dev/mmcblk0p1 /run/data ext4 ro,relatime,data=ordered 0 0
OETD service go2rtc started pid 8027
12:47:05.487 INF go2rtc platform=linux/arm revision=7c05066 version=1.9.15
12:47:05.494 INF [rtsp] listen addr=:8554
```

Two RTSP clients at once from the host (`ffmpeg -rtsp_transport tcp -i rtsp://<board>:8554/cam -c copy`),
with the exec source `exec:/run/oetd-new stream h264#killsignal=15`:

```text
stream|codec_name=h264|width=1920|height=1080|nb_read_frames=241   format|duration=8.001889
stream|codec_name=h264|width=1920|height=1080|nb_read_frames=180   format|duration=6.003300
```

go2rtc closed the `oetd stream h264` source after the last viewer left. `service disable go2rtc` stopped
it (`args: null, pid: null`). SIGTERM to oetd during a `stream pcm record`: oetd exited after 2 s, the
camera stopped cleanly, and the board stayed up.

2026-10-28, `stream jpeg` (#4) on build `5b4ecc6cc2dd` installed on the eMMC, after a fresh boot
(`up 0 min`), `open_jpege` loaded by `oet-start`:

```text
$ oetd stream jpeg 90 | wc -c
992021
$ oetd stream jpeg 90 | head -c 3 | hexdump -C
00000000  ff d8 ff
```
Host: `file` → `JPEG image data, JFIF standard 1.01, baseline, precision 8, 1920x1080, components 3`.
From `/run` the same day, q50 gave 372,890 B, and `stream jpeg 80` gave 669,231 B while `stream h264` ran
(1,546,050 B in 6 s), no oops.

