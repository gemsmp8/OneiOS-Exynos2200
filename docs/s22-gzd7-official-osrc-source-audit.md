# Official Samsung OSRC audit: SM-S901B GZD7 SGPU

**Scope:** Samsung Android 16 OSRC base plus the exact `S901BXXSNGZD7` delta supplied by the user. This is a source audit, not a binary-provenance audit and not permission to test the phone.

## Result

The official OSRC archives were received, hashed, extracted, and the GZD7 delta was overlaid on a scratch copy of the base exactly as Samsung's delta README instructs. The delta contains 12 replacement files, all outside the GPU/DRM and DMA-BUF heap trees. It does not modify SGPU or Samsung DMA-heap sources.

The resulting GZD7 source therefore contains the following exact code:

- SGPU importer: `drivers/gpu/drm/samsung/sgpu/amdgpu_dma_buf.c`, SHA-256 `ce87473cff2c51c5c1352a672373b5b45eb98b0a9e9484d0d4d2e77f3f8fb4f6`.
- Samsung heap DMA-BUF ops: `drivers/dma-buf/heaps/samsung/heap_dma_buf.c`, SHA-256 `6fdc0dc628c7dfb20804c410befa829f9bf7bc44618276a1b4cc201b69bfe7e0`.
- Samsung system heap exporter: `drivers/dma-buf/heaps/samsung/system_heap.c`, SHA-256 `9b2801c9f341fbd35e60be3d9007e87f1c98fef477be0e5ca680a0483680a0a4`.
- S5E9925 device defconfig: `arch/arm64/configs/s5e9925-r0sxxx_defconfig`, SHA-256 `7a4d66e0cbffc530066dff90e6767e4acd671aa5aae65a9badca3e261f3ad3a6`.

The SGPU source identifies its version as `MarinerKMD_LSEV13`, matching the version string previously read from the phone's `/sys/module/sgpu/version`. This is a strong source/version correlation, but it does not prove that the installed `sgpu.ko` was built byte-for-byte from this source.

## Archive provenance and hashes

The user uploaded an outer ZIP named `SM-S901B.zip`, containing both original Samsung archives.

| Artifact | SHA-256 |
|---|---|
| Uploaded outer `SM-S901B.zip` | `df6443032b13e5648715936e0e5b083086c7b3b5210eb024e35ffe09f24deb01` |
| Nested `SM-S901B_16_Opensource.zip` | `36b8227f704f52cd0b5b71709ab37a6c9902e9d629e7101d92d7f19c45dd28f6` |
| Nested `SM-S901B_16_Opensource_S901BXXSNGZD7.zip` | `9e77bba5f537d8d9b17ce4bfb1104d02a943f78f9c3b8421906bfe316e93fddd` |
| Base `Kernel.tar.gz` | `700d3a65c51ec0a99d8d1e1a737e3e76f23694c50826c0b0d5966868d322be97` |
| GZD7 `S901BXXSNGZD7_kernel.tar.gz` | `3a4bb512dff6bcdad9b4304a503bbf9d3fa20458a5f3ada99ccec78a1dbaae13` |

Samsung's GZD7 delta README explicitly says to extract the S901BXXUIGYI7 base source, then unzip/update it with the S901BXXSNGZD7 kernel archive. That order was followed in a separate scratch tree. The 12 delta files replace HID, USB, procfs, vsock, Samsung security/SDP, and audio files. No delta file path is under `drivers/gpu/drm`, `drivers/dma-buf`, or the SGPU tree.

## Confirmed importer/exporter behavior

In `amdgpu_dma_buf_create_obj()`, the SGPU importer calls:

```c
dma_buf->ops->get_flags(dma_buf, &flags);
```

It does not check whether `get_flags` is non-NULL and does not check a return value. If an imported DMA-BUF exporter omits that callback, this call can dereference a NULL function pointer. If the callback fails without setting the output, `flags` is not safely initialized before its later use.

The configured Samsung system heap does provide the callback:

- `system_heap_allocate()` in Samsung's `drivers/dma-buf/heaps/samsung/system_heap.c` calls `samsung_export_dmabuf()`.
- `samsung_dma_buf_ops` in `heap_dma_buf.c` sets `.get_flags = samsung_heap_dma_buf_get_flags`.
- That callback copies `buffer->flags` into `*flags` and returns 0.

The Samsung HPA heap also has a `.get_flags` callback. The generic upstream-style `drivers/dma-buf/heaps/system_heap.c` is a different implementation and must not be confused with Samsung's `drivers/dma-buf/heaps/samsung/system_heap.c`.

The Samsung S5E9925 defconfig has:

- `CONFIG_DRM_SGPU=m`
- `CONFIG_DRM_SGPU_EXYNOS=y`
- `CONFIG_DMABUF_HEAPS_SYSTEM` disabled
- `CONFIG_DMABUF_HEAPS_SAMSUNG_SYSTEM=y`

This is the target defconfig, not proof of every final runtime config option. It agrees with the previously inspected public GZD7 IKCONFIG-derived record.

### Decision

**Source-level compatibility for the intended Samsung system-heap → SGPU PRIME import path: callback-compatible.**

**Installed GZD7 module/binary safety: still not proven.** The installed module's exact bytes, build ID, signature, and provenance have not been compared against this source. The observed `MarinerKMD_LSEV13` string is not a cryptographic identity. The generic unguarded importer remains unsafe for arbitrary DMA-BUF exporters that do not implement `.get_flags`.

No PRIME import, GPU submission, module replacement, kernel build, phone operation, or GPU configuration change was performed. Keep the project's fail-closed import probe and `gpu=2d` default.

## What this means for OneiOS

The Samsung SGPU kernel module is the phone's existing kernel-side device driver. OneiOS should not try to replace it with a newly invented kernel driver. The current OneiOS renderer is a **userspace DRM/AMDGPU UAPI client** (`runtime/xnuhost/src/gpu3d_amdgpu.rs`) that talks to the installed SGPU through the render node. The engineering task is to verify and adapt that userspace protocol/client to the exact Samsung SGPU UAPI, heap behavior, synchronization, VM/BO semantics, and Xclipse 920 hardware. A successful compile or a generic AMDGPU stand-in test does not prove that this KMD accepts the same requests.

The renderer accepts the DRM driver name `amdgpu`, as required by the official S22 `amdgpu_drv.h`. It previously also accepted `sgpu` based on a platform binding name observed in sysfs; that is not the value returned by `DRM_IOCTL_VERSION` and has been removed as an accepted DRM identity. The renderer still assumes AMDGPU ioctl structures, info queries, ring discovery, memory/VA behavior, BO flags, and command submission semantics. Those assumptions need an explicit S22 hardware capability audit. Do not equate opening `renderD128` or seeing Vulkan support with a working virtio-gpu/Metal renderer.

## Required next engineering gates

1. **Repository/source audit:** compare every SGPU UAPI used by `gpu3d_amdgpu.rs` with the official source headers and implementation. Identify unsupported or Samsung-specific differences before enabling any test.
2. **Safe probe only:** add/read-only capability queries first. Do not allocate/import or submit until a specific test plan and risk gate are documented.
3. **Heap import:** preserve `ram-heap=1` for the S22 path under investigation; use the Samsung system heap route. Keep import-only disabled until the installed module provenance gate is addressed and explicit hardware-test approval is obtained.
4. **GPU execution:** only after import, synchronization, VA mapping, BO residency, ring discovery, and fence behavior are validated separately should a minimal NOP submission be considered.
5. **Guest renderer:** the existing Metal plug-in target is independently pinned to older iOS 16.5 / iPhone10,3 artifacts. The S22 iOS 27 target needs its own guest ABI and packaging audit; do not claim smooth Metal rendering from kernel UAPI success alone.
6. Keep `gpu=2d`, `takeover=false`, and the existing fail-closed behavior until each gate has explicit evidence and hardware validation.

## Files and paths inspected

- `drivers/gpu/drm/samsung/sgpu/amdgpu_dma_buf.c`
- `drivers/gpu/drm/samsung/sgpu/amdgpu_drv.c`
- `drivers/dma-buf/heaps/samsung/system_heap.c`
- `drivers/dma-buf/heaps/samsung/heap_dma_buf.c`
- `drivers/dma-buf/heaps/samsung/hpa_heap.c`
- `drivers/dma-buf/dma-buf.c`
- `arch/arm64/configs/s5e9925-r0sxxx_defconfig`
- All 12 files in the GZD7 delta archive
- `runtime/xnuhost/src/gpu3d_amdgpu.rs` on `port/exynos2200-s22`


## Preliminary userspace UAPI cross-check

The official SGPU source is AMDGPU-derived rather than a separate unrelated DRM ABI:

- `drivers/gpu/drm/samsung/sgpu/amdgpu_drv.h` defines the DRM driver name as `amdgpu`. The `DRIVER=sgpu` value previously read from `/sys/class/drm/card0/device/uevent` is the Linux platform-device driver binding, not the name returned by `DRM_IOCTL_VERSION`. The renderer now checks only the DRM name `amdgpu`.
- The SGPU KMS ioctl table registers the standard AMDGPU CTX, VM, BO_LIST, CS, INFO, WAIT_CS, GEM_METADATA, and GEM_VA handlers, plus Samsung/Mariner-specific private ioctls.
- The official `include/uapi/drm/amdgpu_drm.h` uses command IDs CTX `0x02`, BO_LIST `0x03`, CS `0x04`, INFO `0x05`, GEM_METADATA `0x06`, GEM_VA `0x08`, WAIT_CS `0x09`, and VM `0x13`. These match the corresponding command IDs encoded in the repository's `gpu3d_amdgpu/uapi.rs`.
- The source reports KMS version `3.40.0`; `amdgpu_drv.c` identifies the module string as `MarinerKMD_LSEV13`.

This is a static command-ID/handler-presence cross-check, not a complete ABI or behavior proof. It does not yet verify every Rust structure size/offset against Samsung's exact headers, ioctl access flags, Samsung conditional behavior in the handlers, device-info query semantics, ring/IP discovery, memory/VA limits, syncobj behavior, or valid command-buffer requirements on Xclipse 920. Existing layout tests compare against Mesa's pinned UAPI headers, not directly against this Samsung OSRC tree. Those are required follow-up checks before a hardware probe.



## Platform archive scope

The base package's `Platform.tar.gz` was also inventoried (14,734 archive entries). Its README describes Android 16 modules to be copied into an AOSP tree. The archive listing did not expose Samsung SGPU, Vulkan, EGL, gralloc, or hardware-composer implementation source. Therefore this OSRC delivery gives us the kernel-side SGPU and heap implementation, but not the proprietary userspace graphics HAL/driver stack that ships on the phone. The existing installed vendor libraries remain the relevant runtime components; this source package does not provide a replacement userspace Vulkan driver.
