# Galaxy S22 Exynos 2200 (SM-S901B / r0s)

This experimental host profile is for the Exynos SM-S901B only. OneiOS's phone model data identifies the device as `r0s` with SoC `s5e9925`. Snapdragon S22 variants use different identities and are not matched.

## Current integration

- Uses the existing iOS 27 image staging profiles (for example `profiles/ios-27.2.1-iPhone18,2.toml`). Those describe supported Apple guest firmware and are not Samsung host profiles.
- Selects hosted XNU, which has broader non-Qualcomm host coverage than the native iKernel graphics path in this tree.
- Defaults to the existing 1080×2340@120 display fallback and 2D rendering. Xclipse 920 acceleration is not established by the A55/A56 renderer work: driver identity, Vulkan extensions, dma-buf import behavior and the OneiOS Metal plug-in must be checked on the actual S22 firmware.
- Leaves takeover disabled. Hosted XNU keeps Android running, but safe return and peripheral operation still need device testing.

## Probe before enabling hardware paths

The app's existing **Device Report** screen reads model, codename, SoC, Android/One UI, storage, display, and root-manager facts. Its separate root check is user-confirmed. For GPU and kernel interface facts, run the focused read-only shell report as root beside Android:

```sh
su -c 'sh /data/local/tmp/oneios/scripts/port/diagnose-exynos2200.sh'
```

The report queries properties, memory, DRM node identity/modes, dma-buf/heap availability, optional `vulkaninfo --summary`, and Android display state. It does not stage firmware or start a guest. `vulkaninfo` is only run when already installed; a missing tool means Vulkan capability is unknown. Captured values must come from an SM-S901B device; the profile table alone is not device evidence.

For a quick identity-only check:

```sh
su -c 'sh /data/local/tmp/oneios/scripts/port/verify-host.sh'
```

ADB collection without opening a guest:

```sh
adb shell su -c 'sh /data/local/tmp/oneios/scripts/port/diagnose-exynos2200.sh' > s22-exynos-diagnostic.txt
adb shell dumpsys package com.fahadali.oneos | grep -E 'versionCode=|versionName=|firstInstallTime|lastUpdateTime'
adb shell pm path com.fahadali.oneos
adb shell pm path com.fahadali.oneos | sed 's/^package://' | head -n 1 | xargs -r adb pull
apksigner verify --print-certs base.apk
adb logcat -d -v threadtime -s OneOS OneiOS xnuhost
adb shell su -c 'dmesg' > s22-kernel.txt
```

The APK uses application ID `com.fahadali.oneos`; an update over an existing installation also requires the same signing certificate. Compare the installed APK fingerprint with the CI artifact's `apksigner` output before installing. Package ID and a higher version code alone do not prove upgrade compatibility.

The last two commands only collect logs. Avoid `oneios_switch.sh`, firmware staging commands, `xnuhost` session start, or any `--takeover` invocation during this validation.

Enumerate input names with `getevent -lp` and brightness, battery, thermal, sensor, audio, Wi-Fi and Bluetooth services using read-only inspection. Do not copy A55/A56 sysfs names or enable amdgpu acceleration until confirmed on this model. Record Android and OneOS runtime logs for initialization, XNU startup, display/input, and return-to-Android checks. No device logs or boot result are currently available in this repository.
