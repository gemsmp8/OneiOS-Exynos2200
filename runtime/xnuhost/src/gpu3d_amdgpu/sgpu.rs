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

fn matches_profile(f: &HostFacts) -> bool {
    f.model.eq_ignore_ascii_case("SM-S901B")
        && f.device.eq_ignore_ascii_case("r0s")
        && [f.soc_model.as_str(), f.platform.as_str()].iter().any(|s| s.eq_ignore_ascii_case("s5e9925"))
}

/// Protect the host even when Android properties are incomplete or a different profile was explicitly selected.
pub fn execution_blocked() -> bool {
    std::path::Path::new("/sys/devices/platform/16e00000.sgpu").exists()
        || onebridges::hw::host_read("", "").is_ok_and(|f| {
            f.model.eq_ignore_ascii_case("SM-S901B")
                || f.device.eq_ignore_ascii_case("r0s")
                || f.soc_model.eq_ignore_ascii_case("s5e9925")
                || f.platform.eq_ignore_ascii_case("s5e9925")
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

fn query(dev: &dyn Dev, fd: std::os::fd::RawFd, report: &mut impl FnMut(String)) -> Result<(), String> {
    let (name, [major, minor, patch]) = driver(dev, fd).map_err(|e| format!("DRM_IOCTL_VERSION: {e}"))?;
    if name != "amdgpu" {
        return Err(format!("DRM_IOCTL_VERSION reports {name}, expected amdgpu"));
    }
    report(format!("SGPU DRM identity: {name} {major}.{minor}.{patch}"));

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
}
