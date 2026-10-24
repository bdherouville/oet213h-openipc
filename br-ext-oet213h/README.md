# OET213H CV500 platform

The hardware is verified **Hi3516CV500**, with a 600×1024 portrait LVDS panel,
ARGB1555 framebuffer on `/dev/fb1`, GT911 touch and an SC2310 camera. Older
DV300-era bring-up files are kept in `attic/` for reference; no build reads them.

The application-neutral S543 profile and verified imports are maintained here.
Build and SDK entrypoints are documented in
[the platform guide](../contrib/oet213h/README.md). They use the recovered,
hardware-tested platform inputs without Photobooth UI, web, storage or startup
policy. Source, imported proprietary dependencies and hardware qualification
are separate acceptance claims.

Photobooth belongs in `../oet213h-photobooth`; Doorbell belongs in
`../oet213h-doorbell`. Applications consume the versioned platform SDK rather
than each other's source or historical image builders. Neither application
should replace kernel/DTB, drivers or media ownership as an incidental UI change.

This local board integration is not a prepared upstream firmware PR. The
upstream repository's rules still route kernel fixes and retail-device profiles
to their owning projects. No deployment, eMMC or U-Boot writes are part of
source import, SDK preparation or offline builds.
