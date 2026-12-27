// SPDX-License-Identifier: MIT
//! HIDL 1.x transport for the Wi-Fi supplicant. Methods shared with the AIDL backend are exposed through
//! `super::Supplicant`; callback messages are translated to the existing `SupEvent` state machine.

use super::super::proto::OwJoin;
use super::{plan_join, Shared, Status, SupEvent, DEATH_COOKIE, GC_CCMP, GC_TKIP, KM_NONE, KM_OWE, PC_CCMP, PC_TKIP};
use crate::hal::binder::{self, Binder, Commands, Handler, Incoming, Looper};
use crate::hal::hidl::{self, HidlParcel, HidlReader};
use crate::{br_error, br_info};
use std::ffi::{CStr, CString};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub(super) const SUP_SERVICE_HIDL: &str = "android.hardware.wifi.supplicant@1.4::ISupplicant/default";
const SUP_IFACE_10: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicant";
const SUP_IFACE_BASE_10: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantIface";
const SUP_NETWORK_BASE_10: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantNetwork";
const SUP_STA_IFACE_10: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaIface";
const SUP_STA_NETWORK_10: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaNetwork";
const SUP_STA_NETWORK_12: &CStr = c"android.hardware.wifi.supplicant@1.2::ISupplicantStaNetwork";
const SUP_STA_CALLBACK_10: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaIfaceCallback";
const HIDL_MANAGER: &CStr = c"android.hidl.manager@1.0::IServiceManager";
const HIDL_BASE: &CStr = c"android.hidl.base@1.0::IBase";
const CALLBACK_OBJECT: u64 = 0x4f57_4843; // "OWHC"
const HIDL_DEATH_COOKIE: u64 = DEATH_COOKIE;

// Transaction codes in ISupplicant 1.0, ISupplicantIface 1.0 and ISupplicantStaIface 1.0.
const SM_GET: u32 = 1;
const SUP_GET_INTERFACE: u32 = 1;
const IFACE_ADD_NETWORK: u32 = 3;
const IFACE_REMOVE_NETWORK: u32 = 4;
const IFACE_LIST_NETWORKS: u32 = 6;
const STA_REGISTER_CALLBACK: u32 = 14;
const STA_DISCONNECT: u32 = 17;
const STA_GET_MAC_ADDRESS: u32 = 24;
// Transaction codes in ISupplicantNetwork and ISupplicantStaNetwork 1.0 (including the three inherited calls).
const NET_GET_ID: u32 = 1;
const NET_SET_SSID: u32 = 5;
const NET_SET_BSSID: u32 = 6;
const NET_SET_SCAN_SSID: u32 = 7;
const NET_SET_KEY_MGMT: u32 = 8;
const NET_SET_PROTO: u32 = 9;
const NET_SET_GROUP_CIPHER: u32 = 11;
const NET_SET_PAIRWISE_CIPHER: u32 = 12;
const NET_SET_PSK_PASSPHRASE: u32 = 13;
const NET_SET_PSK: u32 = 14;
const NET_SET_REQUIRE_PMF: u32 = 17;
const NET_SELECT: u32 = 66;
// Appended ISupplicantStaNetwork 1.2 methods: 1.1 uses 73-74; setKeyMgmt_1_2 is 75 and setSaePassword 87.
const NET_SET_KEY_MGMT_12: u32 = 75;
const NET_SET_SAE_PASSWORD_12: u32 = 87;
// ISupplicantStaIfaceCallback 1.0 method order.
const CB_STATE_CHANGED: u32 = 3;
const CB_DISCONNECTED: u32 = 8;
const CB_ASSOCIATION_REJECTED: u32 = 9;
const CB_AUTHENTICATION_TIMEOUT: u32 = 10;

const VERSIONS: [(&CStr, i32); 5] = [
    (c"android.hardware.wifi.supplicant@1.4::ISupplicant", 14),
    (c"android.hardware.wifi.supplicant@1.3::ISupplicant", 13),
    (c"android.hardware.wifi.supplicant@1.2::ISupplicant", 12),
    (c"android.hardware.wifi.supplicant@1.1::ISupplicant", 11),
    (c"android.hardware.wifi.supplicant@1.0::ISupplicant", 10),
];

struct CallbackHandler {
    shared: Arc<Shared>,
}

fn callback_event(code: u32, r: &mut HidlReader<'_>) -> Result<Option<SupEvent>, i32> {
    let mut event = SupEvent::default();
    match code {
        CB_STATE_CHANGED => {
            event.state = r.u32() as i32;
            event.bssid = r.fixed_bytes::<6>().ok_or(-libc::EPROTO)?;
            event.id = r.u32() as i32;
            let _ssid = r.bytes().ok_or(-libc::EPROTO)?;
        }
        CB_DISCONNECTED => {
            event.bssid = r.fixed_bytes::<6>().ok_or(-libc::EPROTO)?;
            event.local = r.bool();
            event.code = r.u32();
        }
        CB_ASSOCIATION_REJECTED => {
            event.bssid = r.fixed_bytes::<6>().ok_or(-libc::EPROTO)?;
            event.code = r.u32();
            event.timed_out = r.bool();
        }
        CB_AUTHENTICATION_TIMEOUT => event.bssid = r.fixed_bytes::<6>().ok_or(-libc::EPROTO)?,
        _ => return Ok(None),
    }
    if r.is_bad() {
        return Err(-libc::EPROTO);
    }
    event.kind = code;
    Ok(Some(event))
}

impl Handler for CallbackHandler {
    fn transaction(&self, tr: Incoming<'_>) {
        let code = tr.code();
        let answer = {
            let (data, offsets) = tr.parts();
            // SAFETY: the incoming HIDL parcel remains mapped until the Incoming is finished.
            let mut r = unsafe { HidlReader::new(data, offsets) };
            let token = r.token();
            if code < 0x0f00_0000 {
                if token != Some(SUP_STA_CALLBACK_10) {
                    Err(hidl::UNKNOWN_TRANSACTION)
                } else {
                    callback_event(code, &mut r).map(|event| {
                        if let Some(event) = event {
                            self.shared.callback(&event);
                        }
                        None
                    })
                }
            } else if token != Some(HIDL_BASE) {
                Err(hidl::UNKNOWN_TRANSACTION)
            } else {
                let mut reply = HidlParcel::new();
                reply.put_i32(0); // Status::ok()
                match code {
                    hidl::INTERFACE_CHAIN => {
                        reply.put_string_vec(&[SUP_STA_CALLBACK_10, HIDL_BASE]);
                        Ok(Some(reply))
                    }
                    hidl::INTERFACE_DESCRIPTOR => {
                        reply.put_string(SUP_STA_CALLBACK_10);
                        Ok(Some(reply))
                    }
                    hidl::GET_HASH_CHAIN => {
                        reply.put_empty_vec();
                        Ok(Some(reply))
                    }
                    hidl::GET_DEBUG_INFO => {
                        reply.put_struct(&[u64::from(u32::MAX), 0, 1]);
                        Ok(Some(reply))
                    }
                    hidl::PING | hidl::SET_HAL_INSTRUMENTATION | hidl::NOTIFY_SYSPROPS_CHANGED | hidl::DEBUG => {
                        Ok(Some(reply))
                    }
                    _ => Err(hidl::UNKNOWN_TRANSACTION),
                }
            }
        };
        match answer {
            Ok(Some(reply)) => tr.finish(Ok(&reply)),
            Ok(None) if tr.one_way() => tr.finish(Ok(&HidlParcel::new())),
            Ok(None) => {
                let mut reply = HidlParcel::new();
                reply.put_i32(0);
                tr.finish(Ok(&reply));
            }
            Err(rc) => tr.finish(Err(rc)),
        }
    }

    fn dead(&self, cookie: u64) {
        if cookie == HIDL_DEATH_COOKIE {
            self.shared.death(DEATH_COOKIE);
        }
    }
}

/// A checked HIDL status struct (`SupplicantStatus { code, debugMessage }`).
fn status(r: &mut HidlReader<'_>) -> Result<(), i32> {
    let code = r.u32();
    let _debug = r.string(1024).ok_or(-libc::EPROTO)?;
    if r.is_bad() {
        return Err(-libc::EPROTO);
    }
    if code == 0 {
        Ok(())
    } else {
        Err(-libc::EREMOTEIO)
    }
}

pub(super) struct HidlSupplicant {
    binder: Arc<Binder>,
    handler: Arc<CallbackHandler>,
    _looper: Looper,
    shared: Arc<Shared>,
    ifname: String,
    version: i32,
    service: Option<u32>,
    iface: Option<u32>,
    network: Option<u32>,
    network_id: i32,
    pinned: bool,
}

impl HidlSupplicant {
    pub fn open(ifname: &str, wait_ms: u32, shared: Arc<Shared>) -> Option<Self> {
        let path = Binder::path_from_env("ONEIOS_HWBINDER", "/dev/hwbinder");
        let binder = Arc::new(
            Binder::open(Path::new(&path))
                .inspect_err(|e| br_error!("wifi: supplicant HIDL: {path}: {}", binder::strerror(e.errno())))
                .ok()?,
        );
        let handler = Arc::new(CallbackHandler { shared: shared.clone() });
        let looper = Looper::start(binder.clone(), handler.clone())
            .inspect_err(|e| br_error!("wifi: supplicant HIDL: cannot start binder callback looper: {e}"))
            .ok()?;
        let mut client = HidlSupplicant {
            binder,
            handler,
            _looper: looper,
            shared,
            ifname: if ifname.is_empty() { "wlan0".into() } else { ifname.chars().take(15).collect() },
            version: 0,
            service: None,
            iface: None,
            network: None,
            network_id: 0,
            pinned: false,
        };
        client.connect(wait_ms).ok()?;
        Some(client)
    }

    pub fn version(&self) -> i32 {
        self.version
    }

    fn call<T>(
        &self,
        handle: u32,
        code: u32,
        parcel: &HidlParcel<'_>,
        parse: impl FnOnce(&mut HidlReader<'_>) -> Result<T, i32>,
    ) -> Result<T, i32> {
        let reply = self.binder.transact(handle, code, parcel, &*self.handler)?;
        if let Some(status) = reply.status_code() {
            return Err(if status == 0 { -libc::EIO } else { status });
        }
        let (data, offsets) = reply.parts();
        // SAFETY: the HIDL reply is mapped until `reply` drops at the end of this call.
        let mut r = unsafe { HidlReader::new(data, offsets) };
        if r.i32() != 0 || r.is_bad() {
            return Err(-libc::EPROTO);
        }
        parse(&mut r)
    }

    fn acquire(&self, handle: u32) -> Result<u32, i32> {
        self.binder.write_cmds(&Commands::new().acquire(handle))?;
        Ok(handle)
    }

    fn find(&self) -> Result<(u32, i32), i32> {
        let mut last = -libc::ENOENT;
        for (descriptor, version) in VERSIONS {
            let mut p = HidlParcel::new();
            p.put_token(HIDL_MANAGER);
            p.put_string(descriptor);
            p.put_string(c"default");
            let service = self.call(0, SM_GET, &p, |r| {
                let handle = r.handle().ok_or(-libc::ENOENT)?;
                self.acquire(handle)
            });
            match service {
                Ok(handle) => return Ok((handle, version)),
                Err(rc) => last = rc,
            }
        }
        Err(last)
    }

    fn get_iface(&self, service: u32) -> Result<u32, i32> {
        let mut p = HidlParcel::new();
        p.put_token(SUP_IFACE_10);
        p.put_u32(0); // IfaceType::STA
        let name = CString::new(self.ifname.as_bytes()).map_err(|_| -libc::EINVAL)?;
        p.put_string(name.as_c_str());
        self.call(service, SUP_GET_INTERFACE, &p, |r| {
            status(r)?;
            let handle = r.handle().ok_or(-libc::ENODEV)?;
            self.acquire(handle)
        })
    }

    fn connect(&mut self, wait_ms: u32) -> Result<(), i32> {
        let deadline = std::time::Instant::now() + Duration::from_millis(wait_ms as u64);
        let (service, version) = loop {
            match self.find() {
                Ok(found) => break found,
                Err(rc) if rc == -libc::ENOENT && std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(rc) => {
                    br_error!(
                        "wifi: supplicant HIDL: no ISupplicant/default from hwservicemanager: {}{}",
                        binder::strerror(rc),
                        if rc == -libc::ENOENT {
                            " (not registered, or SELinux denies find to this domain)"
                        } else {
                            ""
                        }
                    );
                    return Err(rc);
                }
            }
        };
        self.service = Some(service);
        self.version = version;
        self.binder.write_cmds(&Commands::new().watch(service, HIDL_DEATH_COOKIE))?;
        let iface = self.get_iface(service).inspect_err(|rc| {
            br_error!("wifi: supplicant HIDL: no station interface {}: {}", self.ifname, binder::strerror(*rc));
        })?;
        self.iface = Some(iface);
        if self.shared.events.is_some() {
            let mut p = HidlParcel::new();
            p.put_token(SUP_STA_IFACE_10);
            p.put_binder(CALLBACK_OBJECT, CALLBACK_OBJECT);
            self.call(iface, STA_REGISTER_CALLBACK, &p, |r| status(r))?;
            let mut p = HidlParcel::new();
            p.put_token(SUP_STA_IFACE_10);
            self.call(iface, STA_DISCONNECT, &p, |r| status(r)).ok();
            self.remove_networks(iface);
            self.shared.lock().dead = false;
        }
        br_info!("wifi: supplicant HIDL: ISupplicant 1.{} station interface {}", version % 10, self.ifname);
        Ok(())
    }

    fn remove_networks(&self, iface: u32) {
        let mut p = HidlParcel::new();
        p.put_token(SUP_IFACE_BASE_10);
        let Ok(ids) = self.call(iface, IFACE_LIST_NETWORKS, &p, |r| {
            status(r)?;
            r.u32_vec(32).ok_or(-libc::EPROTO)
        }) else {
            return;
        };
        for id in ids {
            let mut p = HidlParcel::new();
            p.put_token(SUP_IFACE_BASE_10);
            p.put_u32(id);
            let _ = self.call(iface, IFACE_REMOVE_NETWORK, &p, status);
        }
    }

    fn is_dead(&self) -> bool {
        self.shared.lock().dead
    }

    fn add_network(&self, iface: u32) -> Result<(u32, i32), i32> {
        let mut p = HidlParcel::new();
        p.put_token(SUP_IFACE_BASE_10);
        let network = self.call(iface, IFACE_ADD_NETWORK, &p, |r| {
            status(r)?;
            self.acquire(r.handle().ok_or(-libc::ENODEV)?)
        })?;
        let mut p = HidlParcel::new();
        p.put_token(SUP_NETWORK_BASE_10);
        let id = self.call(network, NET_GET_ID, &p, |r| {
            status(r)?;
            Ok(r.u32() as i32)
        })?;
        Ok((network, id))
    }

    fn remove_network(&mut self) {
        if let (Some(iface), Some(network)) = (self.iface, self.network.take()) {
            if self.pinned {
                let mut p = HidlParcel::new();
                p.put_token(SUP_STA_NETWORK_10);
                p.put_fixed_bytes(&[0; 6]); // no BSSID pin
                let _ = self.call(network, NET_SET_BSSID, &p, status);
                self.pinned = false;
            }
            let mut p = HidlParcel::new();
            p.put_token(SUP_IFACE_BASE_10);
            p.put_u32(self.network_id as u32);
            let _ = self.call(iface, IFACE_REMOVE_NETWORK, &p, status);
            self.binder.release(network);
        }
    }

    pub fn leave(&mut self) -> Result<(), i32> {
        {
            let mut state = self.shared.lock();
            state.joining = false;
            state.joined = false;
        }
        let Some(iface) = self.iface else { return Err(-libc::ENODEV) };
        if self.is_dead() {
            return Err(-libc::ENODEV);
        }
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_IFACE_10);
        let result = self.call(iface, STA_DISCONNECT, &p, status);
        self.remove_network();
        result
    }

    pub fn join(&mut self, join: &OwJoin, ies: Option<&[u8]>, target: Option<[u8; 6]>) -> Result<(), i32> {
        if self.is_dead() {
            return Err(-libc::ENODEV);
        }
        let seen = ies.map(super::security_parse);
        let plan = plan_join(join, seen.as_ref())?;
        let iface = self.iface.ok_or(-libc::ENODEV)?;
        let _ = self.leave();
        let (network, id) = self.add_network(iface)?;
        self.network = Some(network);
        self.network_id = id;

        let mut rc = self.set_network_bytes(network, NET_SET_SSID, join.ssid());
        if rc.is_ok() {
            let key_code = if self.version >= 12 { NET_SET_KEY_MGMT_12 } else { NET_SET_KEY_MGMT };
            rc = self.set_network_u32(network, key_code, plan.key_mgmt);
        }
        if rc.is_ok() && plan.proto != 0 {
            rc = self.set_network_u32(network, NET_SET_PROTO, plan.proto);
        }
        if rc.is_ok() && plan.pairwise != 0 {
            rc = self.set_network_u32(network, NET_SET_PAIRWISE_CIPHER, plan.pairwise & (PC_TKIP | PC_CCMP));
        }
        if rc.is_ok() && plan.group != 0 {
            rc = self.set_network_u32(network, NET_SET_GROUP_CIPHER, plan.group & (GC_TKIP | GC_CCMP));
        }
        if rc.is_ok() && plan.set_pmf {
            rc = self.set_network_bool(network, NET_SET_REQUIRE_PMF, plan.require_pmf);
        }
        if rc.is_ok() && plan.scan_ssid {
            rc = self.set_network_bool(network, NET_SET_SCAN_SSID, true);
        }
        if rc.is_ok() && plan.psk_passphrase {
            rc = self.set_network_secret(network, NET_SET_PSK_PASSPHRASE, join.key());
        }
        if rc.is_ok() && plan.sae_password {
            if self.version < 12 {
                rc = Err(-libc::ENOTSUP);
            } else {
                rc = self.set_network_secret_v12(network, NET_SET_SAE_PASSWORD_12, join.key());
            }
        }
        if rc.is_ok() && plan.psk_raw {
            rc = self.set_network_fixed(network, NET_SET_PSK, &join.key()[..32]);
        }
        if rc.is_ok() {
            if let Some(bssid) = target.filter(|m| *m != [0; 6] && m[0] & 1 == 0) {
                rc = self.set_network_bssid(network, bssid);
                self.pinned = rc.is_ok();
            }
        }
        if rc.is_ok() {
            {
                let mut state = self.shared.lock();
                state.start_selection();
                state.keyed = plan.key_mgmt != KM_NONE && plan.key_mgmt != KM_OWE;
            }
            let mut p = HidlParcel::new();
            p.put_token(SUP_STA_NETWORK_10);
            rc = self.call(network, NET_SELECT, &p, status);
        }
        if let Err(rc) = rc {
            self.shared.lock().joining = false;
            self.remove_network();
            return Err(rc);
        }
        br_info!("wifi: join: network {} in the supplicant, {}: selected", self.network_id, plan.kind);
        Ok(())
    }

    fn set_network_u32(&self, handle: u32, code: u32, value: u32) -> Result<(), i32> {
        let token = if code == NET_SET_KEY_MGMT_12 { SUP_STA_NETWORK_12 } else { SUP_STA_NETWORK_10 };
        let mut p = HidlParcel::new();
        p.put_token(token);
        p.put_u32(value);
        self.call(handle, code, &p, status)
    }

    fn set_network_bool(&self, handle: u32, code: u32, value: bool) -> Result<(), i32> {
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_NETWORK_10);
        p.put_bool(value);
        self.call(handle, code, &p, status)
    }

    fn set_network_bytes(&self, handle: u32, code: u32, bytes: &[u8]) -> Result<(), i32> {
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_NETWORK_10);
        p.put_bytes(bytes);
        self.call(handle, code, &p, status)
    }

    fn set_network_fixed(&self, handle: u32, code: u32, bytes: &[u8]) -> Result<(), i32> {
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_NETWORK_10);
        p.put_fixed_bytes(bytes);
        self.call(handle, code, &p, status)
    }

    fn set_network_secret(&self, handle: u32, code: u32, bytes: &[u8]) -> Result<(), i32> {
        let text = CString::new(String::from_utf8_lossy(bytes).as_bytes()).map_err(|_| -libc::EINVAL)?;
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_NETWORK_10);
        p.put_string(&text);
        let result = self.call(handle, code, &p, status);
        p.clear();
        let mut secret = text.into_bytes_with_nul();
        secret.fill(0);
        Ok(result?)
    }

    fn set_network_secret_v12(&self, handle: u32, code: u32, bytes: &[u8]) -> Result<(), i32> {
        let text = CString::new(String::from_utf8_lossy(bytes).as_bytes()).map_err(|_| -libc::EINVAL)?;
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_NETWORK_12);
        p.put_string(&text);
        let result = self.call(handle, code, &p, status);
        p.clear();
        let mut secret = text.into_bytes_with_nul();
        secret.fill(0);
        Ok(result?)
    }

    fn set_network_bssid(&self, handle: u32, bssid: [u8; 6]) -> Result<(), i32> {
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_NETWORK_10);
        p.put_fixed_bytes(&bssid);
        self.call(handle, NET_SET_BSSID, &p, status)
    }

    pub fn release_bssid(&mut self) -> Result<(), i32> {
        if !self.pinned {
            return Ok(());
        }
        let Some(network) = self.network else { return Ok(()) };
        self.set_network_bssid(network, [0; 6])?;
        self.pinned = false;
        Ok(())
    }

    pub fn try_unpin_and_reselect(&mut self) -> bool {
        if !self.pinned || !self.shared.lock().can_reselect() {
            return false;
        }
        if self.release_bssid().is_err() {
            return false;
        }
        {
            let mut state = self.shared.lock();
            if !state.can_reselect() {
                return false;
            }
            state.start_selection();
        }
        let Some(network) = self.network else { return false };
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_NETWORK_10);
        self.call(network, NET_SELECT, &p, status).is_ok()
    }

    pub fn frequency(&self) -> u32 {
        self.shared.lock().frequency.max(0) as u32
    }

    pub fn status(&self, max: usize) -> Result<Status, i32> {
        let iface = self.iface.ok_or(-libc::ENODEV)?;
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_IFACE_10);
        let mac = self.call(iface, STA_GET_MAC_ADDRESS, &p, |r| {
            status(r)?;
            r.fixed_bytes::<6>().ok_or(-libc::EPROTO)
        })?;
        let mut p = HidlParcel::new();
        p.put_token(SUP_IFACE_BASE_10);
        let networks = self.call(iface, IFACE_LIST_NETWORKS, &p, |r| {
            status(r)?;
            r.u32_vec(max.min(32)).ok_or(-libc::EPROTO).map(|ids| ids.into_iter().map(|id| id as i32).collect())
        })?;
        Ok(Status { mac, networks, poll: [0; 5], poll_available: false })
    }
}

impl Drop for HidlSupplicant {
    fn drop(&mut self) {
        if self.shared.events.is_some() && !self.is_dead() {
            let _ = self.leave();
        }
        self.shared.quiet.store(true, std::sync::atomic::Ordering::Relaxed);
        self.remove_network();
        for handle in [self.iface.take(), self.service.take()].into_iter().flatten() {
            self.binder.release(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hidl_reply_payload<'a>(p: &'a HidlParcel<'_>) -> HidlReader<'a> {
        p.reader()
    }

    #[test]
    fn hwbinder_service_lookup_uses_hidl_manager_and_default_instance() {
        let mut p = HidlParcel::new();
        p.put_token(HIDL_MANAGER);
        p.put_string(VERSIONS[0].0);
        p.put_string(c"default");
        assert_eq!(p.reader().token(), Some(HIDL_MANAGER));
        assert_eq!(p.object_offsets().len(), 4);
        assert_eq!(VERSIONS[0].1, 14);
        assert_eq!(VERSIONS[4].1, 10);
    }

    #[test]
    fn hidl_station_network_join_parcels_use_v1_0_and_v1_2_tokens() {
        let mut ssid = HidlParcel::new();
        ssid.put_token(SUP_STA_NETWORK_10);
        ssid.put_bytes(b"network");
        let mut r = hidl_reply_payload(&ssid);
        assert_eq!(r.token(), Some(SUP_STA_NETWORK_10));
        assert_eq!(r.bytes(), Some(b"network".as_slice()));
        assert_eq!(NET_SET_KEY_MGMT_12, 75);
        assert_eq!(NET_SET_SAE_PASSWORD_12, 87);
        let name = CString::new("wlan0").unwrap();
        let mut p = HidlParcel::new();
        p.put_token(SUP_IFACE_10);
        p.put_u32(0); // STA
        p.put_string(name.as_c_str());
        let mut r = p.reader();
        assert_eq!(r.token(), Some(SUP_IFACE_10));
        assert_eq!(r.u32(), 0);
        assert_eq!(r.string(15).as_deref(), Some("wlan0"));
    }

    #[test]
    fn association_callbacks_decode_and_reject_malformed_payloads() {
        let bssid = [2, 3, 4, 5, 6, 7];
        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_CALLBACK_10);
        p.put_u32(9);
        p.put_fixed_bytes(&bssid);
        p.put_u32(7);
        p.put_bytes(b"guest");
        let mut r = p.reader();
        assert_eq!(r.token(), Some(SUP_STA_CALLBACK_10));
        let event = callback_event(CB_STATE_CHANGED, &mut r).unwrap().unwrap();
        assert_eq!(event.state, 9);
        assert_eq!(event.id, 7);
        assert_eq!(event.bssid, bssid);

        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_CALLBACK_10);
        p.put_fixed_bytes(&bssid);
        p.put_u32(15);
        p.put_bool(false);
        let mut r = p.reader();
        assert_eq!(r.token(), Some(SUP_STA_CALLBACK_10));
        let event = callback_event(CB_ASSOCIATION_REJECTED, &mut r).unwrap().unwrap();
        assert_eq!(event.code, 15);
        assert!(!event.timed_out);

        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_CALLBACK_10);
        p.put_fixed_bytes(&bssid);
        p.put_bool(true);
        p.put_u32(3);
        let mut r = p.reader();
        assert_eq!(r.token(), Some(SUP_STA_CALLBACK_10));
        let event = callback_event(CB_DISCONNECTED, &mut r).unwrap().unwrap();
        assert!(event.local);
        assert_eq!(event.code, 3);

        let mut p = HidlParcel::new();
        p.put_token(SUP_STA_CALLBACK_10);
        p.put_fixed_bytes(&bssid);
        let mut r = p.reader();
        assert_eq!(r.token(), Some(SUP_STA_CALLBACK_10));
        assert_eq!(callback_event(CB_AUTHENTICATION_TIMEOUT, &mut r).unwrap().unwrap().kind, CB_AUTHENTICATION_TIMEOUT);

        let malformed = [0u8; 4];
        // SAFETY: this test intentionally supplies a truncated parcel to the decoder.
        let mut bad = unsafe { HidlReader::new(&malformed, &[]) };
        assert_eq!(callback_event(CB_AUTHENTICATION_TIMEOUT, &mut bad), Err(-libc::EPROTO));
    }
}
