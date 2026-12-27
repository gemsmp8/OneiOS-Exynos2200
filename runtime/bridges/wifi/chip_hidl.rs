// SPDX-License-Identifier: MIT
//! HIDL 1.5 Wi-Fi chip access for devices without the stable-AIDL IWifi service.
//!
//! The 1.5 service is found through hwservicemanager on /dev/hwbinder. The control methods used here are the
//! inherited android.hardware.wifi@1.0::IWifi calls (isStarted/start/stop/getChipIds/getChip) and
//! android.hardware.wifi@1.0::IWifiChip's getStaIfaceNames/createStaIface methods. HIDL's interface token names the
//! interface that introduced each method, even when the registered implementation is 1.5.

use crate::hal::binder::{self, Binder, NoObjects};
use crate::hal::hidl::{HidlParcel, HidlReader};
use std::ffi::CStr;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const SERVICE_MANAGER: &CStr = c"android.hidl.manager@1.0::IServiceManager";
const WIFI_15: &CStr = c"android.hardware.wifi@1.5::IWifi";
const WIFI_10: &CStr = c"android.hardware.wifi@1.0::IWifi";
const CHIP_10: &CStr = c"android.hardware.wifi@1.0::IWifiChip";
const DEFAULT: &CStr = c"default";

const SM_GET: u32 = 1;
const WIFI_IS_STARTED: u32 = 2;
const WIFI_START: u32 = 3;
const WIFI_STOP: u32 = 4;
const WIFI_GET_CHIP_IDS: u32 = 5;
const WIFI_GET_CHIP: u32 = 6;
const CHIP_CREATE_STA_IFACE: u32 = 22;
const CHIP_GET_STA_IFACE_NAMES: u32 = 23;
pub const HIDL_VERSION: i32 = 15;
const MAX_CHIPS: usize = 16;
const MAX_IFACES: usize = 16;
const MAX_IFNAME: usize = 32;
const POLL_MS: u64 = 200;

/// A read-only view of the HIDL chip.
pub struct Status {
    pub started: bool,
    pub interfaces: Vec<String>,
}

impl Status {
    pub fn text(&self) -> String {
        format!(
            "HIDL IWifi 1.5: {}, station interface(s): {}",
            if self.started { "started" } else { "stopped" },
            if self.interfaces.is_empty() { "none".to_owned() } else { self.interfaces.join(", ") }
        )
    }
}

fn lock_session() -> MutexGuard<'static, Option<Session>> {
    static SESSION: Mutex<Option<Session>> = Mutex::new(None);
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Session {
    wifi: Wifi,
    started_here: bool,
}

/// A connected HIDL 1.5 IWifi service. The service handle is held until drop.
struct Wifi {
    binder: Binder,
    service: u32,
}

impl Wifi {
    fn open(wait_ms: u32) -> Result<Self, String> {
        let path = Binder::path_from_env("ONEIOS_HWBINDER", "/dev/hwbinder");
        let binder = Binder::open(Path::new(&path)).map_err(|e| format!("{path}: {}", binder::strerror(e.errno())))?;
        let service = Self::find(&binder, wait_ms)?;
        Ok(Wifi { binder, service })
    }

    fn transact<F>(&self, handle: u32, code: u32, parcel: &HidlParcel<'_>, decode: F) -> Result<(), i32>
    where
        F: FnOnce(&mut HidlReader<'_>) -> Result<(), i32>,
    {
        let reply = self.binder.transact(handle, code, parcel, &NoObjects)?;
        if let Some(status) = reply.status_code() {
            return Err(if status != 0 { status } else { -libc::EIO });
        }
        let (data, offsets) = reply.parts();
        // SAFETY: the reply's buffers remain valid until `reply` is dropped below.
        let mut r = unsafe { HidlReader::new(data, offsets) };
        if r.i32() != 0 || r.is_bad() {
            return Err(-libc::EPROTO);
        }
        decode(&mut r)
    }

    fn find(binder: &Binder, wait_ms: u32) -> Result<u32, String> {
        let mut waited = 0;
        loop {
            let mut p = HidlParcel::new();
            p.put_token(SERVICE_MANAGER);
            p.put_string(WIFI_15);
            p.put_string(DEFAULT);
            let reply = binder
                .transact(0, SM_GET, &p, &NoObjects)
                .map_err(|e| format!("hwservicemanager transaction: {}", binder::strerror(e)))?;
            let found = (|| {
                if let Some(status) = reply.status_code() {
                    return Err(status);
                }
                let (data, offsets) = reply.parts();
                // SAFETY: `reply` owns the incoming binder buffer for this decode.
                let mut r = unsafe { HidlReader::new(data, offsets) };
                if r.i32() != 0 || r.is_bad() {
                    return Err(-libc::EPROTO);
                }
                let service = r.handle().ok_or(-libc::ENOENT)?;
                if r.is_bad() || service == 0 {
                    return Err(-libc::EPROTO);
                }
                binder.acquire(service)?;
                Ok(service)
            })();
            match found {
                Ok(service) => return Ok(service),
                Err(rc) if rc == -libc::ENOENT && waited < wait_ms => {
                    std::thread::sleep(Duration::from_millis(POLL_MS));
                    waited += POLL_MS as u32;
                }
                Err(rc) => {
                    let hint = if rc == -libc::ENOENT {
                        " (not registered, or SELinux denies find to this domain)"
                    } else {
                        ""
                    };
                    return Err(format!(
                        "no android.hardware.wifi@1.5::IWifi/default from hwservicemanager: {}{hint}",
                        binder::strerror(rc)
                    ));
                }
            }
        }
    }

    fn is_started(&self) -> Result<bool, i32> {
        let mut p = HidlParcel::new();
        p.put_token(WIFI_10);
        let mut started = false;
        self.transact(self.service, WIFI_IS_STARTED, &p, |r| {
            started = r.bool();
            if r.is_bad() {
                Err(-libc::EPROTO)
            } else {
                Ok(())
            }
        })?;
        Ok(started)
    }

    fn start(&self) -> Result<(), i32> {
        let mut p = HidlParcel::new();
        p.put_token(WIFI_10);
        self.transact(self.service, WIFI_START, &p, read_wifi_status)
    }

    fn stop(&self) -> Result<(), i32> {
        let mut p = HidlParcel::new();
        p.put_token(WIFI_10);
        self.transact(self.service, WIFI_STOP, &p, read_wifi_status)
    }

    fn chip(&self) -> Result<u32, i32> {
        let mut ids_parcel = HidlParcel::new();
        ids_parcel.put_token(WIFI_10);
        let mut ids = Vec::new();
        self.transact(self.service, WIFI_GET_CHIP_IDS, &ids_parcel, |r| {
            read_wifi_status(r)?;
            ids = r.u32_vec(MAX_CHIPS).ok_or(-libc::EPROTO)?;
            if r.is_bad() {
                Err(-libc::EPROTO)
            } else {
                Ok(())
            }
        })?;
        let id = ids.first().copied().ok_or(-libc::ENOENT)?;

        let mut get_parcel = HidlParcel::new();
        get_parcel.put_token(WIFI_10);
        get_parcel.put_u32(id);
        let mut chip = None;
        let got = self.transact(self.service, WIFI_GET_CHIP, &get_parcel, |r| {
            read_wifi_status(r)?;
            let handle = r.handle().ok_or(-libc::ENOENT)?;
            if handle == 0 {
                return Err(-libc::ENOENT);
            }
            self.binder.acquire(handle)?;
            chip = Some(handle);
            if r.is_bad() {
                Err(-libc::EPROTO)
            } else {
                Ok(())
            }
        });
        if let Err(e) = got {
            if let Some(chip) = chip {
                self.binder.release(chip);
            }
            return Err(e);
        }
        chip.ok_or(-libc::ENOENT)
    }

    fn interfaces(&self) -> Result<Vec<String>, i32> {
        let chip = self.chip()?;
        let result = (|| {
            let mut p = HidlParcel::new();
            p.put_token(CHIP_10);
            let mut names = Vec::new();
            self.transact(chip, CHIP_GET_STA_IFACE_NAMES, &p, |r| {
                read_wifi_status(r)?;
                names = r.string_vec(MAX_IFACES, MAX_IFNAME).ok_or(-libc::EPROTO)?;
                if r.is_bad() {
                    Err(-libc::EPROTO)
                } else {
                    Ok(())
                }
            })?;
            Ok(names)
        })();
        self.binder.release(chip);
        result
    }

    fn create_sta_iface(&self) -> Result<(), i32> {
        let chip = self.chip()?;
        let result = (|| {
            let mut p = HidlParcel::new();
            p.put_token(CHIP_10);
            self.transact(chip, CHIP_CREATE_STA_IFACE, &p, |r| {
                read_wifi_status(r)?;
                // The interface handle is intentionally unused: creation persists on the chip and nl80211 owns it.
                let _ = r.handle().ok_or(-libc::ENOENT)?;
                if r.is_bad() {
                    Err(-libc::EPROTO)
                } else {
                    Ok(())
                }
            })
        })();
        self.binder.release(chip);
        result
    }
}

impl Drop for Wifi {
    fn drop(&mut self) {
        self.binder.release(self.service);
    }
}

fn read_wifi_status(r: &mut HidlReader<'_>) -> Result<(), i32> {
    let code = r.i32();
    let _description = r.string(256).ok_or(-libc::EPROTO)?;
    if r.is_bad() {
        return Err(-libc::EPROTO);
    }
    if code == 0 {
        Ok(())
    } else {
        Err(-libc::EIO)
    }
}

/// Query the HIDL 1.5 service without changing chip state.
pub fn status(wait_ms: u32) -> Result<Status, String> {
    let wifi = Wifi::open(wait_ms)?;
    let started = wifi.is_started().map_err(|e| format!("HIDL IWifi.isStarted: {}", binder::strerror(e)))?;
    let interfaces = if started {
        wifi.interfaces().map_err(|e| format!("HIDL IWifiChip.getStaIfaceNames: {}", binder::strerror(e)))?
    } else {
        Vec::new()
    };
    Ok(Status { started, interfaces })
}

/// Ensure that the named station netdev exists. Stop the chip again only when this session started it.
pub fn ensure(name: &str, wait_ms: u32, present: impl Fn() -> bool) -> bool {
    let mut slot = lock_session();
    if let Some(session) = slot.as_ref() {
        return session.started_here || present();
    }
    let wifi = match Wifi::open(wait_ms.min(8000)) {
        Ok(wifi) => wifi,
        Err(e) => {
            crate::br_error!("wifi: no {name}: {e}");
            return false;
        }
    };
    let mut started_here = false;
    match wifi.is_started() {
        Ok(true) => {}
        Ok(false) => match wifi.start() {
            Ok(()) => started_here = true,
            Err(e) => {
                crate::br_error!("wifi: no {name}: HIDL IWifi.start: {}", binder::strerror(e));
                return false;
            }
        },
        Err(e) => {
            crate::br_error!("wifi: no {name}: HIDL IWifi.isStarted: {}", binder::strerror(e));
            return false;
        }
    }
    let deadline = Instant::now() + Duration::from_millis(wait_ms.min(8000) as u64);
    let mut created = false;
    while !present() && Instant::now() < deadline {
        if !created {
            if let Ok(names) = wifi.interfaces() {
                if names.is_empty() {
                    created = true;
                    if let Err(e) = wifi.create_sta_iface() {
                        crate::br_error!("wifi: HIDL IWifiChip.createStaIface: {}", binder::strerror(e));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(POLL_MS));
    }
    if present() {
        *slot = Some(Session { wifi, started_here });
        if started_here {
            crate::br_info!("wifi: HIDL IWifi 1.5 started for this session; it will be stopped at return");
        }
        true
    } else {
        if started_here {
            let _ = wifi.stop();
        }
        crate::br_error!("wifi: no {name}: HIDL station interface did not appear");
        false
    }
}

/// Stop the chip only when this module started it for the current session.
pub fn give_back() {
    let Some(session) = lock_session().take() else { return };
    if session.started_here {
        match session.wifi.stop() {
            Ok(()) => crate::br_info!("wifi: HIDL IWifi stopped: One UI starts it again when Wi-Fi is on"),
            Err(e) => crate::br_error!("wifi: HIDL IWifi.stop: {}", binder::strerror(e)),
        }
    }
}

/// Stop through HIDL for `wifictl chip stop` without affecting an AIDL service.
pub fn stop(wait_ms: u32) -> Result<(), String> {
    let wifi = Wifi::open(wait_ms)?;
    wifi.stop().map_err(|e| format!("HIDL IWifi.stop: {}", binder::strerror(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_v15_inherits_v10_transaction_codes() {
        assert_eq!((WIFI_IS_STARTED, WIFI_START, WIFI_STOP, WIFI_GET_CHIP_IDS, WIFI_GET_CHIP), (2, 3, 4, 5, 6));
        assert_eq!((CHIP_CREATE_STA_IFACE, CHIP_GET_STA_IFACE_NAMES), (22, 23));
        assert_eq!(HIDL_VERSION, 15);
    }

    #[test]
    fn decodes_wifi_status_and_station_name_results() {
        let mut p = HidlParcel::new();
        p.put_i32(0); // SUCCESS
        p.put_string(c"");
        p.put_string_vec(&[c"wlan0", c"swlan0"]);
        let mut r = p.reader();
        assert_eq!(read_wifi_status(&mut r), Ok(()));
        assert_eq!(r.string_vec(MAX_IFACES, MAX_IFNAME).unwrap(), ["wlan0", "swlan0"]);
        assert!(!r.is_bad());

        let mut p = HidlParcel::new();
        p.put_i32(4); // NOT_AVAILABLE
        p.put_string(c"not started");
        let mut r = p.reader();
        assert!(read_wifi_status(&mut r).is_err());
        assert!(!r.is_bad());
    }
}
