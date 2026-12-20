# Galaxy S22 Exynos 2200 (SM-S901B / r0s)

This experimental host profile is for the Exynos SM-S901B only. OneiOS's phone model data identifies the device as `r0s` with SoC `s5e9925`. Snapdragon S22 variants use different identities and are not matched.

## Current integration

- Uses the existing iOS 27 image staging profiles (for example `profiles/ios-27.2.1-iPhone18,2.toml`). Those describe supported Apple guest firmware and are not Samsung host profiles.
- Selects hosted XNU, which has broader non-Qualcomm host coverage than the native iKernel graphics path in this tree.
- Defaults to the existing 1080×2340@120 display fallback and 2D rendering. Xclipse 920 acceleration is not established by the A55/A56 renderer work: driver identity, Vulkan extensions, dma-buf import behavior and the OneiOS Metal plug-in must be checked on the actual S22 firmware.
- Leaves takeover disabled. Hosted XNU keeps Android running, but safe return and peripheral operation still need device testing.

## Probe before enabling hardware paths

Run the read-only identity probe as root beside Android:

```sh
su -c 'sh /data/local/tmp/oneios/scripts/port/verify-host.sh'
```

Capture and attach these outputs to the port record before changing GPU or bridge defaults:

```sh
getprop ro.product.model; getprop ro.product.device; getprop ro.soc.model; getprop ro.board.platform
cat /proc/version
cat /proc/cpuinfo
ls -l /dev/dri /dev/input
for f in /sys/class/drm/*/modes /sys/class/drm/renderD*/device/uevent; do [ ! -r "$f" ] || { echo "--- $f"; cat "$f"; }; done
dmesg | grep -iE 'xclipse|amdgpu|sgpu|drm|panel|touch|thermal|battery'
```

Enumerate input names with `getevent -lp` and brightness, battery, thermal, sensor, audio, Wi-Fi and Bluetooth services using read-only inspection. Do not copy A55/A56 sysfs names or enable amdgpu acceleration until confirmed on this model. Record Android and OneOS runtime logs for initialization, XNU startup, display/input, and return-to-Android checks. No device logs or boot result are currently available in this repository.
