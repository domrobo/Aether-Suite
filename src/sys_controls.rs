//! Native Windows system controls & telemetry:
//! - CoreAudio Master Volume + Active Audio Output Device Enumeration & Switcher (`IPolicyConfig`)
//! - WMI Laptop Brightness + DDC/CI External Desktop Monitor Brightness (`dxva2.dll`)
//! - WinRT Wi-Fi & Bluetooth Radio Toggles (`Windows::Devices::Radios::Radio`)
//! - CPU / RAM / Battery telemetry (`GetSystemTimes`, `GlobalMemoryStatusEx`, `GetSystemPowerStatus`)
//! - Open-Meteo JSON Weather + 3-Day Forecast (with manual city support + `wttr.in` fallback)
//! - Workstation Lock & Sleep (`LockWorkStation`, `SetSuspendState`)

#![allow(dead_code)]

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use serde_json::Value;
use windows::core::{IUnknown, Interface, BSTR, GUID, HRESULT, PCWSTR, VARIANT};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Foundation::{BOOL, FILETIME, HANDLE};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE, ERole,
};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoTaskMemFree, CLSCTX_ALL,
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE, STGM_READ,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SetSuspendState, SYSTEM_POWER_STATUS};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

use crate::smtc::wait_winrt_op;
use crate::win_utils::{enumerate_monitors, from_wide_nul, pwstr_to_string, to_wide};

// --- CoreAudio Master Volume & Output Device Switcher ---

fn with_audio_endpoint<F: FnOnce(&IAudioEndpointVolume)>(f: F) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) else {
            return;
        };
        let Ok(vol): Result<IAudioEndpointVolume, _> = device.Activate(CLSCTX_ALL, None) else {
            return;
        };
        f(&vol);
    }
}

pub fn get_master_volume() -> (i32, bool) {
    let mut pct = 50i32;
    let mut muted = false;
    with_audio_endpoint(|vol| unsafe {
        if let Ok(scalar) = vol.GetMasterVolumeLevelScalar() {
            pct = ((scalar * 100.0).round() as i32).clamp(0, 100);
        }
        if let Ok(m) = vol.GetMute() {
            muted = m.as_bool();
        }
    });
    (pct, muted)
}

pub fn set_master_volume(pct: i32) {
    let scalar = (pct as f32 / 100.0).clamp(0.0, 1.0);
    with_audio_endpoint(|vol| unsafe {
        let ctx = GUID::zeroed();
        let _ = vol.SetMasterVolumeLevelScalar(scalar, &ctx);
        if pct > 0 {
            let _ = vol.SetMute(false, &ctx);
        }
    });
}

pub fn toggle_master_mute() {
    with_audio_endpoint(|vol| unsafe {
        if let Ok(cur) = vol.GetMute() {
            let ctx = GUID::zeroed();
            let _ = vol.SetMute(!cur.as_bool(), &ctx);
        }
    });
}

// Windows Undocumented Standard IPolicyConfig COM interface for switching default audio output
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

unsafe fn set_default_audio_endpoint_com(device_id_wide: PCWSTR) -> bool {
    let Ok(unk): Result<IUnknown, _> = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)
    else {
        return false;
    };
    let mut raw_pc: *mut c_void = null_mut();
    let hr = unk.query(&IID_POLICY_CONFIG, &mut raw_pc);
    if hr.is_err() || raw_pc.is_null() {
        return false;
    }
    // COM vtable: 0=QI, 1=AddRef, 2=Release, 3..=12=PolicyConfig methods, 13=SetDefaultEndpoint
    let vtbl = *(raw_pc as *const *const usize);
    let set_def: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT =
        std::mem::transmute(*vtbl.add(13));
    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
        std::mem::transmute(*vtbl.add(2));
    let _ = set_def(raw_pc, device_id_wide, eConsole);
    let _ = set_def(raw_pc, device_id_wide, eMultimedia);
    let _ = set_def(raw_pc, device_id_wide, eCommunications);
    let _ = release(raw_pc);
    true
}

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

fn read_device_friendly_name(dev: &IMMDevice) -> String {
    unsafe {
        if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
            if let Ok(pv) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) {
                let s = pv.to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    "Аудіовихід".to_string()
}

pub fn shorten_audio_name(full: &str) -> String {
    // Strip parenthetical driver suffix e.g. "Headphones (Realtek Audio)" -> "Headphones"
    let base = full.split('(').next().unwrap_or(full).trim();
    let target = if base.is_empty() { full.trim() } else { base };
    if target.chars().count() > 14 {
        let s: String = target.chars().take(13).collect();
        format!("{}…", s)
    } else {
        target.to_string()
    }
}

pub fn get_default_audio_device_name() -> String {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(en): Result<IMMDeviceEnumerator, _> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return "Аудіо".to_string();
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eMultimedia) else {
            return "Аудіо".to_string();
        };
        shorten_audio_name(&read_device_friendly_name(&dev))
    }
}

pub fn cycle_audio_output_device() -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let cur_id = en
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .ok()
            .and_then(|d| d.GetId().ok())
            .map(|pw| {
                let s = pwstr_to_string(pw);
                CoTaskMemFree(Some(pw.0 as *const c_void));
                s
            })
            .unwrap_or_default();

        let coll = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).ok()?;
        let count = coll.GetCount().ok()?;
        if count < 2 {
            return Some(get_default_audio_device_name());
        }

        let mut devices: Vec<(String, String)> = Vec::new();
        for i in 0..count {
            if let Ok(dev) = coll.Item(i) {
                if let Ok(pw) = dev.GetId() {
                    let id = pwstr_to_string(pw);
                    CoTaskMemFree(Some(pw.0 as *const c_void));
                    let name = read_device_friendly_name(&dev);
                    devices.push((id, name));
                }
            }
        }
        if devices.len() < 2 {
            return devices.first().map(|(_, n)| shorten_audio_name(n));
        }

        let cur_idx = devices
            .iter()
            .position(|(id, _)| *id == cur_id)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % devices.len();
        let (ref next_id, ref next_name) = devices[next_idx];

        let id_w = to_wide(next_id);
        if set_default_audio_endpoint_com(PCWSTR(id_w.as_ptr())) {
            Some(shorten_audio_name(next_name))
        } else {
            None
        }
    }
}

// --- Native WMI Laptop Brightness + DDC/CI Desktop External Monitor Fallback ---

#[repr(C)]
struct PhysicalMonitor {
    h_physical_monitor: HANDLE,
    sz_description: [u16; 128],
}

#[link(name = "dxva2")]
extern "system" {
    fn GetNumberOfPhysicalMonitorsFromHMONITOR(
        hmonitor: HMONITOR,
        pdw_number_of_physical_monitors: *mut u32,
    ) -> BOOL;
    fn GetPhysicalMonitorsFromHMONITOR(
        hmonitor: HMONITOR,
        dw_physical_monitor_array_size: u32,
        p_physical_monitor_array: *mut PhysicalMonitor,
    ) -> BOOL;
    fn DestroyPhysicalMonitors(
        dw_physical_monitor_array_size: u32,
        p_physical_monitor_array: *const PhysicalMonitor,
    ) -> BOOL;
    fn GetMonitorBrightness(
        h_monitor: HANDLE,
        pdw_min: *mut u32,
        pdw_cur: *mut u32,
        pdw_max: *mut u32,
    ) -> BOOL;
    fn SetMonitorBrightness(h_monitor: HANDLE, dw_new_brightness: u32) -> BOOL;
}

fn get_ddcci_brightness() -> Option<i32> {
    let mons = enumerate_monitors();
    for m in mons {
        if m.hmon_raw == 0 {
            continue;
        }
        unsafe {
            let hmon = HMONITOR(m.hmon_raw as *mut c_void);
            let mut count: u32 = 0;
            if !GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).as_bool() || count == 0 {
                continue;
            }
            let mut arr: Vec<PhysicalMonitor> = (0..count)
                .map(|_| PhysicalMonitor {
                    h_physical_monitor: HANDLE::default(),
                    sz_description: [0u16; 128],
                })
                .collect();
            if GetPhysicalMonitorsFromHMONITOR(hmon, count, arr.as_mut_ptr()).as_bool() {
                let mut min_b = 0u32;
                let mut cur_b = 0u32;
                let mut max_b = 100u32;
                let ok = GetMonitorBrightness(
                    arr[0].h_physical_monitor,
                    &mut min_b,
                    &mut cur_b,
                    &mut max_b,
                )
                .as_bool();
                let _ = DestroyPhysicalMonitors(count, arr.as_ptr());
                if ok && max_b > min_b {
                    let pct = (((cur_b.saturating_sub(min_b)) as f64 / (max_b - min_b) as f64)
                        * 100.0)
                        .round() as i32;
                    return Some(pct.clamp(0, 100));
                }
            }
        }
    }
    None
}

fn set_ddcci_brightness(pct: i32) {
    let clamped = pct.clamp(0, 100) as f64;
    let mons = enumerate_monitors();
    for m in mons {
        if m.hmon_raw == 0 {
            continue;
        }
        unsafe {
            let hmon = HMONITOR(m.hmon_raw as *mut c_void);
            let mut count: u32 = 0;
            if !GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).as_bool() || count == 0 {
                continue;
            }
            let mut arr: Vec<PhysicalMonitor> = (0..count)
                .map(|_| PhysicalMonitor {
                    h_physical_monitor: HANDLE::default(),
                    sz_description: [0u16; 128],
                })
                .collect();
            if GetPhysicalMonitorsFromHMONITOR(hmon, count, arr.as_mut_ptr()).as_bool() {
                for pm in &arr {
                    let mut min_b = 0u32;
                    let mut cur_b = 0u32;
                    let mut max_b = 100u32;
                    if GetMonitorBrightness(
                        pm.h_physical_monitor,
                        &mut min_b,
                        &mut cur_b,
                        &mut max_b,
                    )
                    .as_bool()
                        && max_b > min_b
                    {
                        let target =
                            min_b + ((clamped / 100.0) * ((max_b - min_b) as f64)).round() as u32;
                        let _ = SetMonitorBrightness(pm.h_physical_monitor, target);
                    }
                }
                let _ = DestroyPhysicalMonitors(count, arr.as_ptr());
            }
        }
    }
}

fn connect_wmi_root() -> Option<IWbemServices> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let ns = BSTR::from("ROOT\\WMI");
        let svc = locator
            .ConnectServer(
                &ns,
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )
            .ok()?;
        let _ = CoSetProxyBlanket(
            &svc,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );
        Some(svc)
    }
}

fn get_wmi_brightness() -> Option<i32> {
    unsafe {
        let svc = connect_wmi_root()?;
        let enumerator = svc
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT CurrentBrightness FROM WmiMonitorBrightness"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;

        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned: u32 = 0;
        if enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned).is_ok() && returned > 0 {
            if let Some(obj) = &objs[0] {
                let mut var = VARIANT::default();
                let prop = to_wide("CurrentBrightness");
                if obj
                    .Get(PCWSTR(prop.as_ptr()), 0, &mut var, None, None)
                    .is_ok()
                {
                    if let Ok(v) = i32::try_from(&var) {
                        return Some(v.clamp(0, 100));
                    }
                }
            }
        }
        None
    }
}

fn set_wmi_brightness(pct: i32) -> bool {
    let val = pct.clamp(0, 100) as u8;
    unsafe {
        let Some(svc) = connect_wmi_root() else {
            return false;
        };
        let class_name = BSTR::from("WmiMonitorBrightnessMethods");
        let mut class_obj: Option<IWbemClassObject> = None;
        if svc
            .GetObject(
                &class_name,
                Default::default(),
                None,
                Some(&mut class_obj),
                None,
            )
            .is_err()
        {
            return false;
        }
        let Some(class_obj) = class_obj else {
            return false;
        };

        let method_w = to_wide("WmiSetBrightness");
        let mut in_sig: Option<IWbemClassObject> = None;
        if class_obj
            .GetMethod(PCWSTR(method_w.as_ptr()), 0, &mut in_sig, null_mut())
            .is_err()
        {
            return false;
        }
        let Some(in_sig) = in_sig else {
            return false;
        };
        let Ok(in_inst) = in_sig.SpawnInstance(0) else {
            return false;
        };

        let v_timeout = VARIANT::from(1i32);
        let timeout_w = to_wide("Timeout");
        let _ = in_inst.Put(PCWSTR(timeout_w.as_ptr()), 0, &v_timeout, 0);

        let v_bright = VARIANT::from(val);
        let bright_w = to_wide("Brightness");
        let _ = in_inst.Put(PCWSTR(bright_w.as_ptr()), 0, &v_bright, 0);

        let Ok(enumerator) = svc.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods"),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        ) else {
            return false;
        };

        let mut updated = false;
        loop {
            let mut objs: [Option<IWbemClassObject>; 1] = [None];
            let mut returned: u32 = 0;
            if enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned).is_err() || returned == 0 {
                break;
            }
            if let Some(inst) = &objs[0] {
                let mut path_var = VARIANT::default();
                let path_prop = to_wide("__PATH");
                if inst
                    .Get(PCWSTR(path_prop.as_ptr()), 0, &mut path_var, None, None)
                    .is_ok()
                {
                    if let Ok(path_bstr) = BSTR::try_from(&path_var) {
                        if !path_bstr.is_empty()
                            && svc
                                .ExecMethod(
                                    &path_bstr,
                                    &BSTR::from("WmiSetBrightness"),
                                    Default::default(),
                                    None,
                                    &in_inst,
                                    None,
                                    None,
                                )
                                .is_ok()
                        {
                            updated = true;
                        }
                    }
                }
            }
        }
        updated
    }
}

pub fn get_laptop_brightness() -> i32 {
    if let Some(v) = get_wmi_brightness() {
        return v;
    }
    if let Some(v) = get_ddcci_brightness() {
        return v;
    }
    75
}

pub fn set_laptop_brightness(pct: i32) {
    let wmi_ok = set_wmi_brightness(pct);
    if !wmi_ok {
        set_ddcci_brightness(pct);
    }
}

// --- WinRT Wi-Fi & Bluetooth Radios ---

#[derive(Clone, Copy, Default)]
pub struct RadioSnapshot {
    pub wifi_available: bool,
    pub wifi_on: bool,
    pub bt_available: bool,
    pub bt_on: bool,
}

pub fn get_radios_state() -> RadioSnapshot {
    let mut snap = RadioSnapshot::default();
    if let Ok(op) = Radio::GetRadiosAsync() {
        if let Some(list) = wait_winrt_op(op, 1200) {
            let n = list.Size().unwrap_or(0);
            for i in 0..n {
                if let Ok(r) = list.GetAt(i) {
                    let kind = r.Kind().ok();
                    let on = r.State().ok() == Some(RadioState::On);
                    if kind == Some(RadioKind::WiFi) {
                        snap.wifi_available = true;
                        snap.wifi_on = on;
                    } else if kind == Some(RadioKind::Bluetooth) {
                        snap.bt_available = true;
                        snap.bt_on = on;
                    }
                }
            }
        }
    }
    snap
}

pub fn toggle_radio(is_wifi: bool) -> RadioSnapshot {
    let target_kind = if is_wifi {
        RadioKind::WiFi
    } else {
        RadioKind::Bluetooth
    };
    if let Ok(op) = Radio::GetRadiosAsync() {
        if let Some(list) = wait_winrt_op(op, 1200) {
            let n = list.Size().unwrap_or(0);
            for i in 0..n {
                if let Ok(r) = list.GetAt(i) {
                    if r.Kind().ok() == Some(target_kind) {
                        let next_state = if r.State().ok() == Some(RadioState::On) {
                            RadioState::Off
                        } else {
                            RadioState::On
                        };
                        if let Ok(set_op) = r.SetStateAsync(next_state) {
                            let _ = wait_winrt_op(set_op, 1500);
                        }
                        break;
                    }
                }
            }
        }
    }
    get_radios_state()
}

// --- System Telemetry (CPU, RAM, Battery) ---

pub struct SystemTelemetry {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    has_prev: bool,
    pub cpu_pct: i32,
    pub ram_pct: i32,
    pub bat_pct: i32,
    pub bat_charging: bool,
}

impl SystemTelemetry {
    pub fn new() -> Self {
        Self {
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            has_prev: false,
            cpu_pct: 0,
            ram_pct: 0,
            bat_pct: 100,
            bat_charging: false,
        }
    }

    fn ft_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    pub fn sample(&mut self) {
        unsafe {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                let c_idle = Self::ft_to_u64(idle);
                let c_kernel = Self::ft_to_u64(kernel);
                let c_user = Self::ft_to_u64(user);
                if self.has_prev {
                    let d_idle = c_idle.saturating_sub(self.prev_idle);
                    let d_total = c_kernel
                        .saturating_sub(self.prev_kernel)
                        .saturating_add(c_user.saturating_sub(self.prev_user));
                    if d_total > 0 {
                        let busy = (d_total.saturating_sub(d_idle) as f64) / (d_total as f64);
                        self.cpu_pct = ((busy * 100.0).round() as i32).clamp(0, 100);
                    }
                }
                self.prev_idle = c_idle;
                self.prev_kernel = c_kernel;
                self.prev_user = c_user;
                self.has_prev = true;
            }

            let mut mem = MEMORYSTATUSEX::default();
            mem.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut mem).is_ok() {
                self.ram_pct = (mem.dwMemoryLoad as i32).clamp(0, 100);
            }

            let mut ps = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut ps).is_ok() {
                self.bat_pct = if ps.BatteryLifePercent <= 100 {
                    ps.BatteryLifePercent as i32
                } else {
                    100
                };
                self.bat_charging = ps.ACLineStatus == 1;
            }
        }
    }
}

// --- Native WinHTTP HTTPS Client + Open-Meteo Weather & Forecast ---

fn winhttp_get_https(host_str: &str, path_str: &str) -> Option<String> {
    unsafe {
        let ua = to_wide("AetherSuite/2.0");
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(h_session, 4000, 4000, 5000, 5000);

        let host = to_wide(host_str);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let verb = to_wide("GET");
        let path = to_wide(path_str);
        let h_req = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let mut body = Vec::new();
        let sent = WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok();
        if sent && WinHttpReceiveResponse(h_req, null_mut()).is_ok() {
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = avail.min(8192);
                let mut chunk = vec![0u8; to_read as usize];
                let mut read_len: u32 = 0;
                if WinHttpReadData(
                    h_req,
                    chunk.as_mut_ptr() as *mut c_void,
                    to_read,
                    &mut read_len,
                )
                .is_err()
                    || read_len == 0
                {
                    break;
                }
                body.extend_from_slice(&chunk[..read_len as usize]);
                if body.len() > 65536 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        if body.is_empty() {
            None
        } else {
            Some(String::from_utf8_lossy(&body).into_owned())
        }
    }
}

fn url_encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(*b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn wmo_code_to_uk(code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("☀️", "Ясно"),
        1 | 2 => ("⛅", "Мінливо"),
        3 => ("☁️", "Хмарно"),
        45 | 48 => ("🌫️", "Туман"),
        51 | 53 | 55 | 56 | 57 => ("🌦️", "Мряка"),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => ("🌧️", "Дощ"),
        71 | 73 | 75 | 77 | 85 | 86 => ("❄️", "Сніг"),
        95 | 96 | 99 => ("⛈️", "Гроза"),
        _ => ("☁️", "Хмарно"),
    }
}

#[derive(Clone, Debug)]
pub struct WeatherReport {
    pub emoji: String,
    pub summary: String,
    pub city: String,
    /// Up to 3 days: `(day_label, emoji, temp_range_and_cond)`
    pub forecast: Vec<(String, String, String)>,
}

pub fn fetch_weather_report(manual_city: &str) -> Option<WeatherReport> {
    let city_trimmed = manual_city.trim();

    // 1. Resolve coordinates via Open-Meteo Geocoding (if manual city) or GeoJS IP lookup
    let coords: Option<(f64, f64, String)> = if !city_trimmed.is_empty() {
        let q = url_encode_query(city_trimmed);
        let path = format!("/v1/search?name={}&count=1&language=uk&format=json", q);
        winhttp_get_https("geocoding-api.open-meteo.com", &path).and_then(|raw| {
            let v: Value = serde_json::from_str(&raw).ok()?;
            let first = v.get("results")?.as_array()?.first()?;
            let lat = first.get("latitude")?.as_f64()?;
            let lon = first.get("longitude")?.as_f64()?;
            let name = first
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or(city_trimmed)
                .to_string();
            Some((lat, lon, name))
        })
    } else {
        winhttp_get_https("get.geojs.io", "/v1/ip/geo.json").and_then(|raw| {
            let v: Value = serde_json::from_str(&raw).ok()?;
            let lat = v.get("latitude")?.as_str()?.parse::<f64>().ok()?;
            let lon = v.get("longitude")?.as_str()?.parse::<f64>().ok()?;
            let name = v
                .get("city")
                .and_then(|c| c.as_str())
                .unwrap_or("")
                .to_string();
            Some((lat, lon, name))
        })
    };

    // 2. Fetch current + 3-day forecast from Open-Meteo
    if let Some((lat, lon, city_name)) = coords {
        let path = format!(
            "/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,weather_code&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=3",
            lat, lon
        );
        if let Some(raw) = winhttp_get_https("api.open-meteo.com", &path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(cur) = v.get("current") {
                    let temp = cur
                        .get("temperature_2m")
                        .and_then(|t| t.as_f64())
                        .map(|t| t.round() as i32)
                        .unwrap_or(0);
                    let code = cur
                        .get("weather_code")
                        .and_then(|c| c.as_i64())
                        .unwrap_or(3);
                    let (em, cond) = wmo_code_to_uk(code);

                    let mut forecast = Vec::new();
                    if let Some(daily) = v.get("daily") {
                        let codes = daily.get("weather_code").and_then(|a| a.as_array());
                        let tmaxs = daily.get("temperature_2m_max").and_then(|a| a.as_array());
                        let tmins = daily.get("temperature_2m_min").and_then(|a| a.as_array());
                        const DAY_LABELS: [&str; 3] = ["Сьогодні", "Завтра", "Післяз."];
                        if let (Some(cs), Some(mxs), Some(mns)) = (codes, tmaxs, tmins) {
                            for i in 0..3.min(cs.len()).min(mxs.len()).min(mns.len()) {
                                let dc = cs[i].as_i64().unwrap_or(3);
                                let hi = mxs[i].as_f64().unwrap_or(0.0).round() as i32;
                                let lo = mns[i].as_f64().unwrap_or(0.0).round() as i32;
                                let (dem, dcond) = wmo_code_to_uk(dc);
                                forecast.push((
                                    DAY_LABELS[i].to_string(),
                                    dem.to_string(),
                                    format!("{}° / {}° {}", hi, lo, dcond),
                                ));
                            }
                        }
                    }

                    return Some(WeatherReport {
                        emoji: em.to_string(),
                        summary: format!("{}°C • {}", temp, cond),
                        city: city_name,
                        forecast,
                    });
                }
            }
        }
    }

    // 3. Fallback to wttr.in
    let wttr_path = if city_trimmed.is_empty() {
        "/?format=%t|%C&lang=uk".to_string()
    } else {
        format!("/{}?format=%t|%C&lang=uk", url_encode_query(city_trimmed))
    };
    let raw = winhttp_get_https("wttr.in", &wttr_path)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('<') || trimmed.contains("Unknown location") {
        return None;
    }
    let mut parts = trimmed.split('|');
    let temp = parts.next().unwrap_or("").replace('+', "").trim().to_string();
    let cond_raw = parts.next().unwrap_or("").trim();
    let cond = if cond_raw.chars().count() > 14 {
        let short: String = cond_raw.chars().take(14).collect();
        format!("{}…", short)
    } else {
        cond_raw.to_string()
    };
    if temp.is_empty() {
        return None;
    }
    let summary = if cond.is_empty() {
        temp
    } else {
        format!("{} • {}", temp, cond)
    };
    Some(WeatherReport {
        emoji: "☁️".to_string(),
        summary,
        city: city_trimmed.to_string(),
        forecast: Vec::new(),
    })
}

pub fn lock_workstation() {
    unsafe {
        let _ = LockWorkStation();
    }
}

pub fn suspend_system() {
    unsafe {
        let _ = SetSuspendState(false, false, false);
    }
}

#[allow(unused)]
fn _keep_from_wide(_b: &[u16]) -> String {
    from_wide_nul(_b)
}
