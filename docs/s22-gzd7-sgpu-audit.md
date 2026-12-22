# Galaxy S22 GZD7 SGPU DMA-BUF import audit

**Device reported:** SM-S901B, firmware `S901BXXSNGZD7`, Android 16 / One UI 8.0  
**Reported kernel:** `5.10.237-android12-9-31999025-abS901BXXSNGZD7` (May 7, 2026)  
**Reported SGPU:** `MarinerKMD_LSEV13`, Xclipse 920  
**Branch inspected:** `port/exynos2200-s22`

## Decision

**Installed GZD7 PRIME-import safety: UNKNOWN. Do not run PRIME import or GPU submission.** A public GZD7 firmware research record gives the extracted kernel Image's size, hash, and exact build banner, and includes an IKCONFIG-derived configuration. The Image itself is explicitly not shipped in that repository. Its config selects SGPU as a module and enables Samsung's system DMA heap while disabling the generic system heap. A matching community SGPU source still invokes `get_flags` without a NULL check, but its Samsung system heap exporter does provide that callback. This is a strong source-level indication that the *intended* GZD7 system-heap pairing avoids the A55 udmabuf hazard. It is not proof of the installed `sgpu.ko` bytes or the exact source delta applied to GZD7.

The official OSRC UI was reached and showed the exact Android 16 package list for upload ID `13433`. After the user confirmed at action time, the legal agreement was accepted in the browser. The download action for the selected base and GZD7 delta did not deliver a browser download within two minutes; a retry returned to the agreement page and also did not produce a download. The browser then denied its internal downloads page under its URL policy, which prohibits using another browser surface or indirect workaround. Neither archive is present in the workspace and no archive hash is available. The earlier unauthenticated direct request returned HTTP 520. No matching GZD7 kernel Image or `sgpu.ko` is present in the workspace, and ADB is unavailable in this environment. Therefore the exact installed SGPU call site and byte-for-byte heap implementation cannot be disassembled here.

The candidate importer has an unconditional `dma_buf->ops->get_flags` call on the external PRIME-import path. Unlike the generic heap implementation previously inspected, the configured Samsung system heap routes its DMA-BUF through an ops table with `.get_flags`. The candidate pair is callback-compatible; a different exporter without the callback would still fault. The installed GZD7 module has not been disassembled to confirm the same pairing.

| Question | Assessment | Evidence |
|---|---|---|
| Does the SGPU importer check `get_flags` before calling it? | **No in candidate source; installed binary UNKNOWN** | Candidate `amdgpu_dma_buf.c` unconditionally calls the callback. SGPU is `=m` in the public GZD7 config, so this call is in `sgpu.ko`, unavailable for disassembly. |
| Does the GZD7 `/dev/dma_heap/system` exporter provide `get_flags`? | **Yes in candidate source; exact installed binary UNKNOWN** | Public GZD7 config selects Samsung system heap (`=y`) and disables generic system heap; candidate Samsung exporter wires `.get_flags`. |
| Can system-heap PRIME import be considered safe on installed GZD7? | **UNKNOWN; source pairing appears callback-compatible** | Candidate pairing provides the callback, but exact GZD7 module and OSRC delta were unavailable to bind this to installed bytes. |
| Is SGPU built into `Image` or separately loaded? | **Separately loaded according to public GZD7 IKCONFIG** | `target_generator/config.txt` says `CONFIG_DRM_SGPU=m`; the Image itself is not shipped for independent hash verification. |
| Was PRIME import or command submission executed for this audit? | **No** | No phone command was run. |

## Samsung OSRC provenance

Samsung's official [OSRC search listing for SM-S901B](https://opensource.samsung.com/uploadSearch?searchValue=S901B) showed Android 16 source entry upload ID `13433`, with the following files:

| OSRC file | Listed size | Relation to GZD7 |
|---|---:|---|
| `SM-S901B_16_Opensource.zip` | 306.22 MB | Android 16 base source package; the listing associates it with `S901BXXUIGYI7`. |
| `SM-S901B_16_Opensource_S901BXXUJGYJ3.zip` | 3.21 KB | Firmware-specific delta listed by OSRC. |
| `SM-S901B_16_Opensource_S901BXXSKGYK5.zip` | 27.69 KB | Firmware-specific delta listed by OSRC. |
| `SM-S901B_16_Opensource_S901BXXSKGYL3.zip` | 34.50 KB | Firmware-specific delta listed by OSRC. |
| `SM-S901B_16_Opensource_S901BXXSLGZA1.zip` | 110.32 KB | Firmware-specific delta listed by OSRC. |
| `SM-S901B_16_Opensource_S901BXXSMGZB2.zip` | 127.16 KB | Firmware-specific delta listed by OSRC. |
| `SM-S901B_16_Opensource_S901BXXSNGZD7.zip` | 142.40 KB | Exact GZD7 delta required by this audit. **Not downloaded; archive hash unavailable.** |
| `SM-S901B_16_Opensource_S901BXXSOGZH3.zip` | 202.52 KB | Later GZH3 delta; not applicable to a GZD7 build except as a comparison source. |

The filenames establish that OSRC lists a GZD7-specific source delta and a later GZH3 delta. They do **not** establish which hunks alter SGPU/system heap, whether the deltas are cumulative, or whether the shipped GZD7 binary includes additional vendor changes. Do not infer their contents or order from archive sizes or filenames. The OSRC UI displayed the base archive and GZD7 delta together under upload ID `13433`; it did not display delta instructions. The browser agreement was accepted after action-time confirmation, but the archive downloads did not complete in this environment. Do not apply intermediate firmware deltas unless Samsung's package documentation explicitly says they are required for GZD7.

### Manual official download instructions

On a computer browser, open Samsung's [SM-S901B OSRC listing](https://opensource.samsung.com/uploadSearch?searchValue=S901B). In the Android 16 row showing base version `S901BXXUIGYI7` (upload ID `13433`), open **Source**. Select exactly these two entries and no others:

1. `SM-S901B_16_Opensource.zip` (listed as 306.22 MB)
2. `SM-S901B_16_Opensource_S901BXXSNGZD7.zip` (listed as 142.40 KB)

Complete Samsung's agreement flow in that browser and save both original archives. Then provide those exact files for inspection; do not rename, repackage, or substitute another firmware's source. Preserve the originals outside Git. Their SHA-256 values, contents, official delta order, and resulting source-tree identity have not yet been established. If the archive documentation does not explicitly define how the GZD7 delta applies to the base, leave the base untouched and record that ambiguity rather than guessing.

## Available source candidate and hashes

The following is a **community mirror**, not the official OSRC package and not proven to be the source for the installed GZD7 kernel:

- Repository: [ExtremeXT/android_kernel_samsung_s5e9925](https://github.com/ExtremeXT/android_kernel_samsung_s5e9925)
- Ref used for raw files: commit `a3310850291d228b1ba9568a28bde5a019262541`, reported on the `lineage-23.2` branch.
- Driver source string: `MarinerKMD_LSEV13` in `drivers/gpu/drm/samsung/sgpu/amdgpu_drv.c`.

SHA-256 of exact raw file bytes fetched from that commit:

| File | SHA-256 | Finding |
|---|---|---|
| `drivers/gpu/drm/samsung/sgpu/amdgpu_dma_buf.c` | `ce87473cff2c51c5c1352a672373b5b45eb98b0a9e9484d0d4d2e77f3f8fb4f6` | External PRIME import calls `dma_buf->ops->get_flags` without a NULL check. |
| `drivers/dma-buf/heaps/system_heap.c` | `6ace54a975a2f02004a7ba2b91a4442b2f357b05d78a38e191b134088aec4d8b` | `system_heap_buf_ops` lacks `.get_flags`; `system_heap_allocate` exports buffers with that ops table. |
| `drivers/gpu/drm/samsung/sgpu/Kconfig` | `60734b52321678678678392e381301dd55d3ebc8391d8601a1093595ce0d9086` | `DRM_SGPU` is `tristate`; it can build into the kernel or as `sgpu`. |
| `drivers/gpu/drm/samsung/sgpu/Makefile` | `66556e43485b856e331a02d34620225abfc2c5b0e317328bdb6da1a6d64cb064` | `obj-$(CONFIG_DRM_SGPU) += sgpu.o`, consistent with either build mode. |
| `drivers/dma-buf/heaps/samsung/system_heap.c` | `9b2801c9f341fbd35e60be3d9007e87f1c98fef477be0e5ca680a0483680a0a4` | Samsung system heap allocates and exports through `samsung_export_dmabuf`. |
| `drivers/dma-buf/heaps/samsung/heap_dma_buf.c` | `6fdc0dc628c7dfb20804c410befa829f9bf7bc44618276a1b4cc201b69bfe7e0` | Defines `samsung_heap_dma_buf_get_flags` and installs it as `.get_flags` in `samsung_dma_buf_ops`. |
| `drivers/dma-buf/heaps/samsung/samsung_heap.c` | `c04d8047f1eba2aca925208209a0c6a581e9c6d225f1fc8365127780b7db93a4` | `samsung_export_dmabuf` passes `&samsung_dma_buf_ops` to dma-buf export. |

The exact firmware research record is [Bodo121/IONSTACK-S22 README at commit `e5bfe16ade3ec132c5a60f2a3d1a851a4c970c8b`](https://github.com/Bodo121/IONSTACK-S22/blob/e5bfe16ade3ec132c5a60f2a3d1a851a4c970c8b/README.md). It reports the GZD7 Image as 34,779,648 bytes with SHA-256 `3A5C445B896F9C23130A393569DBDFAFE0C9A15212788B7562FE00964435096C`, gives the exact banner, says the Image is not shipped, and says its `target_generator/config.txt` was extracted from an Image using IKCONFIG. The checked-in config file is 237,868 bytes, its SHA-256 is `10386523e4c420d9b37a670355b3bdfcfba488aaca4c45acd0ae1af9580ba6bc`, and its Git blob ID at that commit is `05e8a014324a18c890e07dae7c0e6735906a2a3d`. Its compiler and kernel release match the reported banner. **The supplied Image SHA-256 was not independently verified** because the Image bytes are not published in the repository. The config has a cryptographically pinned public record but cannot independently be bound to the missing Image bytes.

These hashes pin the inspected mirror files, not Samsung's GZD7 package or the installed binary. The public GZD7 config's relevant values are `CONFIG_DRM_SGPU=m`, `CONFIG_DMABUF_HEAPS_SYSTEM` unset, `CONFIG_DMABUF_HEAPS_SAMSUNG_SYSTEM=y`, and `CONFIG_IKCONFIG=y`. Thus the Image config says SGPU is a module and the configured system heap is Samsung-specific. This materially differs from the generic `drivers/dma-buf/heaps/system_heap.c` inspected earlier; that generic file is not selected by this configuration.

## Callback compatibility table

| Exporter / importer | `.get_flags` in available evidence? | Result for import |
|---|---|---|
| Candidate mirror: Samsung `/dev/dma_heap/system` → candidate SGPU | **Yes** on Samsung exporter; importer calls it unconditionally | Callback-compatible in this source pair. The importer would fault if another exporter lacking the callback were passed. |
| GZD7 config + candidate Samsung heap source | `CONFIG_DMABUF_HEAPS_SAMSUNG_SYSTEM=y`; candidate Samsung ops has `.get_flags` | Intended config/source combination is callback-compatible, conditional on source correspondence. |
| GZD7 `/dev/dma_heap/system` → installed SGPU module | **Unknown at binary level** | Exact system-heap and SGPU binaries/source delta unavailable; actual hardware import remains unvalidated. |
| A55 udmabuf → A55 SGPU (existing project incident record) | udmabuf lacks callback; A55 SGPU called it without checking | A55 panic was observed; not proof of GZD7 behavior. |
| A55 system heap → A55 SGPU (existing project note) | Project's A55 record says heap supplies callback | That route was selected to avoid the A55 udmabuf panic; it does not establish S22 heap compatibility. |

The S22 outcome depends on the **pair** of exact GZD7 SGPU importer and system-heap exporter implementations. The version string alone does not establish either callback table. The image-derived config establishes intended module/heap selection in the public record; it does not identify installed module code bytes.

## Import call graph

For the repository's allocation/import-only probe, the intended route is:

```text
gpuctl import-only
  -> open /dev/dma_heap/system
  -> DMA_HEAP_IOCTL_ALLOC (64 KiB, fd_flags=O_RDWR, heap_flags=0)
  -> receive dma-buf fd
  -> open explicit DRM render node
  -> DRM_IOCTL_PRIME_FD_TO_HANDLE (flags=0)
  -> DRM core resolves fd to dma_buf and calls the driver's gem_prime_import hook
  -> amdgpu_gem_prime_import(dev, dma_buf)
  -> amdgpu_dma_buf_create_obj(dev, dma_buf)
  -> dma_buf->ops->get_flags(dma_buf, &flags)
  -> only after object creation: dma_buf_dynamic_attach(...)
  -> return GEM handle; userspace closes handle and descriptors
```

In the candidate source, the early `get_flags` call is before SGPU's `dma_buf_dynamic_attach`; attachment/map callbacks are not involved in satisfying this callback. The Samsung heap's dma-buf ops provide `get_flags` directly. This probe does not need to submit GPU commands to reach the call. The repository's current `gpuctl import-only` command is fail-closed pending exact GZD7 module/source validation.

The configured candidate heap route is `DMA_HEAP_IOCTL_ALLOC` → Samsung system heap allocation callback in `drivers/dma-buf/heaps/samsung/system_heap.c` → `system_heap_allocate` → `samsung_export_dmabuf` → `dma_buf_export(exp_info)` with `exp_info.ops = &samsung_dma_buf_ops` → `.get_flags = samsung_heap_dma_buf_get_flags`. That callback copies `buffer->flags` to the output and returns 0. The generic `drivers/dma-buf/heaps/system_heap.c` has a different ops table without `.get_flags`, but the public GZD7 config disables that generic heap.

## Installed Image/module comparison

The public firmware research repository does not ship the GZD7 Image, and has no SGPU module or firmware `vendor_dlkm` artifact. It does ship an IKCONFIG-derived config with `CONFIG_DRM_SGPU=m`; that resolves the intended build mode as a separately loaded module for that recorded config. It does not expose installed module bytes or prove that the module package deployed alongside the reported Image was built from the candidate tree. The `adb` executable was not available in the environment. The user-provided kernel release and SGPU string are recorded above as device identity.

To settle installed-module correspondence, obtain the exact GZD7 `vendor_dlkm` or other module package and `modules.load`, hash `sgpu.ko`, and compare build ID/config against the reported Image/config. Then compare `amdgpu_dma_buf.c` and Samsung heap sources from the exact OSRC base plus GZD7 delta. Disassembling the Image alone cannot answer whether SGPU checks `get_flags`; the importer function to disassemble is in `sgpu.ko`.

## Remaining steps

1. Obtain the two exact archives using the manual steps above; record their SHA-256 values before extraction.
2. Read the OSRC package instructions and establish the official base/delta application order before applying anything. Inspect and hash the resulting SGPU and Samsung system-heap source files, including all GZD7 changes under `drivers/dma-buf/`; compare them against the community source candidate above.
3. Obtain the exact GZD7 `sgpu.ko` and its provenance metadata (package path, module load entry, and containing `vendor_dlkm` package or image). Record SHA-256, ELF build ID, vermagic, version, and signature; disassemble the module to establish the importer call sequence. The exact GZD7 module package was not found in the prior public research record. Do not pull from or alter the installed phone as part of this document-only audit.
4. The candidate Samsung heap supplies `.get_flags`, reducing the callback concern for the candidate `/dev/dma_heap/system` pairing. Installed binary compatibility remains unknown. Keep the userspace fail-closed guard and `gpu=2d` until provenance is complete.
5. Any later hardware import test requires separate explicit approval. This document does not authorize hardware testing.
