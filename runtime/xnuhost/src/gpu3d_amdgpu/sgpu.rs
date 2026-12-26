// SPDX-License-Identifier: MIT
//! Xclipse 920 detection and query-only diagnostics for the SM-S901B.

use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};

use onebridges::hw::HostFacts;

use super::uapi::*;
use super::{call, driver, info, probe, Dev, System};

pub const BLOCKED: &str =
    "Xclipse 920 3D is blocked pending installed SGPU/system-heap PRIME provenance and UAPI validation";
const PLATFORM_DEVICE: &str = "16e00000.sgpu";

/// Query-verified Galaxy S22 Xclipse 920 identity. `platform` is the Samsung platform label; it is not
/// `DRM_IOCTL_VERSION`'s driver name and does not imply that the guest renderer is qualified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareProfile {
    pub platform: &'static str,
    pub device_id: u32,
    pub family: u32,
    pub chip_rev: u32,
    pub external_rev: u32,
    pub gfx_major: u32,
    pub gfx_minor: u32,
}

pub const S22_VANGOGH_LITE: HardwareProfile = HardwareProfile {
    platform: "universal9925",
    device_id: 0x73a0,
    family: AMDGPU_FAMILY_VANGOGH_LITE,
    chip_rev: 0x600201,
    external_rev: 0x80,
    gfx_major: 10,
    gfx_minor: 0,
};

/// DRM_IOCTL_VERSION observed on the GZD7 Galaxy S22 SGPU render node. This is a query-profile pin only: matching
/// this number does not qualify PRIME import, GPU execution, or a particular loaded module build.
pub const S22_DRM_VERSION: [i32; 3] = [3, 40, 0];

pub const S22_GB_ADDR_CONFIG: u32 = 0x0000_0142;
pub const S22_IP_RINGS: [(u32, u32); 2] = [(AMDGPU_HW_IP_GFX, 4), (AMDGPU_HW_IP_COMPUTE, 3)];

pub(super) fn matches_drm_version(version: [i32; 3]) -> bool {
    version == S22_DRM_VERSION
}

pub(super) fn matches_hardware_profile(device: &InfoDevice, gfx: &InfoHwIp) -> bool {
    device.device_id == S22_VANGOGH_LITE.device_id
        && device.family == S22_VANGOGH_LITE.family
        && device.chip_rev == S22_VANGOGH_LITE.chip_rev
        && device.external_rev == S22_VANGOGH_LITE.external_rev
        && device.cu_active_number == 6
        && device.virtual_address_offset == 0x0800_0000
        && device.virtual_address_max == 0x0000_8000_0000_0000
        && device.high_va_offset == 0xffff_8000_0000_0000
        && device.high_va_max == 0xffff_ffff_f800_0000
        && device.virtual_address_alignment == 4096
        && device.gart_page_size == 4096
        && gfx.hw_ip_version_major == S22_VANGOGH_LITE.gfx_major
        && gfx.hw_ip_version_minor == S22_VANGOGH_LITE.gfx_minor
        && gfx.ip_discovery_version == 0
        && gfx.available_rings == 0x0f
        && gfx.capabilities_flags == 0
        && gfx.ib_start_alignment == 32
        && gfx.ib_size_alignment == 32
}

pub(super) fn matches_renderer_profile(gb_addr_config: u32, rings: &[(u32, u32)]) -> bool {
    gb_addr_config == S22_GB_ADDR_CONFIG && rings == &S22_IP_RINGS[..]
}

fn matches_profile(f: &HostFacts) -> bool {
    f.model.eq_ignore_ascii_case("SM-S901B")
        && f.device.eq_ignore_ascii_case("r0s")
        && (f.soc_model.eq_ignore_ascii_case("s5e9925")
            || f.platform.eq_ignore_ascii_case("s5e9925")
            || f.platform.eq_ignore_ascii_case(S22_VANGOGH_LITE.platform))
}

/// Protect the host even when Android properties are incomplete or a different profile was explicitly selected.
pub fn execution_blocked() -> bool {
    std::path::Path::new("/sys/devices/platform/16e00000.sgpu").exists()
        || onebridges::hw::host_read("", "").is_ok_and(|f| {
            f.model.eq_ignore_ascii_case("SM-S901B")
                || f.device.eq_ignore_ascii_case("r0s")
                || f.soc_model.eq_ignore_ascii_case("s5e9925")
                || f.platform.eq_ignore_ascii_case("s5e9925")
                || f.platform.eq_ignore_ascii_case(S22_VANGOGH_LITE.platform)
        })
}

#[repr(C)]
struct DrmGetCap {
    capability: u64,
    value: u64,
}

const DRM_IOCTL_GET_CAP: u32 = xh_core::ioctl::iowr(b'd', 0x0c, std::mem::size_of::<DrmGetCap>());
const DRM_CAP_PRIME: u64 = 0x5;
const DRM_PRIME_CAP_IMPORT: u64 = 1;
const DRM_CAP_SYNCOBJ: u64 = 0x13;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryQueries {
    pub vram_size: u64,
    pub visible_vram_size: u64,
    pub gtt_size: u64,
    pub vram_usage: u64,
    pub gtt_usage: u64,
    pub visible_vram_usage: u64,
}

/// Read-only memory-capacity and usage queries. This reports driver answers only; it does not allocate memory.
pub(super) fn memory_queries(dev: &dyn Dev, fd: std::os::fd::RawFd) -> Result<MemoryQueries, String> {
    let mut sizes = InfoVramGtt::default();
    info(dev, fd, AMDGPU_INFO_VRAM_GTT, [0; 4], &mut sizes).map_err(|e| format!("AMDGPU_INFO_VRAM_GTT: {e}"))?;
    let read_u64 = |query, name| {
        let mut value = 0u64;
        info(dev, fd, query, [0; 4], &mut value).map_err(|e| format!("{name}: {e}"))?;
        Ok::<u64, String>(value)
    };
    Ok(MemoryQueries {
        vram_size: sizes.vram_size,
        visible_vram_size: sizes.vram_cpu_accessible_size,
        gtt_size: sizes.gtt_size,
        vram_usage: read_u64(AMDGPU_INFO_VRAM_USAGE, "AMDGPU_INFO_VRAM_USAGE")?,
        gtt_usage: read_u64(AMDGPU_INFO_GTT_USAGE, "AMDGPU_INFO_GTT_USAGE")?,
        visible_vram_usage: read_u64(AMDGPU_INFO_VIS_VRAM_USAGE, "AMDGPU_INFO_VIS_VRAM_USAGE")?,
    })
}

pub(super) fn query(dev: &dyn Dev, fd: std::os::fd::RawFd, report: &mut impl FnMut(String)) -> Result<(), String> {
    let (name, [major, minor, patch]) = driver(dev, fd).map_err(|e| format!("DRM_IOCTL_VERSION: {e}"))?;
    if name != "amdgpu" {
        return Err(format!("DRM_IOCTL_VERSION reports {name}, expected amdgpu"));
    }
    report(format!("SGPU DRM identity: {name} {major}.{minor}.{patch}"));
    if matches_drm_version([major, minor, patch]) {
        report("DRM version profile: PASS observed GZD7 SGPU version 3.40.0".into());
    } else {
        report(format!(
            "DRM version profile: UNVERIFIED (observed {major}.{minor}.{patch}; S22 query fixture is 3.40.0)"
        ));
    }

    let mut device = InfoDevice::default();
    info(dev, fd, AMDGPU_INFO_DEV_INFO, [0; 4], &mut device).map_err(|e| format!("AMDGPU_INFO_DEV_INFO: {e}"))?;
    report(format!(
        "DEV_INFO: device=0x{:04x} family={} chip_rev=0x{:x} ext_rev=0x{:x} CU={} VA=0x{:x}..0x{:x} high=0x{:x}..0x{:x} alignment={} GART page={}",
        device.device_id, device.family, device.chip_rev, device.external_rev, device.cu_active_number,
        device.virtual_address_offset, device.virtual_address_max, device.high_va_offset, device.high_va_max,
        device.virtual_address_alignment, device.gart_page_size,
    ));
    if device.device_id == 0
        || device.family == 0
        || device.cu_active_number == 0
        || device.virtual_address_max <= device.virtual_address_offset
        || !device.virtual_address_alignment.is_power_of_two()
        || !device.gart_page_size.is_power_of_two()
    {
        return Err("AMDGPU_INFO_DEV_INFO returned incomplete device or VA data".into());
    }
    let mut gfx = InfoHwIp::default();
    info(dev, fd, AMDGPU_INFO_HW_IP_INFO, [AMDGPU_HW_IP_GFX, 0, 0, 0], &mut gfx)
        .map_err(|e| format!("AMDGPU_INFO_HW_IP_INFO (GFX): {e}"))?;
    report(format!(
        "GFX: version={}.{} discovery=0x{:x} rings=0x{:x} capabilities=0x{:x} IB alignment={}/{}",
        gfx.hw_ip_version_major,
        gfx.hw_ip_version_minor,
        gfx.ip_discovery_version,
        gfx.available_rings,
        gfx.capabilities_flags,
        gfx.ib_start_alignment,
        gfx.ib_size_alignment,
    ));
    if gfx.available_rings == 0 {
        return Err("AMDGPU_INFO_HW_IP_INFO reports no GFX rings".into());
    }
    let renderer = probe(dev, fd)?;
    report(format!("Renderer queries: GB_ADDR_CONFIG=0x{:08x} IP rings={:?}", renderer.gb_addr_config, renderer.rings));
    let hardware_profile = matches_hardware_profile(&device, &gfx);
    let renderer_profile = matches_renderer_profile(renderer.gb_addr_config, &renderer.rings);
    if hardware_profile && renderer_profile && matches_drm_version([major, minor, patch]) {
        report(format!(
            "Read-only query profile: PASS Galaxy S22 Xclipse 920 / {} (device=0x{:04x}, family={}, rev=0x{:x}, ext_rev=0x{:x}, GFX {}.{}, GB_ADDR_CONFIG=0x{:08x}, IP rings={:?})",
            S22_VANGOGH_LITE.platform,
            device.device_id,
            device.family,
            device.chip_rev,
            device.external_rev,
            gfx.hw_ip_version_major,
            gfx.hw_ip_version_minor,
            renderer.gb_addr_config,
            renderer.rings,
        ));
    } else {
        report(format!(
            "Read-only query profile: UNVERIFIED (expected Galaxy S22 Xclipse 920 / {}, device=0x{:04x}, family={}, rev=0x{:x}, ext_rev=0x{:x}, GFX {}.{}, GB_ADDR_CONFIG=0x{:08x}, IP rings={:?}, DRM 3.40.0)",
            S22_VANGOGH_LITE.platform,
            S22_VANGOGH_LITE.device_id,
            S22_VANGOGH_LITE.family,
            S22_VANGOGH_LITE.chip_rev,
            S22_VANGOGH_LITE.external_rev,
            S22_VANGOGH_LITE.gfx_major,
            S22_VANGOGH_LITE.gfx_minor,
            renderer.gb_addr_config,
            renderer.rings,
        ));
    }
    match memory_queries(dev, fd) {
        Ok(m) => report(format!(
            "Memory queries (bytes): VRAM={} visible_VRAM={} GTT={} usage: VRAM={} visible_VRAM={} GTT={}",
            m.vram_size, m.visible_vram_size, m.gtt_size, m.vram_usage, m.visible_vram_usage, m.gtt_usage,
        )),
        Err(why) => report(format!("Memory queries: UNVERIFIED ({why})")),
    }
    for (capability, name, required) in
        [(DRM_CAP_PRIME, "PRIME", DRM_PRIME_CAP_IMPORT), (DRM_CAP_SYNCOBJ, "SYNCOBJ", 1)]
    {
        let mut cap = DrmGetCap { capability, value: 0 };
        call(dev, fd, DRM_IOCTL_GET_CAP, &mut cap).map_err(|e| format!("DRM_IOCTL_GET_CAP ({name}): {e}"))?;
        report(format!("DRM capability {name}: 0x{:x}", cap.value));
        if cap.value & required == 0 {
            return Err(format!("DRM capability {name} is missing the required bit 0x{required:x}"));
        }
    }
    report("Preflight: PASS read-only SGPU/AMDGPU queries only; no allocation or GPU work".into());
    report("Preflight: BLOCKED DMA-BUF import; installed SGPU module provenance and exporter callback pairing are not proven".into());
    report(
        "Preflight: NOT RUN PRIME_FD_TO_HANDLE, GEM_VA, AMDGPU_CTX, AMDGPU_CS, WAIT_CS, syncobj fence operations, or cache-coherency tests".into(),
    );
    report("Preflight: 3D execution remains blocked for S22; keep gpu=2d and takeover=false".into());
    Ok(())
}

/// Read device and ring capabilities without allocation, PRIME, VA mapping, context creation or submission.
pub fn report(node: &str, mut emit: impl FnMut(String)) -> Result<(), String> {
    let facts = onebridges::hw::host_read("", "").map_err(|e| format!("read host identity: {e}"))?;
    if !matches_profile(&facts) {
        return Err("SM-S901B / r0s / s5e9925 host identity not confirmed".into());
    }
    if !matches!(node, "/dev/dri/renderD128" | "/dev/dri/renderD129") {
        return Err("expected /dev/dri/renderD128 or /dev/dri/renderD129".into());
    }
    let fd = System.open(node).map_err(|e| format!("open {node}: {e}"))?;
    let metadata = std::fs::metadata(format!("/proc/self/fd/{}", fd.as_raw_fd()))
        .map_err(|e| format!("{node}: read opened device metadata: {e}"))?;
    let dev = metadata.rdev();
    let (major, minor) = (libc::major(dev), libc::minor(dev));
    if !metadata.file_type().is_char_device() || major != 226 || !(128..=129).contains(&minor) {
        return Err(format!("{node}: expected a DRM render device"));
    }
    let binding = std::fs::canonicalize(format!("/sys/dev/char/{major}:{minor}/device"))
        .map_err(|e| format!("{node}: resolve device binding: {e}"))?;
    if binding.file_name().and_then(|name| name.to_str()) != Some(PLATFORM_DEVICE) {
        return Err(format!("{node}: bound to {}, expected {PLATFORM_DEVICE}", binding.display()));
    }
    emit(format!("{node}: SGPU platform device {}", binding.display()));
    query(&System, fd.as_raw_fd(), &mut emit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_requires_model_board_and_soc() {
        let facts = HostFacts {
            model: "SM-S901B".into(),
            device: "r0s".into(),
            platform: "s5e9925".into(),
            ..Default::default()
        };
        assert!(matches_profile(&facts));
        assert!(!matches_profile(&HostFacts { device: "r0q".into(), ..facts.clone() }));
        assert!(!matches_profile(&HostFacts { model: "SM-S906B".into(), ..facts.clone() }));
        assert!(!matches_profile(&HostFacts { platform: "taro".into(), ..facts }));
    }

    #[test]
    fn universal9925_is_an_accepted_s22_platform_identity() {
        let facts = HostFacts {
            model: "SM-S901B".into(),
            device: "r0s".into(),
            platform: "universal9925".into(),
            ..Default::default()
        };
        assert!(matches_profile(&facts));
    }

    #[test]
    fn s22_hardware_profile_is_vangogh_lite_not_xclipse_540() {
        let device = InfoDevice {
            device_id: 0x73a0,
            family: AMDGPU_FAMILY_VANGOGH_LITE,
            chip_rev: 0x600201,
            external_rev: 0x80,
            cu_active_number: 6,
            virtual_address_offset: 0x0800_0000,
            virtual_address_max: 0x0000_8000_0000_0000,
            high_va_offset: 0xffff_8000_0000_0000,
            high_va_max: 0xffff_ffff_f800_0000,
            virtual_address_alignment: 4096,
            gart_page_size: 4096,
            ..Default::default()
        };
        let gfx = InfoHwIp {
            hw_ip_version_major: 10,
            hw_ip_version_minor: 0,
            ip_discovery_version: 0,
            capabilities_flags: 0,
            ib_start_alignment: 32,
            ib_size_alignment: 32,
            available_rings: 0xf,
        };
        assert_eq!(S22_VANGOGH_LITE.platform, "universal9925");
        assert_eq!(AMDGPU_FAMILY_XCLIPSE, 147);
        assert_eq!(AMDGPU_FAMILY_VANGOGH_LITE, 144);
        assert!(matches_drm_version([3, 40, 0]));
        assert!(!matches_drm_version([3, 49, 0]));
        assert!(matches_hardware_profile(&device, &gfx));
        assert!(matches_renderer_profile(0x142, &[(AMDGPU_HW_IP_GFX, 4), (AMDGPU_HW_IP_COMPUTE, 3)]));
        assert!(!matches_renderer_profile(0x142, &[(AMDGPU_HW_IP_GFX, 4)]));
        assert!(!matches_renderer_profile(0x143, &[(AMDGPU_HW_IP_GFX, 4), (AMDGPU_HW_IP_COMPUTE, 3)]));
        assert!(!matches_hardware_profile(&InfoDevice { family: AMDGPU_FAMILY_XCLIPSE, ..device }, &gfx));
        assert!(!matches_hardware_profile(&device, &InfoHwIp { hw_ip_version_major: 11, ..gfx }));
        assert!(!matches_hardware_profile(&device, &InfoHwIp { available_rings: 0x7, ..gfx }));
    }
}
