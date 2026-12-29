# S22 official runtime integration

Baseline: `akshaynexus/OneiOS` main at `5c8d538f1271a61dc811ff86ccebe4a6e8e42e1b`.
Guest target: `profiles/ios-27.2.1-iPhone18,2.toml` (24B156). All upstream
submodule and reference pins remain unchanged. The old fork is reference material
only (`45c9315ae0a2cd3c65151eb71bcf16e150972a91`).

## Changes and provenance

* The SM-S901B / r0s / s5e9925 host identity is adapted from the fork's
  `runtime/bridges/hw/host_device.rs` and `profiles/host-galaxy-s22-exynos-s5e9925.toml`.
  The new row requires model, codename, SoC and platform agreement, and selects
  hosted mode. No takeover or GPU override is enabled.
* `runtime/ikernel/src/bsd_misc.rs` dispatches command 1 to the official
  process memory module. `proc/memory.rs` constructs the legacy 24-byte
  `memorystatus_priority_entry_t` from the process table and copies it to
  guest memory. A successful call returns the byte count; permission, size,
  missing PID and copyout errors are checked. The list is ordered by priority.
  The limit uses the existing official default; state reflects tracked fields
  available in iKernel and does not model every XNU state bit. Zombie queries,
  per-process limit overrides and priority start times are not implemented here.
  Reference: XNU `bsd/sys/kern_memorystatus.h` and
  `bsd/kern/kern_memorystatus.c`, `memorystatus_cmd_get_priority_list` and
  `memorystatus_get_priority_pid`. This is a new implementation on the official
  process table, not a transplant of the fork's runtime.
* Official `runtime/bridges/wifi/supplicant/hidl.rs` already implements HIDL
  station and callback handling alongside AIDL. The fork's `6d37f7df` was not
  copied; verify fallback selection and network connectivity on the target.

## Graphics audit

No renderer, GPU wire protocol, driver, scanout, Metal bundle or graphics
default is changed. Official NativeAdrenoMetalV2 and optional Metal/AMDGPU
paths remain as shipped. The documented A56 Xclipse 540 path targets a different
GPU and iOS 16.5; its existence does not establish Xclipse 920 support.
See `docs/a56-gpu.md`, `docs/gpu.md` and `runtime/xnuhost/src/gpu3d*`.
No fork SGPU renderer or experimental scanout code is imported. Selection,
Metal initialization, display and fallback on the S22 remain unverified.

## Authentication baseline

Official Apple ID compatibility dylibs, `runtime/ikernel/src/appleid.rs`,
`userland/anisette`, and the pinned apple-auth integration remain intact.
The Anisette daemon is loopback-only and provides separate Type 1 and Type 2
interfaces. This change does not establish Apple server acceptance or fix
device identity, activation, TLS or Keychain failures.

## Build and verification

Follow `docs/building.md` on Linux x86_64. Build the host tool with
`cargo build --release --manifest-path tools/oneios-tool/Cargo.toml`.
Then use `tools/oneios-tool/target/release/oneios-tool build all --profile 24B156 --with-ikernel`.
The official build requires its documented toolchain, pinned references and
Apple inputs for the image. Do not mix binaries from different builds.
Run the iKernel unit tests and official host tests separately. Record the
generated package manifest and SHA-256 from the actual output before release.
No runtime package or physical validation is implied by this source change.

CI run 52505254964 compiled iKernel and passed the new query test. The iKernel
suite had one failure in the unrelated baseband startup handshake test; its
baseline status is unknown. The guest build could not locate an iPhoneOS SDK
on the runner. Configure the official build's `ONEIOS_IOS_SDK_URL` and matching
digest, or use its documented macOS runner. A complete package remains pending.

Before any authorized deployment, verify package integrity and matching GPU
components. On a separately authorized S22 session, check GPU backend selection,
Metal device initialization, first display flip, absence of unintended software
fallback, Wi-Fi association/IP/DNS/TLS, and command 1 return length and contents.
Observe daemon health and termination attribution. Stop if display corruption
returns; retain the existing installation and recovery path.
