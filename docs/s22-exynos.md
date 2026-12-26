# Galaxy S22 Exynos 2200 (SM-S901B / r0s)

This experimental host profile is for the Exynos SM-S901B only. OneiOS's phone model data identifies the device as `r0s` with SoC `s5e9925`. Snapdragon S22 variants use different identities and are not matched.


## Official GZD7 Samsung source audit (2026-12-22)

The exact Samsung Android 16 base and `S901BXXSNGZD7` delta archives have now been supplied and inspected. Samsung's delta instructions specify applying the GZD7 kernel archive over the UIGYI7 base. Its 12 replacement files do not touch SGPU, DRM, or DMA-BUF heap paths. The resulting official source confirms that the Samsung system heap's dma-buf ops provide `.get_flags`, while the SGPU PRIME importer calls `dma_buf->ops->get_flags()` without a NULL or return-value check. The S5E9925 defconfig selects `CONFIG_DRM_SGPU=m` and `CONFIG_DMABUF_HEAPS_SAMSUNG_SYSTEM=y`, with the generic system heap disabled. This makes the intended Samsung system-heap → SGPU source pairing callback-compatible, but does not prove the installed `sgpu.ko` binary's provenance or make arbitrary DMA-BUF exporters safe.

This also clarifies the implementation boundary: OneiOS must use and validate the phone's existing Samsung SGPU kernel module. The project work is the userspace DRM/AMDGPU UAPI client and its guest-facing renderer integration, not replacing Samsung's kernel driver. The official SGPU source identifies its DRM_IOCTL_VERSION name as `amdgpu`; the observed sysfs platform binding `DRIVER=sgpu` is a different field. The renderer checks the DRM name, and the S22 separately requires an installed-stack compatibility gate. Its AMDGPU ioctl, device-info, ring, VM/BO, synchronization, and submission assumptions still require further S22-specific validation. Keep `gpu=2d`, `takeover=false`, and the fail-closed import probe. No phone operation, PRIME import, or GPU submission was performed.

See [the official OSRC source audit](s22-gzd7-official-osrc-source-audit.md) for archive/source SHA-256 values, exact callback evidence, config details, and staged engineering gates. This section supersedes the earlier statements in this document that the official OSRC archives were unavailable; the installed module binary remains unverified.

## Current integration

- Uses the existing iOS 27 image staging profiles (for example `profiles/ios-27.2.1-iPhone18,2.toml`). Those describe supported Apple guest firmware and are not Samsung host profiles.
- Owner-provided rooted-device observations confirm SM-S901B / `r0s` / `s5e9925`, AMD Xclipse 920, SGPU `MarinerKMD_LSEV13` at `/sys/devices/platform/16e00000.sgpu`, `/dev/dri/renderD128` and `/dev/dri/renderD129`, `exynos-drm`, `/dev/dma_heap/system`, no `/dev/udmabuf`, and KernelSU root (`uid=0`). Vulkan extensions/features and memory imports were not measured.
- Defaults to hosted XNU, `gpu=2d`, and `session-mode=hosted` with `takeover=false`. The panel fallback is 1080×2340 at 120 Hz.
- Does not set `ram-heap=1` in the session profile. It changes guest RAM allocation even in a 2D session, and no S22 guest-memory run has validated its cost or limit. The setting is required by the existing SGPU renderer path on the A55, whose PRIME import faults on udmabuf. That A55-specific fault is not proof of the S22 KMD behavior.

## Split DRM nodes

The SM-S901B device report identifies `card0` as the Xclipse GPU (`16e00000.sgpu`) and `card1` as the
`exynos-drm` display controller. `card1-DSI-1` reports `connected`, with a 1080×2340 panel rated up to
120 Hz. `card1-DP-1` reports `unknown`.

The Samsung direct KMS path previously opened `card0`, producing `display: no connected KMS connector` during
the reported takeover. The S22 Exynos profile now shares the existing connected-panel discovery with Treble.
Both direct KMS and the read-only panel-mode fallback use this selection. The fixture covers the reported split
and checks that an external connector cannot win selection. KMS master acquisition and modesetting on the S22
remain unverified on hardware.

For a read-only DRM probe beside One UI, pass `/dev/dri/card1` to an already installed `displayctl drm`. In an
authorized future takeover, the expected startup lines are `display: KMS sysfs card1-DSI-1 connected` and
`display: selected KMS card /dev/dri/card1`. The subsequent `display: KMS 1080x2340@...` mode line verifies
modesetting. Resource counts and connector status help identify a failure between those points.

### GPU-host to physical-panel presentation

Guest GPU command-buffer “present” counters and physical KMS presentation are different stages. The normal host
display path is: virtio-gpu guest surface → `frame_shown_check` (guest-readiness/content observation) → `drm_post`
mailbox → `xh-drm-copy` copies guest pixels into an XRGB8888 DRM dumb framebuffer → `Chain::queue_ready` →
`xh-drm-flip` submits an atomic plane `FB_ID` update (or a guarded legacy fallback) → sync-file fence or
`DRM_EVENT_FLIP_COMPLETE` retires the framebuffer. Successful guest GPU presents do not establish that the final
KMS step ran or that the panel scanned out those pixels.

The reported `36,899 attempted / 36,897 successful` guest presents and `1 queued / 0 committed / 0 completed` KMS
frame therefore locate the observed stall after host-frame queueing and before a successful KMS ioctl return. Those
counters cannot distinguish a flip worker that did not wake from an atomic ioctl blocked in the kernel; there was no
per-submit trace in that runtime log. The code had one concrete silent failure mode: if `eventfd()` for the idle
flip-worker wake source failed, the DRM backend still initialized with no wake fd, allowing a frame to remain queued
forever. DRM startup now fails closed if that eventfd cannot be created. First-submit and first-completion lines plus
the existing counters, connector/CRTC/plane route, and framebuffer format/pitch diagnostics make the next authorized
device run distinguish worker wake, ioctl acceptance/failure, and completion behavior. This is a credible software
failure mode addressed in userspace, not proof it caused the earlier session; a driver-side atomic ioctl hang remains
unresolved until those traces or kernel evidence are available.

The kernel already reports `card1-DSI-1` connected/enabled and 1080×2340 panel modes, so the prior `card0` selection
bug is corrected in source. Exact connector/CRTC/plane IDs, KMS format support, atomic property behavior, completion
fence semantics, and real panel scanout are not present in the current repository evidence. The driver discovers
the CRTC through the connector encoder and chooses a compatible primary plane by `possible_crtcs`/`type`; it does not
hardcode IDs. The Qualcomm/Snapdragon optimizations in this shared implementation (SDE split SSPPs, `output_fence`,
`RETIRE_FENCE`, and `frame_trigger_mode`) are property-gated. The exact Exynos DRM property names and completion-fence
semantics have not been captured, so the existing generic property-name selection still needs hardware evidence; no
Exynos-specific register or KMS mode workaround is justified by available source.

Guest `session/ready` currently means that OneiOS observed a guest-owned frame with content (or the configured
black-frame timeout); it is deliberately not a kernel-process-alive signal. That observation occurs before the
physical KMS completion. The previous session’s missing readiness signal means the ready rule did not see its
qualifying guest frame; successful Metal/GPU present counts alone do not satisfy it. The new KMS diagnostics are
intended to correlate guest-frame readiness and actual physical presentation without changing the existing boot or
One UI recovery policy.

## Radeon/AMDGPU compatibility findings

The existing Radeon path is `runtime/xnuhost/src/gpu3d_amdgpu.rs`: raw DRM/amdgpu ioctls, PRIME import of guest RAM dma-bufs, GEM VA mapping, BO lists, command submission/fences, and the `OneiOSRadeonMetal` guest plug-in. Its guest Radeon Mesa stack emits native AMDGPU commands over vdrm. On supported hosts, `gpu=auto` can select this path when a matching GPU plug-in is present and the start-time self-test passes. On the S22, `gpu=auto` uses the 2D memory and device layout, and an explicit `gpu=3d` request is refused before RAM setup.

The path has two RAM export modes:

- Default `ram-heap=0`: guest RAM is a sealed memfd exported through `/dev/udmabuf`. This device reports no `/dev/udmabuf`, so this mode cannot construct the renderer's guest-memory dma-bufs.
- `ram-heap=1`: guest RAM comes from `/dev/dma_heap/system` in 4 MiB dma-buf chunks; imports map runs within each chunk. The A55's observed fault came from an udmabuf exporter without `get_flags`. For the reported S22 GZD7 firmware, a public Image-derived config selects the Samsung system heap and disables the generic heap; the community source candidate's Samsung heap ops do provide `get_flags`. This makes the candidate exporter/importer pair callback-compatible, but does not prove that the installed GZD7 SGPU module has matching code. See [the GZD7 audit](s22-gzd7-sgpu-audit.md).

The A55 result does not establish Xclipse 920 support. The S22 query report now records family `144` (Vangogh Lite), GFX `10.0`, CU `6`, and the S22's VA ranges for device ID `0x73a0`; this is distinct from the A56 Xclipse 540 family `147`. The current Radeon Metal build scripts hard-code the bundle target `iPhone10,3 20F66` and require iOS 16.5 stubs; they do not produce the iOS 27 S22 image's `iPhone18,2 24B156` bundle. This is an exact packaging/guest-userland blocker even if SGPU UAPI and heap import pass. A self-test pass would establish basic SGPU UAPI/heap submission only, not Vulkan capability, Metal rendering, or UI correctness.

The non-guest self-test exists as `gpuctl amdgpu NODE --heap`. It allocates temporary DMA-heap buffers, imports them, creates a DRM context/BO mappings, submits a short GFX NOP and waits up to two seconds, then tears the objects down. It does not start iOS or edit persistent Android settings, but it does submit work to the kernel GPU driver and could expose a KMD fault. Given the A55's observed SGPU import panic and the untested S22 KMD, it is not considered safe to run on the S22 until the S22 SGPU import implementation is checked. Do not invoke it yet on this device. A Vulkan info query, if available, is a separate capability query and does not prove that the renderer's dma-buf path works.

### Allocation and import check (no GPU submission)

The focused `gpuctl import-only NODE` command currently fails closed before opening a device or allocating memory. Do not stage or run an older runtime build that still performs the import: the import itself can panic the kernel.

The official source audit establishes callback compatibility for Samsung's configured system heap. Installed SGPU module and exporter correspondence are still open. See [the GZD7 audit](s22-gzd7-sgpu-audit.md).

### Query-only diagnostic beside One UI

Use the Android ARM64 `gpuctl` from the Exynos CI artifact. Copy just this standalone binary to a new directory outside the OneiOS installation, run it as root beside One UI, and save both reports. Run these commands from the directory containing the extracted `gpuctl`:

```sh
probe_dir=$(adb shell mktemp -d /data/local/tmp/oneios-sgpu-info.XXXXXX | tr -d '\r')
test -n "$probe_dir" &&
  adb push gpuctl "$probe_dir/gpuctl" &&
  adb shell chmod 0700 "$probe_dir/gpuctl"
adb shell "su -c '$probe_dir/gpuctl sgpu-info /dev/dri/renderD128'" > sgpu-renderD128.txt 2>&1
adb shell "su -c '$probe_dir/gpuctl sgpu-info /dev/dri/renderD129'" > sgpu-renderD129.txt 2>&1
```

The diagnostic checks SM-S901B / r0s with SoC `s5e9925` or platform `s5e9925` / `universal9925`, then resolves the opened descriptor through sysfs to the SGPU platform device. This distinguishes the rendering GPU from Exynos display DRM without assuming a render-node number. It reports the query-verified `universal9925` / DRM 3.40.0 / device `0x73a0` / family `144` / revision `0x600201` / external revision `0x80` / GFX 10.0 / VA and ring profile separately from the A56 Xclipse 540 family `147`. The VRAM/GTT sizes and usage queries are read-only and implemented, but their values are not in the supplied physical output. Successful queries establish only query compatibility. A PRIME capability bit says the DRM device advertises import/export support and gives no evidence about the system-heap callback. The query diagnostic uses no DMA-heap allocation, PRIME import, GEM mappings, contexts or submissions. The regular AMDGPU self-test and `import-only` remain blocked on the S22.

`gpuctl sgpu-provenance` is a separate read-only report for kernel release, loaded SGPU sysfs metadata/build-id, candidate module build-id/vermagic, and visible DMA-heap nodes. A candidate module file is not evidence for the loaded module unless its build-id matches. See [the query-stage compatibility report](s22-sgpu-compatibility-report.md). The installed module/config still must be matched to the audited GZD7 source before any import test is considered.

A later, separately authorized import test needs exact installed SGPU module and system-heap evidence and a reviewed provenance gate. Start with one 64 KiB system-heap buffer on the proven render node. Record kernel logs before and after the operation. Only after import passes, review heap mapping/cache synchronization and separately authorize submission and fence tests. A successful fence test should include positive sync-file status and a GPU-written marker or image verified by readback. A poll wakeup can also indicate a failed fence. Stop at the first discrepancy or kernel/GPU error.

A guest test then needs a 24B156 Radeon addon and validated SGPU backend. Check the guest capset, run a fenced offscreen workload with verified readback, then confirm hardware GPU activity and compare UI frame timing against the 2D baseline. Keep the known-good runtime, guest files and session configuration available for recovery before any separately authorized staging. See [GPU integration notes](gpu.md).

## Runtime preflight and init-only check

`oneios-tool phone runtime-preflight` is read-only. In the Android ARM64 binary it runs natively and does not invoke
ADB: it reads Android properties, checks root uid, checks runtime and image SHA-256 inventories, verifies every
manifest-listed iOS image/firmware component, and checks the effective S22 defaults plus staged config. It invokes only
`xnuhost --host-info`; it does not initialize XNU, launch a guest, or run `--init-only`. Desktop builds retain their
existing ADB-driven behavior. Only after it passes, the separate
`oneios-tool phone runtime-init-only` command repeats all checks and runs `xnuhost --init-only` under a 15 second
timeout with a two second kill grace. The runtime mode validates arguments/config and resolves runtime/image version
metadata, then exits before guest RAM allocation, display initialization, bridges, GPU setup, or `cpu::start`. Its
success means **runtime initialization only**; XNU has not started. SIGTERM from the timeout cancels this short
pre-session process.

This is the earliest safe runtime test in the current architecture. The first actual XNU instruction is entered by
`cpu::start` only after `Session::boot`, which follows display initialization and guest setup. There is no existing
kernel-only startup boundary before that, and moving `cpu::start` earlier would change setup ordering. A real XNU
initialization log therefore still requires a separately designed boot path that can avoid display takeover and all
experimental GPU work. Do not treat the init-only result as an XNU startup milestone.

Run the check directly on the phone as root after staging the runtime (this command does not stage firmware):

```powershell
adb shell su -c '/data/local/tmp/oneios/runtime/bin/oneios-tool phone runtime-preflight'
```

It prints each missing image component named by `image/manifest.json` and fails closed if identity, root, runtime
checksums, image checksums, required kernel files, `gpu=2d`, hosted-mode, or `takeover=false` cannot be confirmed. It
reads the files named by the checksum inventory, so checking a large staged image can take time. No firmware is fetched
or modified.

## Separate Android ARM64 binaries

The debug APK does not contain the native runtime executables. CI builds them for `aarch64-linux-android` and publishes
the `oneios-exynos2200-android-arm64-runtime` artifact with `xnuhost`, the Android `oneios-tool`, and `SHA256SUMS`.
Its generated `runtime.json` describes these two executables; the artifact has no other runtime support files, iOS image,
or firmware. The commands below stage only `xnuhost`, `oneios-tool`, `SHA256SUMS`, and `runtime.json`. For updates, they
save existing versions of those exact files under a unique backup directory first; no unrelated staged files are
removed. Keep the backup until the updated on-device checksum check passes.

PowerShell download and reversible staging (requires GitHub CLI and ADB; no host Rust/Cargo install is needed):

```powershell
$RunId = "<successful Actions run ID>"
$ArtifactDir = Join-Path $PWD "s22-runtime-binaries"
gh run download $RunId --name oneios-exynos2200-android-arm64-runtime --dir $ArtifactDir
if ($LASTEXITCODE -ne 0) { throw "Could not download the runtime artifact" }

foreach ($line in Get-Content (Join-Path $ArtifactDir "bin\SHA256SUMS")) {
    if ($line -notmatch '^([0-9a-f]{64})\s+(xnuhost|oneios-tool)$') { throw "Unexpected checksum entry: $line" }
    $expected = $Matches[1]
    $name = $Matches[2]
    $actual = (Get-FileHash (Join-Path (Join-Path $ArtifactDir "bin") $name) -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) { throw "Checksum mismatch for $name" }
}

$RemoteTemp = "/data/local/tmp/oneios-s22-runtime-$([guid]::NewGuid().ToString('N'))"
$RemoteBackup = "/data/local/tmp/oneios-s22-runtime-backup-$([guid]::NewGuid().ToString('N'))"
adb shell "mkdir -m 700 '$RemoteTemp'"
if ($LASTEXITCODE -ne 0) { throw "Could not create temporary ADB directory" }
adb push (Join-Path $ArtifactDir "bin\xnuhost") "$RemoteTemp/xnuhost"
if ($LASTEXITCODE -ne 0) { throw "Could not push xnuhost" }
adb push (Join-Path $ArtifactDir "bin\oneios-tool") "$RemoteTemp/oneios-tool"
if ($LASTEXITCODE -ne 0) { throw "Could not push oneios-tool" }
adb push (Join-Path $ArtifactDir "bin\SHA256SUMS") "$RemoteTemp/SHA256SUMS"
if ($LASTEXITCODE -ne 0) { throw "Could not push SHA256SUMS; remove only $RemoteTemp after checking it" }
adb push (Join-Path $ArtifactDir "runtime.json") "$RemoteTemp/runtime.json"
if ($LASTEXITCODE -ne 0) { throw "Could not push runtime.json; remove only $RemoteTemp after checking it" }

adb shell su -c "set -e; cd '$RemoteTemp'; sha256sum -c SHA256SUMS; mkdir -m 700 '$RemoteBackup'; if [ -e /data/local/tmp/oneios/runtime/bin/xnuhost ]; then cp /data/local/tmp/oneios/runtime/bin/xnuhost '$RemoteBackup/xnuhost'; touch '$RemoteBackup/had-xnuhost'; else touch '$RemoteBackup/absent-xnuhost'; fi; if [ -e /data/local/tmp/oneios/runtime/bin/oneios-tool ]; then cp /data/local/tmp/oneios/runtime/bin/oneios-tool '$RemoteBackup/oneios-tool'; touch '$RemoteBackup/had-oneios-tool'; else touch '$RemoteBackup/absent-oneios-tool'; fi; if [ -e /data/local/tmp/oneios/runtime/bin/SHA256SUMS ]; then cp /data/local/tmp/oneios/runtime/bin/SHA256SUMS '$RemoteBackup/SHA256SUMS'; touch '$RemoteBackup/had-SHA256SUMS'; else touch '$RemoteBackup/absent-SHA256SUMS'; fi; if [ -e /data/local/tmp/oneios/runtime/runtime.json ]; then cp /data/local/tmp/oneios/runtime/runtime.json '$RemoteBackup/runtime.json'; touch '$RemoteBackup/had-runtime.json'; else touch '$RemoteBackup/absent-runtime.json'; fi"
if ($LASTEXITCODE -ne 0) { throw "Backup failed before replacement; runtime files were not changed. Inspect only $RemoteBackup." }
adb shell su -c "set -e; mkdir -p /data/local/tmp/oneios/runtime/bin; cp '$RemoteTemp/xnuhost' /data/local/tmp/oneios/runtime/bin/xnuhost; cp '$RemoteTemp/oneios-tool' /data/local/tmp/oneios/runtime/bin/oneios-tool; cp '$RemoteTemp/SHA256SUMS' /data/local/tmp/oneios/runtime/bin/SHA256SUMS; cp '$RemoteTemp/runtime.json' /data/local/tmp/oneios/runtime/runtime.json; chmod 0755 /data/local/tmp/oneios/runtime/bin/xnuhost /data/local/tmp/oneios/runtime/bin/oneios-tool; chmod 0644 /data/local/tmp/oneios/runtime/bin/SHA256SUMS /data/local/tmp/oneios/runtime/runtime.json; cd /data/local/tmp/oneios/runtime/bin; sha256sum -c SHA256SUMS"
if ($LASTEXITCODE -ne 0) {
    adb shell su -c "if [ -e '$RemoteBackup/had-xnuhost' ]; then cp '$RemoteBackup/xnuhost' /data/local/tmp/oneios/runtime/bin/xnuhost; elif [ -e '$RemoteBackup/absent-xnuhost' ]; then rm -f /data/local/tmp/oneios/runtime/bin/xnuhost; fi; if [ -e '$RemoteBackup/had-oneios-tool' ]; then cp '$RemoteBackup/oneios-tool' /data/local/tmp/oneios/runtime/bin/oneios-tool; elif [ -e '$RemoteBackup/absent-oneios-tool' ]; then rm -f /data/local/tmp/oneios/runtime/bin/oneios-tool; fi; if [ -e '$RemoteBackup/had-SHA256SUMS' ]; then cp '$RemoteBackup/SHA256SUMS' /data/local/tmp/oneios/runtime/bin/SHA256SUMS; elif [ -e '$RemoteBackup/absent-SHA256SUMS' ]; then rm -f /data/local/tmp/oneios/runtime/bin/SHA256SUMS; fi; if [ -e '$RemoteBackup/had-runtime.json' ]; then cp '$RemoteBackup/runtime.json' /data/local/tmp/oneios/runtime/runtime.json; elif [ -e '$RemoteBackup/absent-runtime.json' ]; then rm -f /data/local/tmp/oneios/runtime/runtime.json; fi"
    throw "Checksum validation failed; only the four named files were rolled back from $RemoteBackup."
}
Write-Output "Previous versions of the four named files are backed up at $RemoteBackup"
adb shell su -c "rm -rf '$RemoteTemp'"

# First test: runs the staged ARM64 tool directly on Android; it does not start a guest.
adb shell su -c '/data/local/tmp/oneios/runtime/bin/oneios-tool phone runtime-preflight'
if ($LASTEXITCODE -ne 0) { throw "Runtime preflight failed. Read its checks; do not run init-only unless all pass." }
```

If the preflight reports missing image files, stop there. This binary-only artifact cannot satisfy the image checks,
and no firmware is downloaded or staged. If a complete, separately staged iOS image later makes every preflight check
pass, stop after this preflight in the current validation phase. To roll back a later runtime update, copy any prior
versions from the printed `$RemoteBackup` directory back to their matching paths. For files that did not exist before,
remove only the corresponding newly added file. Do not remove the whole `/data/local/tmp/oneios` tree.

## Probe before enabling hardware paths

The app's existing **Device Report** screen reads model, codename, SoC, Android/One UI, storage, display, and root-manager facts. Its separate root check is user-confirmed. For GPU and kernel interface facts, run the focused read-only shell report as root beside Android:

```sh
su -c 'sh /data/local/tmp/oneios/scripts/port/diagnose-exynos2200.sh'
```

The report queries properties, SGPU sysfs/module version attributes when exposed, DRM node identity/modes, dma-buf/heap availability, optional `vulkaninfo --summary`, and Android display state. It does not stage firmware or start a guest. `vulkaninfo` is only run when already installed; a missing tool means Vulkan capability is unknown. Captured values must come from an SM-S901B device; the profile table alone is not device evidence.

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

Enumerate input names with `getevent -lp` and brightness, battery, thermal, sensor, audio, Wi-Fi and Bluetooth services using read-only inspection. Do not copy A55/A56 sysfs names or enable amdgpu acceleration until confirmed on this model. Record Android and OneOS runtime logs for initialization, XNU startup, display/input, and return-to-Android checks. The reported failure returned to One UI through `reboot,oneios-inplace-failsafe` before the guest started.
