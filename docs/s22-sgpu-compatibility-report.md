# Galaxy S22 SGPU query-stage compatibility report

**Scope:** source and read-only query implementation on `port/exynos2200-s22`. Hardware values below were supplied from the completed query-only `gpuctl sgpu-info` run on an SM-S901B. This report does not claim successful DMA-BUF import, GPU execution, guest Metal rendering, or performance.

## Verified S22 profile

| Field | Reported value |
|---|---:|
| Samsung platform label | `universal9925` |
| DRM name/version | `amdgpu` / `3.40.0` |
| Device ID | `0x73a0` |
| Family | `144` (Vangogh Lite) |
| Chip revision | `0x600201` |
| External revision | `0x80` |
| GFX | `10.0` (`ip_discovery_version=0`, legacy major/minor fallback) |
| Active CUs | `6` |
| GPU VA | `0x8000000..0x800000000000` |
| High VA | `0xffff800000000000..0xfffffffff8000000` |
| VA/GART page alignment | `4096` / `4096` |
| GFX ring mask and alignment | `0xf`, IB start/size `32/32` |
| GB address config | `0x00000142` |
| IP ring counts | GFX 4, compute 3; no other rings reported |
| DRM PRIME/SYNCOBJ capabilities | `0x3` / `0x1` |

The pair `(device_id=0x73a0, family=144)` is the S22 profile. The A56 Xclipse 540 uses the same device ID with family `147`; this report does not merge those identities. The diagnostic now treats DRM 3.40.0, the complete observed DEV_INFO/VA tuple, GFX ring mask/alignment, `GB_ADDR_CONFIG`, and GFX/compute ring counts as the read-only S22 query profile. A different value is reported as unverified. These queries establish no compatibility for buffer import or GPU work.

## Memory query coverage

`gpuctl sgpu-info NODE` additionally issues read-only `AMDGPU_INFO_VRAM_GTT`, `AMDGPU_INFO_VRAM_USAGE`, `AMDGPU_INFO_GTT_USAGE`, and `AMDGPU_INFO_VIS_VRAM_USAGE` queries. The mock fixture exercises their return layout, but the physical values have not been supplied in the recorded S22 output; treat those queries as not yet physically confirmed. They do not allocate memory or validate the DMA-BUF exporter/importer path.

## Module and heap provenance command

Run the standalone binary as root on the phone:

```sh
gpuctl sgpu-provenance
```

The command reads kernel release, `/proc/modules`, `/sys/module/sgpu` version/srcversion/taint/initstate, a sysfs GNU build-id note when exposed, and uncompressed `sgpu.ko` candidates in standard Android module directories for ELF build-id and `.modinfo` vermagic. It lists visible `/dev/dma_heap` nodes and `/sys/kernel/dma_heap/total_pools_kb`. It does not allocate or import buffers, map GPU VA, create contexts, or submit commands. A candidate module file is not attributed to the loaded module unless its build ID matches the loaded sysfs note.

The report deliberately leaves installed source provenance `UNVERIFIED` until the loaded module build ID/hash/vermagic and kernel configuration are matched to the audited GZD7 module and Samsung system heap. Samsung's audited importer calls `dma_buf->ops->get_flags()` without checking the callback or return value. The audited Samsung system heap has `.get_flags`; this source-level callback match does not prove the installed module/heap pair.

## Preflight state

- **Read-only UAPI queries:** observed to pass for DRM 3.40.0, device/ring/register queries, and DRM capabilities in the supplied S22 output. Memory size/usage queries are implemented and covered by fixtures, but have no recorded physical output.
- **DMA-BUF allocation/import:** blocked and not run. PRIME capability `0x3` is advertisement only.
- **GPU VA mapping, GPU contexts, command submission, fences and cache synchronization:** unverified and not run.
- **Guest Metal and UI performance:** unverified. Existing A56 addon packaging targets iOS 16.5 / iPhone10,3 / 20F66, not the S22 iOS 27.2.1 / iPhone18,2 / 24B156 target.
- **Runtime safety defaults:** retain `gpu=2d`, `takeover=false`, and `sgpu::execution_blocked()`.

## Next validation gate

First compare the read-only `sgpu-provenance` results to exact installed GZD7 module/config provenance. Only after that review and separate authorization should a minimal Samsung-system-heap import be considered. If it passes, qualify coherency and VA map/unmap, then separately qualify a small submitted workload with a verified GPU-written marker and positive fence status. Keep guest-addon qualification as a distinct stage.
