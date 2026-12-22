//! Native Win32/WinHTTP backends for Aether Suite v3.0:
//! - Wi-Fi network scanner & 1-click connect/disconnect (`wlanapi.dll`)
//! - Bluetooth paired/connected device list + real PnP Battery % (`BluetoothAPIs.dll` + `setupapi.dll`)
//! - Live synced LRC lyrics fetcher (`lrclib.net`, zero API keys)
//! - GitHub Releases 1-click self-updater (`api.github.com/repos/domrobo/Widgets/releases/latest`)
//! - Ecosystem Palette Synchronisation (Windows 11 DWM Accent, Windows Terminal, VS Code)

#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use serde_json::{json, Map, Value};
use windows::core::{GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendNotifyMessageW, HWND_BROADCAST, WM_DWMCOLORIZATIONCOLORCHANGED, WM_SETTINGCHANGE,
};

use crate::gdip::Color;
use crate::suite_ipc::{broadcast_msg, MSG_SUITE_QUIT_ALL};
use crate::win_utils::{exe_dir, from_wide_nul, to_wide};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

// ============================================================================
// 1. Native Win32 Wi-Fi Scanner & Connect/Disconnect (`wlanapi.dll`)
// ============================================================================

#[derive(Clone, Debug)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal_pct: u32,
    pub connected: bool,
    pub secured: bool,
    pub has_profile: bool,
}

#[repr(C)]
struct Dot11Ssid {
    len: u32,
    ssid: [u8; 32],
}

#[repr(C)]
struct WlanInterfaceInfo {
    guid: GUID,
    desc: [u16; 256],
    state: u32,
}

#[repr(C)]
struct WlanInterfaceInfoList {
    num_items: u32,
    index: u32,
    items: [WlanInterfaceInfo; 1],
}

#[repr(C)]
struct WlanAvailableNetwork {
    profile_name: [u16; 256],
    dot11_ssid: Dot11Ssid,
    dot11_bss_type: u32,
    num_bssid: u32,
    network_connectable: BOOL,
    not_connectable_reason: u32,
    num_phy_types: u32,
    dot11_phy_types: [u32; 8],
    more_phy_types: BOOL,
    signal_quality: u32,
    security_enabled: BOOL,
    default_auth_algo: u32,
    default_cipher_algo: u32,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
struct WlanAvailableNetworkList {
    num_items: u32,
    index: u32,
    items: [WlanAvailableNetwork; 1],
}

#[repr(C)]
struct WlanConnectionParameters {
    wlan_connection_mode: u32,
    profile: PCWSTR,
    dot11_ssid: *const Dot11Ssid,
    desired_bssid_list: *const c_void,
    dot11_bss_type: u32,
    flags: u32,
}

type WlanOpenHandleFn = unsafe extern "system" fn(u32, *mut c_void, *mut u32, *mut *mut c_void) -> u32;
type WlanCloseHandleFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> u32;
type WlanFreeMemoryFn = unsafe extern "system" fn(*mut c_void);
type WlanEnumInterfacesFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut WlanInterfaceInfoList) -> u32;
type WlanGetAvailableNetworkListFn = unsafe extern "system" fn(
    *mut c_void,
    *const GUID,
    u32,
    *mut c_void,
    *mut *mut WlanAvailableNetworkList,
) -> u32;
type WlanConnectFn = unsafe extern "system" fn(
    *mut c_void,
    *const GUID,
    *const WlanConnectionParameters,
    *mut c_void,
) -> u32;
type WlanDisconnectFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut c_void) -> u32;

pub fn list_wifi_networks() -> Vec<WifiNetwork> {
    let mut out: Vec<WifiNetwork> = Vec::new();
    unsafe {
        let dll = to_wide("wlanapi.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) else {
            return out;
        };
        let Some(p_open) = GetProcAddress(hmod, PCSTR(b"WlanOpenHandle\0".as_ptr())) else {
            return out;
        };
        let Some(p_close) = GetProcAddress(hmod, PCSTR(b"WlanCloseHandle\0".as_ptr())) else {
            return out;
        };
        let Some(p_free) = GetProcAddress(hmod, PCSTR(b"WlanFreeMemory\0".as_ptr())) else {
            return out;
        };
        let Some(p_enum) = GetProcAddress(hmod, PCSTR(b"WlanEnumInterfaces\0".as_ptr())) else {
            return out;
        };
        let Some(p_list) = GetProcAddress(hmod, PCSTR(b"WlanGetAvailableNetworkList\0".as_ptr()))
        else {
            return out;
        };

        let wlan_open: WlanOpenHandleFn = std::mem::transmute(p_open);
        let wlan_close: WlanCloseHandleFn = std::mem::transmute(p_close);
        let wlan_free: WlanFreeMemoryFn = std::mem::transmute(p_free);
        let wlan_enum: WlanEnumInterfacesFn = std::mem::transmute(p_enum);
        let wlan_list: WlanGetAvailableNetworkListFn = std::mem::transmute(p_list);

        let mut neg_ver: u32 = 0;
        let mut client: *mut c_void = null_mut();
        if wlan_open(2, null_mut(), &mut neg_ver, &mut client) != 0 || client.is_null() {
            return out;
        }

        let mut if_list: *mut WlanInterfaceInfoList = null_mut();
        if wlan_enum(client, null_mut(), &mut if_list) == 0 && !if_list.is_null() {
            let if_count = (*if_list).num_items as usize;
            let if_ptr = (*if_list).items.as_ptr();
            for i in 0..if_count {
                let iface = &*if_ptr.add(i);
                let mut net_list: *mut WlanAvailableNetworkList = null_mut();
                if wlan_list(client, &iface.guid, 0, null_mut(), &mut net_list) == 0
                    && !net_list.is_null()
                {
                    let n_count = (*net_list).num_items as usize;
                    let n_ptr = (*net_list).items.as_ptr();
                    for j in 0..n_count {
                        let net = &*n_ptr.add(j);
                        let slen = (net.dot11_ssid.len as usize).min(32);
                        if slen == 0 {
                            continue;
                        }
                        let ssid = String::from_utf8_lossy(&net.dot11_ssid.ssid[..slen])
                            .trim()
                            .to_string();
                        if ssid.is_empty() {
                            continue;
                        }
                        let connected = (net.flags & 1) != 0; // WLAN_AVAILABLE_NETWORK_CONNECTED
                        let has_profile = (net.flags & 2) != 0 || net.profile_name[0] != 0;
                        let secured = net.security_enabled.as_bool();
                        let sig = net.signal_quality.min(100);

                        if let Some(existing) = out.iter_mut().find(|x| x.ssid == ssid) {
                            existing.connected |= connected;
                            existing.has_profile |= has_profile;
                            if sig > existing.signal_pct {
                                existing.signal_pct = sig;
                            }
                        } else {
                            out.push(WifiNetwork {
                                ssid,
                                signal_pct: sig,
                                connected,
                                secured,
                                has_profile,
                            });
                        }
                    }
                    wlan_free(net_list as *mut c_void);
                }
            }
            wlan_free(if_list as *mut c_void);
        }

        let _ = wlan_close(client, null_mut());
    }

    out.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.has_profile.cmp(&a.has_profile))
            .then_with(|| b.signal_pct.cmp(&a.signal_pct))
    });
    out.truncate(12);
    out
}

/// Connects to a saved Wi-Fi profile by SSID, or returns `false` if no saved profile exists.
pub fn connect_wifi_network(ssid: &str) -> bool {
    unsafe {
        let dll = to_wide("wlanapi.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) else {
            return false;
        };
        let (Some(p_open), Some(p_close), Some(p_free), Some(p_enum), Some(p_conn)) = (
            GetProcAddress(hmod, PCSTR(b"WlanOpenHandle\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanCloseHandle\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanFreeMemory\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanEnumInterfaces\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanConnect\0".as_ptr())),
        ) else {
            return false;
        };

        let wlan_open: WlanOpenHandleFn = std::mem::transmute(p_open);
        let wlan_close: WlanCloseHandleFn = std::mem::transmute(p_close);
        let wlan_free: WlanFreeMemoryFn = std::mem::transmute(p_free);
        let wlan_enum: WlanEnumInterfacesFn = std::mem::transmute(p_enum);
        let wlan_connect: WlanConnectFn = std::mem::transmute(p_conn);

        let mut neg_ver: u32 = 0;
        let mut client: *mut c_void = null_mut();
        if wlan_open(2, null_mut(), &mut neg_ver, &mut client) != 0 || client.is_null() {
            return false;
        }
        let mut ok = false;
        let mut if_list: *mut WlanInterfaceInfoList = null_mut();
        if wlan_enum(client, null_mut(), &mut if_list) == 0 && !if_list.is_null() {
            if (*if_list).num_items > 0 {
                let iface = &*(*if_list).items.as_ptr();
                let prof_w = to_wide(ssid);
                let params = WlanConnectionParameters {
                    wlan_connection_mode: 0, // wlan_connection_mode_profile
                    profile: PCWSTR(prof_w.as_ptr()),
                    dot11_ssid: null(),
                    desired_bssid_list: null(),
                    dot11_bss_type: 1, // infrastructure
                    flags: 0,
                };
                ok = wlan_connect(client, &iface.guid, &params, null_mut()) == 0;
            }
            wlan_free(if_list as *mut c_void);
        }
        let _ = wlan_close(client, null_mut());
        ok
    }
}

pub fn disconnect_wifi() {
    unsafe {
        let dll = to_wide("wlanapi.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) else {
            return;
        };
        let (Some(p_open), Some(p_close), Some(p_free), Some(p_enum), Some(p_disc)) = (
            GetProcAddress(hmod, PCSTR(b"WlanOpenHandle\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanCloseHandle\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanFreeMemory\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanEnumInterfaces\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"WlanDisconnect\0".as_ptr())),
        ) else {
            return;
        };
        let wlan_open: WlanOpenHandleFn = std::mem::transmute(p_open);
        let wlan_close: WlanCloseHandleFn = std::mem::transmute(p_close);
        let wlan_free: WlanFreeMemoryFn = std::mem::transmute(p_free);
        let wlan_enum: WlanEnumInterfacesFn = std::mem::transmute(p_enum);
        let wlan_disconnect: WlanDisconnectFn = std::mem::transmute(p_disc);

        let mut neg_ver: u32 = 0;
        let mut client: *mut c_void = null_mut();
        if wlan_open(2, null_mut(), &mut neg_ver, &mut client) == 0 && !client.is_null() {
            let mut if_list: *mut WlanInterfaceInfoList = null_mut();
            if wlan_enum(client, null_mut(), &mut if_list) == 0 && !if_list.is_null() {
                let n = (*if_list).num_items as usize;
                for i in 0..n {
                    let iface = &*(*if_list).items.as_ptr().add(i);
                    let _ = wlan_disconnect(client, &iface.guid, null_mut());
                }
                wlan_free(if_list as *mut c_void);
            }
            let _ = wlan_close(client, null_mut());
        }
    }
}

// ============================================================================
// 2. Bluetooth Devices + Real PnP Battery % (`BluetoothAPIs.dll` + `setupapi.dll`)
// ============================================================================

#[derive(Clone, Debug)]
pub struct BtDevice {
    pub name: String,
    pub address: u64,
    pub connected: bool,
    pub battery_pct: Option<u8>,
}

#[repr(C)]
struct BluetoothDeviceSearchParams {
    dwSize: u32,
    fReturnAuthenticated: BOOL,
    fReturnRemembered: BOOL,
    fReturnUnknown: BOOL,
    fReturnConnected: BOOL,
    fIssueInquiry: BOOL,
    cTimeoutMultiplier: u8,
    hRadio: *mut c_void,
}

#[repr(C)]
struct SystemTimeRaw {
    w: [u16; 8],
}

#[repr(C)]
struct BluetoothDeviceInfo {
    dwSize: u32,
    address: u64,
    ulClassofDevice: u32,
    fConnected: BOOL,
    fRemembered: BOOL,
    fAuthenticated: BOOL,
    stLastSeen: SystemTimeRaw,
    stLastUsed: SystemTimeRaw,
    szName: [u16; 248],
}

type BtFindFirstFn =
    unsafe extern "system" fn(*const BluetoothDeviceSearchParams, *mut BluetoothDeviceInfo) -> *mut c_void;
type BtFindNextFn = unsafe extern "system" fn(*mut c_void, *mut BluetoothDeviceInfo) -> BOOL;
type BtFindCloseFn = unsafe extern "system" fn(*mut c_void) -> BOOL;
type BtSetServiceStateFn =
    unsafe extern "system" fn(*mut c_void, *const BluetoothDeviceInfo, *const GUID, u32) -> u32;

#[repr(C)]
struct DevPropKey {
    fmtid: GUID,
    pid: u32,
}

#[repr(C)]
struct SpDevinfoData {
    cbSize: u32,
    ClassGuid: GUID,
    DevInst: u32,
    Reserved: usize,
}

type SetupDiGetClassDevsWFn =
    unsafe extern "system" fn(*const GUID, PCWSTR, HWND, u32) -> *mut c_void;
type SetupDiEnumDeviceInfoFn = unsafe extern "system" fn(*mut c_void, u32, *mut SpDevinfoData) -> BOOL;
type SetupDiGetDevicePropertyWFn = unsafe extern "system" fn(
    *mut c_void,
    *const SpDevinfoData,
    *const DevPropKey,
    *mut u32,
    *mut u8,
    u32,
    *mut u32,
    u32,
) -> BOOL;
type SetupDiDestroyDeviceInfoListFn = unsafe extern "system" fn(*mut c_void) -> BOOL;

/// Reads live Bluetooth / wireless PnP battery percentages from Windows `DEVPKEY_Bluetooth_Battery`
/// (`{104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2`).
fn read_pnp_bt_batteries() -> Vec<(String, u8)> {
    let mut found = Vec::new();
    unsafe {
        let dll = to_wide("setupapi.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) else {
            return found;
        };
        let (Some(p_get), Some(p_enum), Some(p_prop), Some(p_dest)) = (
            GetProcAddress(hmod, PCSTR(b"SetupDiGetClassDevsW\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"SetupDiEnumDeviceInfo\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"SetupDiGetDevicePropertyW\0".as_ptr())),
            GetProcAddress(hmod, PCSTR(b"SetupDiDestroyDeviceInfoList\0".as_ptr())),
        ) else {
            return found;
        };
        let get_devs: SetupDiGetClassDevsWFn = std::mem::transmute(p_get);
        let enum_info: SetupDiEnumDeviceInfoFn = std::mem::transmute(p_enum);
        let get_prop: SetupDiGetDevicePropertyWFn = std::mem::transmute(p_prop);
        let destroy_list: SetupDiDestroyDeviceInfoListFn = std::mem::transmute(p_dest);

        // DIGCF_PRESENT (0x02) | DIGCF_ALLCLASSES (0x04)
        let hdev = get_devs(null(), PCWSTR::null(), HWND::default(), 0x06);
        if hdev.is_null() || (hdev as isize) == -1 {
            return found;
        }

        // DEVPKEY_Bluetooth_Battery = {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2
        let key_bat = DevPropKey {
            fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
            pid: 2,
        };
        // DEVPKEY_NAME = {B725F130-47EF-101A-A5F1-02608C9EEBAC}, 10
        let key_name = DevPropKey {
            fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC),
            pid: 10,
        };
        // DEVPKEY_Device_FriendlyName = {A45C254E-DF1C-4EFD-8020-67D146A850E0}, 14
        let key_friendly = DevPropKey {
            fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
            pid: 14,
        };

        let mut idx: u32 = 0;
        loop {
            let mut dev = SpDevinfoData {
                cbSize: std::mem::size_of::<SpDevinfoData>() as u32,
                ClassGuid: GUID::zeroed(),
                DevInst: 0,
                Reserved: 0,
            };
            if !enum_info(hdev, idx, &mut dev).as_bool() {
                break;
            }
            idx += 1;

            let mut prop_type: u32 = 0;
            let mut bat_buf = [0u8; 8];
            let mut req_sz: u32 = 0;
            if get_prop(
                hdev,
                &dev,
                &key_bat,
                &mut prop_type,
                bat_buf.as_mut_ptr(),
                bat_buf.len() as u32,
                &mut req_sz,
                0,
            )
            .as_bool()
                && req_sz >= 1
            {
                let pct = bat_buf[0];
                if pct <= 100 {
                    let mut name_buf = [0u16; 256];
                    let mut n_sz: u32 = 0;
                    let mut n_type: u32 = 0;
                    let got_friendly = get_prop(
                        hdev,
                        &dev,
                        &key_friendly,
                        &mut n_type,
                        name_buf.as_mut_ptr() as *mut u8,
                        (name_buf.len() * 2) as u32,
                        &mut n_sz,
                        0,
                    )
                    .as_bool();
                    let name = if got_friendly && n_sz > 2 {
                        from_wide_nul(&name_buf)
                    } else if get_prop(
                        hdev,
                        &dev,
                        &key_name,
                        &mut n_type,
                        name_buf.as_mut_ptr() as *mut u8,
                        (name_buf.len() * 2) as u32,
                        &mut n_sz,
                        0,
                    )
                    .as_bool()
                        && n_sz > 2
                    {
                        from_wide_nul(&name_buf)
                    } else {
                        String::new()
                    };
                    if !name.is_empty() {
                        found.push((name, pct));
                    }
                }
            }
        }
        let _ = destroy_list(hdev);
    }
    found
}

pub fn list_bluetooth_devices() -> Vec<BtDevice> {
    let pnp_bats = read_pnp_bt_batteries();
    let mut out: Vec<BtDevice> = Vec::new();

    unsafe {
        let dll = to_wide("BluetoothAPIs.dll");
        if let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) {
            if let (Some(p_first), Some(p_next), Some(p_close)) = (
                GetProcAddress(hmod, PCSTR(b"BluetoothFindFirstDevice\0".as_ptr())),
                GetProcAddress(hmod, PCSTR(b"BluetoothFindNextDevice\0".as_ptr())),
                GetProcAddress(hmod, PCSTR(b"BluetoothFindDeviceClose\0".as_ptr())),
            ) {
                let find_first: BtFindFirstFn = std::mem::transmute(p_first);
                let find_next: BtFindNextFn = std::mem::transmute(p_next);
                let find_close: BtFindCloseFn = std::mem::transmute(p_close);

                let params = BluetoothDeviceSearchParams {
                    dwSize: std::mem::size_of::<BluetoothDeviceSearchParams>() as u32,
                    fReturnAuthenticated: BOOL(1),
                    fReturnRemembered: BOOL(1),
                    fReturnUnknown: BOOL(0),
                    fReturnConnected: BOOL(1),
                    fIssueInquiry: BOOL(0),
                    cTimeoutMultiplier: 0,
                    hRadio: null_mut(),
                };
                let mut info: BluetoothDeviceInfo = std::mem::zeroed();
                info.dwSize = std::mem::size_of::<BluetoothDeviceInfo>() as u32;

                let hfind = find_first(&params, &mut info);
                if !hfind.is_null() {
                    loop {
                        let name = from_wide_nul(&info.szName).trim().to_string();
                        if !name.is_empty() {
                            let low = name.to_lowercase();
                            let bat = pnp_bats
                                .iter()
                                .find(|(pn, _)| {
                                    let pl = pn.to_lowercase();
                                    pl.contains(&low) || low.contains(&pl)
                                })
                                .map(|(_, p)| *p);
                            out.push(BtDevice {
                                name,
                                address: info.address,
                                connected: info.fConnected.as_bool(),
                                battery_pct: bat,
                            });
                        }
                        info.dwSize = std::mem::size_of::<BluetoothDeviceInfo>() as u32;
                        if !find_next(hfind, &mut info).as_bool() {
                            break;
                        }
                    }
                    let _ = find_close(hfind);
                }
            }
        }
    }

    // Also include any PnP wireless battery device not listed by classic Bluetooth (e.g. BLE mouse/headphones)
    for (pname, pct) in &pnp_bats {
        let pl = pname.to_lowercase();
        let exists = out.iter().any(|d| {
            let dl = d.name.to_lowercase();
            dl.contains(&pl) || pl.contains(&dl)
        });
        if !exists {
            let clean = pname
                .replace(" Hands-Free AG", "")
                .replace(" Hands-Free", "")
                .replace(" Avrcp Transport", "")
                .trim()
                .to_string();
            if !clean.is_empty() && !out.iter().any(|d| d.name.eq_ignore_ascii_case(&clean)) {
                out.push(BtDevice {
                    name: clean,
                    address: 0,
                    connected: true,
                    battery_pct: Some(*pct),
                });
            }
        }
    }

    out.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.battery_pct.is_some().cmp(&a.battery_pct.is_some()))
            .then_with(|| a.name.cmp(&b.name))
    });
    out.truncate(10);
    out
}

/// Attempts to connect or disconnect Bluetooth audio services (A2DP + HFP) for a paired device.
pub fn toggle_bt_device_audio(address: u64, connect: bool) -> bool {
    if address == 0 {
        return false;
    }
    unsafe {
        let dll = to_wide("BluetoothAPIs.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) else {
            return false;
        };
        let Some(p_set) = GetProcAddress(hmod, PCSTR(b"BluetoothSetServiceState\0".as_ptr()))
        else {
            return false;
        };
        let set_svc: BtSetServiceStateFn = std::mem::transmute(p_set);
        let mut info: BluetoothDeviceInfo = std::mem::zeroed();
        info.dwSize = std::mem::size_of::<BluetoothDeviceInfo>() as u32;
        info.address = address;

        let flags: u32 = if connect { 0x01 } else { 0x00 }; // BLUETOOTH_SERVICE_ENABLE / DISABLE
        // AudioSinkServiceClass_UUID (A2DP) & HandsfreeServiceClass_UUID (HFP)
        let a2dp = GUID::from_u128(0x0000110B_0000_1000_8000_00805F9B34FB);
        let hfp = GUID::from_u128(0x0000111E_0000_1000_8000_00805F9B34FB);
        let r1 = set_svc(null_mut(), &info, &a2dp, flags);
        let r2 = set_svc(null_mut(), &info, &hfp, flags);
        r1 == 0 || r2 == 0
    }
}

// ============================================================================
// 3. Shared HTTPS Fetcher + Live Synced Lyrics (`lrclib.net`)
// ============================================================================

fn url_encode(s: &str) -> String {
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

pub fn https_get_bytes(
    host_str: &str,
    path_str: &str,
    extra_headers: Option<&str>,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    unsafe {
        let ua = to_wide("AetherSuite/3.0 (Windows 11; Rust)");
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
        let _ = WinHttpSetTimeouts(h_session, 6000, 6000, 10000, 15000);
        let redir: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        let _ = WinHttpSetOption(
            Some(h_session),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redir.to_ne_bytes()),
        );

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

        if let Some(hdrs) = extra_headers {
            let hw = to_wide(hdrs);
            let _ = WinHttpAddRequestHeaders(h_req, &hw[..hw.len() - 1], WINHTTP_ADDREQ_FLAG_ADD);
        }

        let mut body = Vec::new();
        let sent = WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok();
        if sent && WinHttpReceiveResponse(h_req, null_mut()).is_ok() {
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = avail.min(32768);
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
                if body.len() > max_bytes {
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
            Some(body)
        }
    }
}

fn parse_https_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    Some((rest[..slash].to_string(), rest[slash..].to_string()))
}

#[derive(Clone, Debug)]
pub struct LyricLine {
    pub time_sec: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct LyricsTrack {
    pub track_key: String,
    pub is_synced: bool,
    pub lines: Vec<LyricLine>,
}

fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let mut s = line.trim();
        let mut times = Vec::new();
        while s.starts_with('[') {
            if let Some(end) = s.find(']') {
                let tag = &s[1..end];
                if let Some(colon) = tag.find(':') {
                    if let (Ok(mm), Ok(ss)) = (
                        tag[..colon].trim().parse::<f64>(),
                        tag[colon + 1..].trim().parse::<f64>(),
                    ) {
                        times.push(mm * 60.0 + ss);
                    }
                }
                s = &s[end + 1..];
            } else {
                break;
            }
        }
        let text = s.trim();
        if !text.is_empty() {
            for t in times {
                lines.push(LyricLine {
                    time_sec: t,
                    text: text.to_string(),
                });
            }
        }
    }
    lines.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
    lines
}

fn clean_track_title(raw: &str) -> String {
    let mut s = raw.to_string();
    for pat in ["(Official Video)", "(Official Audio)", "(Lyrics)", "[Official Video]", "(feat.", " - Topic"] {
        if let Some(pos) = s.to_lowercase().find(&pat.to_lowercase()) {
            s.truncate(pos);
        }
    }
    s.trim().to_string()
}

pub fn fetch_synced_lyrics(track_key: &str, artist: &str, title: &str) -> Option<LyricsTrack> {
    let clean_t = clean_track_title(title);
    let clean_a = artist.replace(" - Topic", "").trim().to_string();
    if clean_t.is_empty() {
        return None;
    }

    // 1. Exact lookup on lrclib.net
    let path = format!(
        "/api/get?artist_name={}&track_name={}",
        url_encode(&clean_a),
        url_encode(&clean_t)
    );
    let mut json_val: Option<Value> = https_get_bytes("lrclib.net", &path, None, 256 * 1024)
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v.get("syncedLyrics").is_some() || v.get("plainLyrics").is_some());

    // 2. Fallback to search endpoint if exact match missed
    if json_val.is_none() {
        let q = if clean_a.is_empty() {
            clean_t.clone()
        } else {
            format!("{} {}", clean_a, clean_t)
        };
        let spath = format!("/api/search?q={}", url_encode(&q));
        if let Some(bytes) = https_get_bytes("lrclib.net", &spath, None, 256 * 1024) {
            if let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(&bytes) {
                json_val = arr
                    .iter()
                    .find(|v| {
                        v.get("syncedLyrics")
                            .and_then(|x| x.as_str())
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false)
                    })
                    .or_else(|| arr.first())
                    .cloned();
            }
        }
    }

    let v = json_val?;
    if let Some(synced) = v.get("syncedLyrics").and_then(|x| x.as_str()) {
        let lines = parse_lrc(synced);
        if !lines.is_empty() {
            return Some(LyricsTrack {
                track_key: track_key.to_string(),
                is_synced: true,
                lines,
            });
        }
    }
    if let Some(plain) = v.get("plainLyrics").and_then(|x| x.as_str()) {
        let lines: Vec<LyricLine> = plain
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .enumerate()
            .map(|(i, l)| LyricLine {
                time_sec: (i as f64) * 3.5,
                text: l.to_string(),
            })
            .collect();
        if !lines.is_empty() {
            return Some(LyricsTrack {
                track_key: track_key.to_string(),
                is_synced: false,
                lines,
            });
        }
    }
    None
}

// ============================================================================
// 4. GitHub Releases Auto-Updater (`domrobo/Widgets`)
// ============================================================================

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub exe_download_url: Option<String>,
    pub is_newer: bool,
}

fn parse_semver(tag: &str) -> (u32, u32, u32) {
    let t = tag.trim().trim_start_matches(['v', 'V']);
    let mut parts = t.split('.');
    let a = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let b = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let c = parts
        .next()
        .and_then(|x| x.split('-').next())
        .and_then(|x| x.parse().ok())
        .unwrap_or(0);
    (a, b, c)
}

pub fn check_github_release() -> Result<ReleaseInfo, String> {
    let bytes = https_get_bytes(
        "api.github.com",
        "/repos/domrobo/Widgets/releases/latest",
        Some("Accept: application/vnd.github+json\r\n"),
        256 * 1024,
    )
    .ok_or_else(|| "GitHub API unavailable".to_string())?;

    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let Some(tag) = v.get("tag_name").and_then(|x| x.as_str()) else {
        if let Some(msg) = v.get("message").and_then(|x| x.as_str()) {
            return Err(msg.to_string());
        }
        return Err("No releases published yet".to_string());
    };
    let html_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or("https://github.com/domrobo/Widgets/releases")
        .to_string();

    let mut exe_url = None;
    if let Some(assets) = v.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if name.eq_ignore_ascii_case("AetherSuite.exe") {
                exe_url = a
                    .get("browser_download_url")
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string());
                break;
            }
        }
    }

    let is_newer = parse_semver(tag) > parse_semver(APP_VERSION);
    Ok(ReleaseInfo {
        tag_name: tag.to_string(),
        html_url,
        exe_download_url: exe_url,
        is_newer,
    })
}

pub fn download_and_apply_update(download_url: &str) -> Result<(), String> {
    let (host, path) =
        parse_https_url(download_url).ok_or_else(|| "Invalid download URL".to_string())?;
    let bytes = https_get_bytes(&host, &path, None, 25 * 1024 * 1024)
        .ok_or_else(|| "Failed to download AetherSuite.exe".to_string())?;
    if bytes.len() < 100_000 || &bytes[..2] != b"MZ" {
        return Err("Downloaded file is not a valid Windows executable".to_string());
    }

    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let new_exe = cur_exe.with_extension("exe.new");
    let old_exe = cur_exe.with_extension("exe.old");

    std::fs::write(&new_exe, &bytes).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&old_exe);
    std::fs::rename(&cur_exe, &old_exe).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(&new_exe, &cur_exe) {
        let _ = std::fs::rename(&old_exe, &cur_exe);
        return Err(e.to_string());
    }

    broadcast_msg(MSG_SUITE_QUIT_ALL, 0);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let _ = std::process::Command::new(&cur_exe)
        .current_dir(exe_dir())
        .spawn();
    std::process::exit(0);
}

// ============================================================================
// 5. Ecosystem Palette Synchronisation (Windows 11 DWM, Terminal, VS Code)
// ============================================================================

fn rgb_hex(r: u8, g: u8, b: u8) -> String {
    format!("#{:02x}{:02x}{:02x}", r, g, b)
}

fn reg_write_hkcu_dword(subkey: &str, name: &str, val: u32) {
    unsafe {
        let sk = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_WRITE, &mut hkey).is_ok() {
            let vn = to_wide(name);
            let bytes = val.to_le_bytes();
            let _ = RegSetValueExW(hkey, PCWSTR(vn.as_ptr()), 0, REG_DWORD, Some(&bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

pub fn apply_ecosystem_palette_sync(
    accent: Color,
    sync_windows: bool,
    sync_terminal: bool,
    sync_vscode: bool,
) {
    let r = accent.r();
    let g = accent.g();
    let b = accent.b();

    // 1. Windows 11 DWM Accent Color
    if sync_windows {
        let abgr: u32 = 0xFF00_0000 | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);
        let argb: u32 = 0xC400_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        reg_write_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor", abgr);
        reg_write_hkcu_dword(
            "Software\\Microsoft\\Windows\\DWM",
            "ColorizationColor",
            argb,
        );
        reg_write_hkcu_dword(
            "Software\\Microsoft\\Windows\\DWM",
            "ColorizationAfterglow",
            argb,
        );
        reg_write_hkcu_dword(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent",
            "AccentColorMenu",
            abgr,
        );
        unsafe {
            let _ = SendNotifyMessageW(
                HWND_BROADCAST,
                WM_DWMCOLORIZATIONCOLORCHANGED,
                WPARAM(argb as usize),
                LPARAM(1),
            );
            let imm = to_wide("ImmersiveColorSet");
            let _ = SendNotifyMessageW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(imm.as_ptr() as isize),
            );
        }
    }

    // 2. Windows Terminal Adaptive Color Scheme
    if sync_terminal {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let candidates = [
                PathBuf::from(&local)
                    .join("Packages\\Microsoft.WindowsTerminal_8wekyb3d8bbwe\\LocalState\\settings.json"),
                PathBuf::from(&local)
                    .join("Packages\\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\\LocalState\\settings.json"),
                PathBuf::from(&local).join("Microsoft\\Windows Terminal\\settings.json"),
            ];
            for path in candidates {
                if !path.is_file() {
                    continue;
                }
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    if let Ok(mut root) = serde_json::from_str::<Value>(&raw) {
                        let bg_r = (r as u32 / 14 + 9).min(30) as u8;
                        let bg_g = (g as u32 / 14 + 10).min(30) as u8;
                        let bg_b = (b as u32 / 14 + 14).min(34) as u8;
                        let acc_hex = rgb_hex(r, g, b);
                        let scheme = json!({
                            "name": "Aether Sync",
                            "background": rgb_hex(bg_r, bg_g, bg_b),
                            "foreground": "#EBF0FA",
                            "cursorColor": acc_hex,
                            "selectionBackground": rgb_hex((r as u32 / 3) as u8, (g as u32 / 3) as u8, (b as u32 / 3) as u8),
                            "black": "#151822",
                            "red": "#F38BA8",
                            "green": "#A6E3A1",
                            "yellow": "#F9E2AF",
                            "blue": acc_hex,
                            "purple": "#CBA6F7",
                            "cyan": "#89DCEB",
                            "white": "#CDD6F4",
                            "brightBlack": "#585B70",
                            "brightRed": "#F38BA8",
                            "brightGreen": "#A6E3A1",
                            "brightYellow": "#F9E2AF",
                            "brightBlue": acc_hex,
                            "brightPurple": "#CBA6F7",
                            "brightCyan": "#94E2D5",
                            "brightWhite": "#FFFFFF"
                        });
                        if let Some(obj) = root.as_object_mut() {
                            let schemes = obj
                                .entry("schemes")
                                .or_insert_with(|| Value::Array(Vec::new()));
                            if let Some(arr) = schemes.as_array_mut() {
                                if let Some(slot) = arr
                                    .iter_mut()
                                    .find(|s| s.get("name").and_then(|n| n.as_str()) == Some("Aether Sync"))
                                {
                                    *slot = scheme;
                                } else {
                                    arr.push(scheme);
                                }
                            }
                            let profiles = obj
                                .entry("profiles")
                                .or_insert_with(|| Value::Object(Map::new()));
                            if let Some(p_obj) = profiles.as_object_mut() {
                                let defs = p_obj
                                    .entry("defaults")
                                    .or_insert_with(|| Value::Object(Map::new()));
                                if let Some(d_obj) = defs.as_object_mut() {
                                    d_obj.insert(
                                        "colorScheme".to_string(),
                                        Value::String("Aether Sync".to_string()),
                                    );
                                }
                            }
                        }
                        if let Ok(out) = serde_json::to_string_pretty(&root) {
                            let _ = std::fs::write(&path, out);
                        }
                    }
                }
            }
        }
    }

    // 3. VS Code Accent Highlights Sync (`workbench.colorCustomizations`)
    if sync_vscode {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let path = PathBuf::from(appdata).join("Code\\User\\settings.json");
            if let Ok(raw) = std::fs::read_to_string(&path) {
                if let Ok(mut root) = serde_json::from_str::<Value>(&raw) {
                    let acc_hex = rgb_hex(r, g, b);
                    let dim_hex = rgb_hex(
                        ((r as u32) * 3 / 5) as u8,
                        ((g as u32) * 3 / 5) as u8,
                        ((b as u32) * 3 / 5) as u8,
                    );
                    if let Some(obj) = root.as_object_mut() {
                        let cust = obj
                            .entry("workbench.colorCustomizations")
                            .or_insert_with(|| Value::Object(Map::new()));
                        if let Some(c_obj) = cust.as_object_mut() {
                            c_obj.insert("focusBorder".to_string(), Value::String(acc_hex.clone()));
                            c_obj.insert(
                                "activityBarBadge.background".to_string(),
                                Value::String(acc_hex.clone()),
                            );
                            c_obj.insert(
                                "tab.activeBorderTop".to_string(),
                                Value::String(acc_hex.clone()),
                            );
                            c_obj.insert(
                                "statusBarItem.remoteBackground".to_string(),
                                Value::String(dim_hex.clone()),
                            );
                            c_obj.insert(
                                "textLink.foreground".to_string(),
                                Value::String(acc_hex.clone()),
                            );
                            c_obj.insert(
                                "button.background".to_string(),
                                Value::String(dim_hex),
                            );
                        }
                    }
                    if let Ok(out) = serde_json::to_string_pretty(&root) {
                        let _ = std::fs::write(&path, out);
                    }
                }
            }
        }
    }
}
