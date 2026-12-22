//! Native Windows system controls & telemetry:
//! - CoreAudio Master Volume (`IMMDeviceEnumerator` -> `IAudioEndpointVolume`)
//! - WMI Laptop Brightness (`root\WMI` `WmiMonitorBrightness` & `WmiMonitorBrightnessMethods`)
//! - CPU / RAM / Battery telemetry (`GetSystemTimes`, `GlobalMemoryStatusEx`, `GetSystemPowerStatus`)
//! - Native WinHTTP HTTPS weather fetcher (`wttr.in`)
//! - Workstation Lock & Sleep (`LockWorkStation`, `SetSuspendState`)

#![allow(dead_code)]

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows::core::{BSTR, GUID, PCWSTR, VARIANT};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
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

use crate::win_utils::to_wide;

// --- CoreAudio Master Volume ---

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

// --- Native WMI Laptop Brightness ---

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

pub fn get_laptop_brightness() -> i32 {
    unsafe {
        let Some(svc) = connect_wmi_root() else {
            return 75;
        };
        let Ok(enumerator) = svc.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT CurrentBrightness FROM WmiMonitorBrightness"),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        ) else {
            return 75;
        };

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
                        return v.clamp(0, 100);
                    }
                }
            }
        }
        75
    }
}

pub fn set_laptop_brightness(pct: i32) {
    let val = pct.clamp(0, 100) as u8;
    unsafe {
        let Some(svc) = connect_wmi_root() else {
            return;
        };
        let class_name = BSTR::from("WmiMonitorBrightnessMethods");
        let mut class_obj: Option<IWbemClassObject> = None;
        if svc
            .GetObject(&class_name, Default::default(), None, Some(&mut class_obj), None)
            .is_err()
        {
            return;
        }
        let Some(class_obj) = class_obj else {
            return;
        };

        let method_w = to_wide("WmiSetBrightness");
        let mut in_sig: Option<IWbemClassObject> = None;
        if class_obj
            .GetMethod(PCWSTR(method_w.as_ptr()), 0, &mut in_sig, null_mut())
            .is_err()
        {
            return;
        }
        let Some(in_sig) = in_sig else {
            return;
        };
        let Ok(in_inst) = in_sig.SpawnInstance(0) else {
            return;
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
            return;
        };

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
                        if !path_bstr.is_empty() {
                            let _ = svc.ExecMethod(
                                &path_bstr,
                                &BSTR::from("WmiSetBrightness"),
                                Default::default(),
                                None,
                                &in_inst,
                                None,
                                None,
                            );
                        }
                    }
                }
            }
        }
    }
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

// --- Native WinHTTP HTTPS Weather Fetcher ---

pub fn fetch_wttr_weather() -> Option<String> {
    unsafe {
        let ua = to_wide("AetherDashboard/1.0");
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

        let host = to_wide("wttr.in");
        let h_connect = WinHttpConnect(h_session, PCWSTR(host.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let verb = to_wide("GET");
        let path = to_wide("/?format=%t|%C&lang=uk");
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
                if body.len() > 32768 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        if body.is_empty() {
            return None;
        }
        let raw = String::from_utf8_lossy(&body).trim().to_string();
        if raw.is_empty() || raw.starts_with('<') || raw.contains("Unknown location") {
            return None;
        }
        let mut parts = raw.split('|');
        let temp = parts.next().unwrap_or("").replace('+', "").trim().to_string();
        let cond_raw = parts.next().unwrap_or("").trim();
        let cond = if cond_raw.chars().count() > 16 {
            let short: String = cond_raw.chars().take(16).collect();
            format!("{}…", short)
        } else {
            cond_raw.to_string()
        };
        if temp.is_empty() {
            return None;
        }
        if cond.is_empty() {
            Some(temp)
        } else {
            Some(format!("{} • {}", temp, cond))
        }
    }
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
