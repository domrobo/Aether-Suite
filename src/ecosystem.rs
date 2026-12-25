//! Native Win32/WinHTTP backends for Aether Suite v3.0:
//! - Wi-Fi network scanner & 1-click connect/disconnect (`wlanapi.dll`)
//! - Bluetooth paired/connected device list + real PnP Battery % (`BluetoothAPIs.dll` + `setupapi.dll`)
//! - Live synced LRC lyrics fetcher (`lrclib.net`, zero API keys)
//! - GitHub Releases 1-click self-updater (`api.github.com/repos/domrobo/Widgets/releases/latest`)
//! - Ecosystem Palette Synchronisation (Windows 11 DWM Accent, Windows Terminal, VS Code)

#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use serde_json::Value;
use windows::core::{GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::gdip::Color;
use crate::services::preview::zip_deflate::{zip_extract_entry_verified, zip_list_entries_from_file};
use crate::services::theme_sync::{
    sync_vscode_accent, sync_windows_dwm, sync_windows_terminal, SyncPalette,
};
use crate::suite_ipc::{stop_all_modules, wait_all_modules_stopped};
use crate::win_utils::{from_wide_nul, to_wide, unix_millis_stamp};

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

#[derive(Clone, Copy)]
struct WlanApi {
    open: WlanOpenHandleFn,
    close: WlanCloseHandleFn,
    free: WlanFreeMemoryFn,
    enum_if: WlanEnumInterfacesFn,
    avail_list: WlanGetAvailableNetworkListFn,
    connect: WlanConnectFn,
    disconnect: WlanDisconnectFn,
}

fn wlan_api() -> Option<WlanApi> {
    static CACHE: std::sync::OnceLock<Option<WlanApi>> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let dll = to_wide("wlanapi.dll");
        let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
        let p_open = GetProcAddress(hmod, PCSTR(b"WlanOpenHandle\0".as_ptr()))?;
        let p_close = GetProcAddress(hmod, PCSTR(b"WlanCloseHandle\0".as_ptr()))?;
        let p_free = GetProcAddress(hmod, PCSTR(b"WlanFreeMemory\0".as_ptr()))?;
        let p_enum = GetProcAddress(hmod, PCSTR(b"WlanEnumInterfaces\0".as_ptr()))?;
        let p_list = GetProcAddress(hmod, PCSTR(b"WlanGetAvailableNetworkList\0".as_ptr()))?;
        let p_conn = GetProcAddress(hmod, PCSTR(b"WlanConnect\0".as_ptr()))?;
        let p_disc = GetProcAddress(hmod, PCSTR(b"WlanDisconnect\0".as_ptr()))?;
        Some(WlanApi {
            open: std::mem::transmute(p_open),
            close: std::mem::transmute(p_close),
            free: std::mem::transmute(p_free),
            enum_if: std::mem::transmute(p_enum),
            avail_list: std::mem::transmute(p_list),
            connect: std::mem::transmute(p_conn),
            disconnect: std::mem::transmute(p_disc),
        })
    })
}

pub fn list_wifi_networks() -> Vec<WifiNetwork> {
    let mut out: Vec<WifiNetwork> = Vec::new();
    let Some(api) = wlan_api() else {
        return out;
    };
    unsafe {
        let mut neg_ver: u32 = 0;
        let mut client: *mut c_void = null_mut();
        if (api.open)(2, null_mut(), &mut neg_ver, &mut client) != 0 || client.is_null() {
            return out;
        }

        let mut if_list: *mut WlanInterfaceInfoList = null_mut();
        if (api.enum_if)(client, null_mut(), &mut if_list) == 0 && !if_list.is_null() {
            let if_count = (*if_list).num_items as usize;
            let if_ptr = (*if_list).items.as_ptr();
            for i in 0..if_count {
                let iface = &*if_ptr.add(i);
                let mut net_list: *mut WlanAvailableNetworkList = null_mut();
                if (api.avail_list)(client, &iface.guid, 0, null_mut(), &mut net_list) == 0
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
                    (api.free)(net_list as *mut c_void);
                }
            }
            (api.free)(if_list as *mut c_void);
        }

        let _ = (api.close)(client, null_mut());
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

/// Connects to a saved Wi-Fi profile by SSID across all WLAN adapters, resolving any custom
/// Windows WLAN profile name associated with the matching SSID.
pub fn connect_wifi_network(ssid: &str) -> bool {
    let Some(api) = wlan_api() else {
        return false;
    };
    unsafe {
        let mut neg_ver: u32 = 0;
        let mut client: *mut c_void = null_mut();
        if (api.open)(2, null_mut(), &mut neg_ver, &mut client) != 0 || client.is_null() {
            return false;
        }
        let mut ok = false;
        let mut if_list: *mut WlanInterfaceInfoList = null_mut();
        if (api.enum_if)(client, null_mut(), &mut if_list) == 0 && !if_list.is_null() {
            let if_count = (*if_list).num_items as usize;
            let if_ptr = (*if_list).items.as_ptr();
            for i in 0..if_count {
                let iface = &*if_ptr.add(i);
                // Look up the actual saved profile_name for this SSID on this adapter
                let mut resolved_profile: Option<String> = None;
                let mut matched_ssid_struct: Option<Dot11Ssid> = None;
                let mut net_list: *mut WlanAvailableNetworkList = null_mut();
                if (api.avail_list)(client, &iface.guid, 0, null_mut(), &mut net_list) == 0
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
                        let net_ssid = String::from_utf8_lossy(&net.dot11_ssid.ssid[..slen])
                            .trim()
                            .to_string();
                        if net_ssid == ssid {
                            matched_ssid_struct = Some(Dot11Ssid {
                                len: net.dot11_ssid.len,
                                ssid: net.dot11_ssid.ssid,
                            });
                            let pname = from_wide_nul(&net.profile_name);
                            if !pname.is_empty() {
                                resolved_profile = Some(pname);
                                break;
                            }
                        }
                    }
                    (api.free)(net_list as *mut c_void);
                }

                let prof_str = resolved_profile.as_deref().unwrap_or(ssid);
                let prof_w = to_wide(prof_str);
                let ssid_ptr = matched_ssid_struct
                    .as_ref()
                    .map(|s| s as *const Dot11Ssid)
                    .unwrap_or(null());
                let params = WlanConnectionParameters {
                    wlan_connection_mode: 0, // wlan_connection_mode_profile
                    profile: PCWSTR(prof_w.as_ptr()),
                    dot11_ssid: ssid_ptr,
                    desired_bssid_list: null(),
                    dot11_bss_type: 1, // infrastructure
                    flags: 0,
                };
                if (api.connect)(client, &iface.guid, &params, null_mut()) == 0 {
                    ok = true;
                    break;
                }
            }
            (api.free)(if_list as *mut c_void);
        }
        let _ = (api.close)(client, null_mut());
        ok
    }
}

pub fn disconnect_wifi() {
    let Some(api) = wlan_api() else {
        return;
    };
    unsafe {
        let mut neg_ver: u32 = 0;
        let mut client: *mut c_void = null_mut();
        if (api.open)(2, null_mut(), &mut neg_ver, &mut client) == 0 && !client.is_null() {
            let mut if_list: *mut WlanInterfaceInfoList = null_mut();
            if (api.enum_if)(client, null_mut(), &mut if_list) == 0 && !if_list.is_null() {
                let n = (*if_list).num_items as usize;
                for i in 0..n {
                    let iface = &*(*if_list).items.as_ptr().add(i);
                    let _ = (api.disconnect)(client, &iface.guid, null_mut());
                }
                (api.free)(if_list as *mut c_void);
            }
            let _ = (api.close)(client, null_mut());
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

#[derive(Clone, Copy)]
struct SetupApi {
    get_devs: SetupDiGetClassDevsWFn,
    enum_info: SetupDiEnumDeviceInfoFn,
    get_prop: SetupDiGetDevicePropertyWFn,
    destroy_list: SetupDiDestroyDeviceInfoListFn,
}

fn setup_api() -> Option<SetupApi> {
    static CACHE: std::sync::OnceLock<Option<SetupApi>> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let dll = to_wide("setupapi.dll");
        let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
        let p_get = GetProcAddress(hmod, PCSTR(b"SetupDiGetClassDevsW\0".as_ptr()))?;
        let p_enum = GetProcAddress(hmod, PCSTR(b"SetupDiEnumDeviceInfo\0".as_ptr()))?;
        let p_prop = GetProcAddress(hmod, PCSTR(b"SetupDiGetDevicePropertyW\0".as_ptr()))?;
        let p_dest = GetProcAddress(hmod, PCSTR(b"SetupDiDestroyDeviceInfoList\0".as_ptr()))?;
        Some(SetupApi {
            get_devs: std::mem::transmute(p_get),
            enum_info: std::mem::transmute(p_enum),
            get_prop: std::mem::transmute(p_prop),
            destroy_list: std::mem::transmute(p_dest),
        })
    })
}

#[derive(Clone, Copy)]
struct BtApi {
    find_first: BtFindFirstFn,
    find_next: BtFindNextFn,
    find_close: BtFindCloseFn,
    set_service: Option<BtSetServiceStateFn>,
}

fn bt_api() -> Option<BtApi> {
    static CACHE: std::sync::OnceLock<Option<BtApi>> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let dll = to_wide("BluetoothAPIs.dll");
        let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
        let p_first = GetProcAddress(hmod, PCSTR(b"BluetoothFindFirstDevice\0".as_ptr()))?;
        let p_next = GetProcAddress(hmod, PCSTR(b"BluetoothFindNextDevice\0".as_ptr()))?;
        let p_close = GetProcAddress(hmod, PCSTR(b"BluetoothFindDeviceClose\0".as_ptr()))?;
        let p_set = GetProcAddress(hmod, PCSTR(b"BluetoothSetServiceState\0".as_ptr()));
        Some(BtApi {
            find_first: std::mem::transmute(p_first),
            find_next: std::mem::transmute(p_next),
            find_close: std::mem::transmute(p_close),
            set_service: p_set.map(|f| std::mem::transmute(f)),
        })
    })
}

/// Reads live Bluetooth / wireless PnP battery percentages from Windows `DEVPKEY_Bluetooth_Battery`
/// (`{104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2`).
fn read_pnp_bt_batteries() -> Vec<(String, u8)> {
    let mut found = Vec::new();
    let Some(api) = setup_api() else {
        return found;
    };
    unsafe {
        // DIGCF_PRESENT (0x02) | DIGCF_ALLCLASSES (0x04)
        let hdev = (api.get_devs)(null(), PCWSTR::null(), HWND::default(), 0x06);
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
            if !(api.enum_info)(hdev, idx, &mut dev).as_bool() {
                break;
            }
            idx += 1;

            let mut prop_type: u32 = 0;
            let mut bat_buf = [0u8; 8];
            let mut req_sz: u32 = 0;
            if (api.get_prop)(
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
                    let got_friendly = (api.get_prop)(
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
                    } else if (api.get_prop)(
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
        let _ = (api.destroy_list)(hdev);
    }
    found
}

pub fn list_bluetooth_devices() -> Vec<BtDevice> {
    let pnp_bats = read_pnp_bt_batteries();
    let mut out: Vec<BtDevice> = Vec::new();

    if let Some(api) = bt_api() {
        unsafe {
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

            let hfind = (api.find_first)(&params, &mut info);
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
                    if !(api.find_next)(hfind, &mut info).as_bool() {
                        break;
                    }
                }
                let _ = (api.find_close)(hfind);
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
    let Some(set_svc) = bt_api().and_then(|a| a.set_service) else {
        return false;
    };
    unsafe {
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

/// Sends a lightweight HTTPS HEAD/GET probe without following redirects and returns
/// `(http_status_code, optional_location_header)`. Used to query GitHub web release redirects
/// and verify release assets with zero REST API rate-limit consumption.
fn https_probe_no_redirect(host_str: &str, path_str: &str, verb_str: &str) -> Option<(u32, Option<String>)> {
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
        let _ = WinHttpSetTimeouts(h_session, 5000, 5000, 8000, 10000);
        let redir: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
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

        let verb = to_wide(verb_str);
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

        let mut result = None;
        if WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_req, null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
            let got_status = WinHttpQueryHeaders(
                h_req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut status_len,
                null_mut(),
            )
            .is_ok();

            let mut loc_buf = vec![0u16; 1024];
            let mut loc_bytes: u32 = (loc_buf.len() * 2) as u32;
            let loc = if WinHttpQueryHeaders(
                h_req,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(loc_buf.as_mut_ptr() as *mut c_void),
                &mut loc_bytes,
                null_mut(),
            )
            .is_ok()
            {
                let s = from_wide_nul(&loc_buf);
                if s.is_empty() { None } else { Some(s) }
            } else {
                None
            };

            if got_status {
                result = Some((status, loc));
            }
        }

        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);
        result
    }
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

pub(crate) fn clean_track_title(raw: &str) -> String {
    let mut s = raw.to_string();
    for pat in [
        "(Official Video)",
        "(Official Audio)",
        "(Lyrics)",
        "[Official Video]",
        "(feat.",
        " - Topic",
    ] {
        if let Some((byte_idx, _)) = s.char_indices().find(|&(i, _)| {
            s.get(i..i + pat.len())
                .is_some_and(|sub| sub.eq_ignore_ascii_case(pat))
        }) {
            s.truncate(byte_idx);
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

fn extract_tag_from_redirect_url(location: &str) -> Option<String> {
    let marker = "/releases/tag/";
    let idx = location.find(marker)?;
    let rest = &location[idx + marker.len()..];
    let tag = rest.split(['/', '?', '#', '"', '\'']).next()?.trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag.to_string())
    }
}

fn extract_tag_from_releases_atom(xml: &str) -> Option<String> {
    let entry_start = xml.find("<entry>")?;
    let entry = &xml[entry_start..];
    if let Some(tag) = extract_tag_from_redirect_url(entry) {
        return Some(tag);
    }
    let t_start = entry.find("<title>")?;
    let after = &entry[t_start + 7..];
    let t_end = after.find("</title>")?;
    let title = after[..t_end].trim();
    if title.is_empty() {
        None
    } else {
        Some(title.to_string())
    }
}

fn verify_release_exe_asset(tag: &str) -> Option<String> {
    let candidates = [
        format!("/domrobo/Widgets/releases/download/{}/AetherSuite.exe", tag),
        format!(
            "/domrobo/Widgets/releases/download/{}/AetherSuite-win64-portable.zip",
            tag
        ),
        format!(
            "/domrobo/Widgets/releases/download/{}/AetherSuite-{}-win64-portable.zip",
            tag, tag
        ),
    ];
    for dl_path in candidates {
        if let Some((status, _)) = https_probe_no_redirect("github.com", &dl_path, "HEAD") {
            if matches!(status, 200 | 301 | 302 | 303 | 307 | 308) {
                return Some(format!("https://github.com{}", dl_path));
            }
        }
    }
    None
}

fn is_valid_pe_executable(bytes: &[u8]) -> bool {
    if bytes.len() < 100_000 || &bytes[..2] != b"MZ" {
        return false;
    }
    let pe_off = u32::from_le_bytes([bytes[60], bytes[61], bytes[62], bytes[63]]) as usize;
    // PE signature (4 bytes) + COFF File Header (20 bytes) = 24 bytes
    let Some(opt_off) = pe_off.checked_add(24) else {
        return false;
    };
    if opt_off > bytes.len() || &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return false;
    }
    let num_sections = u16::from_le_bytes([bytes[pe_off + 6], bytes[pe_off + 7]]) as usize;
    let opt_hdr_size = u16::from_le_bytes([bytes[pe_off + 20], bytes[pe_off + 21]]) as usize;
    if num_sections == 0 || num_sections > 96 {
        return false;
    }
    let Some(sec_table) = opt_off.checked_add(opt_hdr_size) else {
        return false;
    };
    let Some(sec_table_end) = sec_table.checked_add(num_sections * 40) else {
        return false;
    };
    if sec_table_end > bytes.len() {
        return false;
    }
    let mut has_backed_section = false;
    for i in 0..num_sections {
        let sh = sec_table + i * 40;
        let raw_size =
            u32::from_le_bytes([bytes[sh + 16], bytes[sh + 17], bytes[sh + 18], bytes[sh + 19]])
                as usize;
        let raw_ptr =
            u32::from_le_bytes([bytes[sh + 20], bytes[sh + 21], bytes[sh + 22], bytes[sh + 23]])
                as usize;
        if raw_size > 0 && raw_ptr > 0 {
            has_backed_section = true;
            let Some(end) = raw_ptr.checked_add(raw_size) else {
                return false;
            };
            if end > bytes.len() {
                return false;
            }
        }
    }
    has_backed_section
}

/// Validates a downloaded release payload (either raw `AetherSuite.exe` or a portable `.zip`
/// release archive containing `AetherSuite.exe`) and returns the verified PE executable bytes.
pub fn extract_exe_from_update_payload(payload: &[u8]) -> Result<Vec<u8>, String> {
    const MAX_UPDATE_EXE_BYTES: usize = 96 * 1024 * 1024;
    if payload.len() >= 2 && &payload[..2] == b"MZ" {
        if is_valid_pe_executable(payload) {
            return Ok(payload.to_vec());
        }
        return Err("Downloaded executable failed PE section integrity validation".to_string());
    }
    if payload.len() >= 4 && &payload[..4] == b"PK\x03\x04" {
        let tmp_zip = std::env::temp_dir().join(format!(
            "AetherSuite_update_{}_{}.zip",
            std::process::id(),
            unix_millis_stamp()
        ));
        std::fs::write(&tmp_zip, payload).map_err(|e| e.to_string())?;
        let res = (|| -> Result<Vec<u8>, String> {
            let entries = zip_list_entries_from_file(&tmp_zip)
                .ok_or_else(|| "Failed to read portable release ZIP".to_string())?;
            let exe_name = entries
                .iter()
                .find(|e| {
                    let fname = e.name.rsplit(['/', '\\']).next().unwrap_or(&e.name);
                    fname.eq_ignore_ascii_case("AetherSuite.exe")
                })
                .map(|e| e.name.clone())
                .ok_or_else(|| "AetherSuite.exe not found inside release ZIP".to_string())?;
            let exe_bytes =
                zip_extract_entry_verified(&tmp_zip, &entries, &exe_name, MAX_UPDATE_EXE_BYTES)
                    .ok_or_else(|| {
                        "Failed to extract or verify CRC-32 of AetherSuite.exe from release ZIP"
                            .to_string()
                    })?;
            if !is_valid_pe_executable(&exe_bytes) {
                return Err(
                    "Extracted AetherSuite.exe failed PE section integrity validation".to_string(),
                );
            }
            Ok(exe_bytes)
        })();
        let _ = std::fs::remove_file(&tmp_zip);
        return res;
    }
    Err("Downloaded file is neither a valid Windows executable nor a ZIP release".to_string())
}

/// Downloads a binary asset over HTTPS, explicitly following cross-host redirects (GitHub -> S3 CDN)
/// and verifying HTTP 200 with a generous 60s receive timeout.
fn https_download_follow_redirects(initial_url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut cur_url = initial_url.to_string();
    for _hop in 0..6 {
        let (host_str, path_str) =
            parse_https_url(&cur_url).ok_or_else(|| format!("Invalid HTTPS URL: {}", cur_url))?;
        let hop_res = unsafe {
            let ua = to_wide("AetherSuite/3.1 (Windows 11; Rust)");
            let h_session = WinHttpOpen(
                PCWSTR(ua.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if h_session.is_null() {
                return Err("WinHttpOpen failed".to_string());
            }
            let _ = WinHttpSetTimeouts(h_session, 10_000, 10_000, 15_000, 60_000);
            let redir: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            let _ = WinHttpSetOption(
                Some(h_session),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&redir.to_ne_bytes()),
            );

            let host = to_wide(&host_str);
            let h_connect = WinHttpConnect(h_session, PCWSTR(host.as_ptr()), 443, 0);
            if h_connect.is_null() {
                let _ = WinHttpCloseHandle(h_session);
                return Err(format!("Cannot connect to {}", host_str));
            }
            let verb = to_wide("GET");
            let path = to_wide(&path_str);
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
                return Err("WinHttpOpenRequest failed".to_string());
            }
            let hdr = to_wide("Accept: application/octet-stream\r\n");
            let _ = WinHttpAddRequestHeaders(h_req, &hdr[..hdr.len() - 1], WINHTTP_ADDREQ_FLAG_ADD);

            let mut out: Result<(u32, Option<String>, Vec<u8>), String> =
                Err("HTTP request failed".to_string());
            if WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok()
                && WinHttpReceiveResponse(h_req, null_mut()).is_ok()
            {
                let mut status: u32 = 0;
                let mut slen = std::mem::size_of::<u32>() as u32;
                let _ = WinHttpQueryHeaders(
                    h_req,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut status as *mut u32 as *mut c_void),
                    &mut slen,
                    null_mut(),
                );
                if matches!(status, 301 | 302 | 303 | 307 | 308) {
                    let mut loc_buf = vec![0u16; 2048];
                    let mut loc_bytes = (loc_buf.len() * 2) as u32;
                    let loc = if WinHttpQueryHeaders(
                        h_req,
                        WINHTTP_QUERY_LOCATION,
                        PCWSTR::null(),
                        Some(loc_buf.as_mut_ptr() as *mut c_void),
                        &mut loc_bytes,
                        null_mut(),
                    )
                    .is_ok()
                    {
                        let s = from_wide_nul(&loc_buf);
                        if s.is_empty() { None } else { Some(s) }
                    } else {
                        None
                    };
                    out = Ok((status, loc, Vec::new()));
                } else if status == 200 {
                    let mut expected_len: Option<u64> = None;
                    let mut cl_buf = [0u16; 64];
                    let mut cl_bytes = (cl_buf.len() * 2) as u32;
                    if WinHttpQueryHeaders(
                        h_req,
                        WINHTTP_QUERY_CONTENT_LENGTH,
                        PCWSTR::null(),
                        Some(cl_buf.as_mut_ptr() as *mut c_void),
                        &mut cl_bytes,
                        null_mut(),
                    )
                    .is_ok()
                    {
                        let s = from_wide_nul(&cl_buf);
                        if let Ok(parsed) = s.trim().parse::<u64>() {
                            expected_len = Some(parsed);
                        }
                    }

                    if let Some(exp) = expected_len {
                        if exp > max_bytes as u64 {
                            out = Err(format!(
                                "Update payload exceeds size limit ({} bytes > {} max)",
                                exp, max_bytes
                            ));
                        }
                    }

                    if expected_len.is_none_or(|exp| exp <= max_bytes as u64) {
                        let init_cap = expected_len
                            .map(|e| (e as usize).min(max_bytes))
                            .unwrap_or(2 * 1024 * 1024);
                        let mut body = Vec::with_capacity(init_cap);
                        let mut stream_err: Option<String> = None;
                        loop {
                            let mut avail: u32 = 0;
                            if let Err(e) = WinHttpQueryDataAvailable(h_req, &mut avail) {
                                stream_err = Some(format!(
                                    "Network stream interrupted while querying data: {}",
                                    e
                                ));
                                break;
                            }
                            if avail == 0 {
                                break;
                            }
                            let to_read = avail.min(65536);
                            let mut chunk = vec![0u8; to_read as usize];
                            let mut read_len: u32 = 0;
                            if let Err(e) = WinHttpReadData(
                                h_req,
                                chunk.as_mut_ptr() as *mut c_void,
                                to_read,
                                &mut read_len,
                            ) {
                                stream_err =
                                    Some(format!("Network stream interrupted during read: {}", e));
                                break;
                            }
                            if read_len == 0 {
                                break;
                            }
                            body.extend_from_slice(&chunk[..read_len as usize]);
                            if body.len() > max_bytes {
                                stream_err = Some(format!(
                                    "Update download exceeded safety cap ({} bytes)",
                                    max_bytes
                                ));
                                break;
                            }
                        }
                        if let Some(err_msg) = stream_err {
                            out = Err(err_msg);
                        } else if let Some(exp) = expected_len {
                            if body.len() as u64 != exp {
                                out = Err(format!(
                                    "Incomplete update download ({} of {} bytes received)",
                                    body.len(),
                                    exp
                                ));
                            } else {
                                out = Ok((200, None, body));
                            }
                        } else {
                            out = Ok((200, None, body));
                        }
                    }
                } else {
                    out = Err(format!("HTTP {}", status));
                }
            }
            let _ = WinHttpCloseHandle(h_req);
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            out
        }?;

        match hop_res {
            (200, _, body) if !body.is_empty() => return Ok(body),
            (200, _, _) => return Err("Empty response body".to_string()),
            (301 | 302 | 303 | 307 | 308, Some(loc), _) => {
                if loc.starts_with("https://") {
                    cur_url = loc;
                } else if loc.starts_with('/') {
                    cur_url = format!("https://{}{}", host_str, loc);
                } else {
                    return Err("Unsupported redirect URL".to_string());
                }
            }
            (code, _, _) => return Err(format!("Unexpected HTTP status {}", code)),
        }
    }
    Err("Too many redirects while downloading update".to_string())
}

pub fn cleanup_old_update_binary() {
    if let Ok(cur_exe) = std::env::current_exe() {
        let old_exe = cur_exe.with_extension("exe.old");
        if old_exe.exists() {
            let _ = std::fs::remove_file(old_exe);
        }
    }
}

pub fn check_github_release() -> Result<ReleaseInfo, String> {
    // 1. Primary (zero GitHub REST API rate-limit): inspect HTTP 302 redirect on /releases/latest
    let mut found_tag: Option<String> = None;
    if let Some((_, Some(loc))) =
        https_probe_no_redirect("github.com", "/domrobo/Widgets/releases/latest", "HEAD")
    {
        found_tag = extract_tag_from_redirect_url(&loc);
    }

    // 2. Secondary (also zero API rate-limit, includes pre-releases if no /latest exists): releases.atom
    if found_tag.is_none() {
        if let Some(atom_bytes) =
            https_get_bytes("github.com", "/domrobo/Widgets/releases.atom", None, 256 * 1024)
        {
            let xml = String::from_utf8_lossy(&atom_bytes);
            found_tag = extract_tag_from_releases_atom(&xml);
        }
    }

    if let Some(tag) = found_tag {
        let html_url = format!("https://github.com/domrobo/Widgets/releases/tag/{}", tag);
        let exe_url = verify_release_exe_asset(&tag);
        let is_newer = parse_semver(&tag) > parse_semver(APP_VERSION);
        return Ok(ReleaseInfo {
            tag_name: tag,
            html_url,
            exe_download_url: exe_url,
            is_newer,
        });
    }

    // 3. Tertiary fallback: GitHub REST API (if web/atom were unreachable)
    let bytes = https_get_bytes(
        "api.github.com",
        "/repos/domrobo/Widgets/releases/latest",
        Some("Accept: application/vnd.github+json\r\n"),
        256 * 1024,
    )
    .ok_or_else(|| "GitHub unavailable".to_string())?;

    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let Some(tag) = v.get("tag_name").and_then(|x| x.as_str()) else {
        if let Some(msg) = v.get("message").and_then(|x| x.as_str()) {
            if msg.to_ascii_lowercase().contains("rate limit") {
                return Err("No releases published yet".to_string());
            }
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
    let mut zip_url = None;
    if let Some(assets) = v.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let url = a
                .get("browser_download_url")
                .and_then(|u| u.as_str())
                .map(|s| s.to_string());
            if name.eq_ignore_ascii_case("AetherSuite.exe") {
                exe_url = url;
                break;
            } else if name.to_ascii_lowercase().ends_with(".zip")
                && name.to_ascii_lowercase().contains("aethersuite")
                && zip_url.is_none()
            {
                zip_url = url;
            }
        }
    }
    let download_url = exe_url.or(zip_url);

    let is_newer = parse_semver(tag) > parse_semver(APP_VERSION);
    Ok(ReleaseInfo {
        tag_name: tag.to_string(),
        html_url,
        exe_download_url: download_url,
        is_newer,
    })
}

/// Downloads, verifies, flushes, and atomically swaps `AetherSuite.exe` on disk, then stops
/// child widget modules (without self-killing the Launcher process) so the UI thread can
/// cleanly drop its TrayIcon and single-instance mutex before spawning the new binary.
pub fn prepare_update_binary(download_url: &str) -> Result<std::path::PathBuf, String> {
    use std::io::Write;

    let raw_bytes = https_download_follow_redirects(download_url, 96 * 1024 * 1024)?;
    let exe_bytes = extract_exe_from_update_payload(&raw_bytes)?;

    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let new_exe = cur_exe.with_extension("exe.new");
    let old_exe = cur_exe.with_extension("exe.old");

    {
        let mut f = std::fs::File::create(&new_exe).map_err(|e| e.to_string())?;
        f.write_all(&exe_bytes).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&old_exe);
    std::fs::rename(&cur_exe, &old_exe).map_err(|e| {
        let _ = std::fs::remove_file(&new_exe);
        e.to_string()
    })?;
    if let Err(e) = std::fs::rename(&new_exe, &cur_exe) {
        let _ = std::fs::rename(&old_exe, &cur_exe);
        let _ = std::fs::remove_file(&new_exe);
        return Err(e.to_string());
    }

    // Stop only widget modules (do NOT broadcast MSG_SUITE_QUIT_ALL to Launcher itself!)
    stop_all_modules();
    wait_all_modules_stopped(2000);
    Ok(cur_exe)
}

// ============================================================================
// 5. Ecosystem Palette Synchronisation (delegated to `services::theme_sync`)
// ============================================================================

pub fn apply_ecosystem_palette_sync(
    accent: Color,
    sync_windows: bool,
    sync_terminal: bool,
    sync_vscode: bool,
) {
    let pal = SyncPalette::from_accent_color(accent);
    if sync_windows {
        sync_windows_dwm(&pal);
    }
    if sync_terminal {
        let _ = sync_windows_terminal(&pal);
    }
    if sync_vscode {
        let _ = sync_vscode_accent(&pal);
    }
}

#[cfg(test)]
mod updater_tests {
    use super::*;

    fn build_minimal_valid_pe(total_len: usize) -> Vec<u8> {
        let mut pe = vec![0u8; total_len];
        pe[0] = b'M';
        pe[1] = b'Z';
        let pe_off = 128usize;
        pe[60..64].copy_from_slice(&(pe_off as u32).to_le_bytes());
        pe[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
        // NumberOfSections = 1 (at pe_off + 6)
        pe[pe_off + 6..pe_off + 8].copy_from_slice(&1u16.to_le_bytes());
        // SizeOfOptionalHeader = 240 (PE32+, at pe_off + 20)
        let opt_size = 240usize;
        pe[pe_off + 20..pe_off + 22].copy_from_slice(&(opt_size as u16).to_le_bytes());
        let sec_off = pe_off + 24 + opt_size;
        pe[sec_off..sec_off + 5].copy_from_slice(b".text");
        let raw_ptr = 512u32;
        let raw_size = (total_len - 512) as u32;
        pe[sec_off + 16..sec_off + 20].copy_from_slice(&raw_size.to_le_bytes());
        pe[sec_off + 20..sec_off + 24].copy_from_slice(&raw_ptr.to_le_bytes());
        pe
    }

    #[test]
    fn parses_tag_from_redirect_location() {
        assert_eq!(
            extract_tag_from_redirect_url("https://github.com/domrobo/Widgets/releases/tag/v3.1.2"),
            Some("v3.1.2".to_string())
        );
        assert_eq!(
            extract_tag_from_redirect_url("https://github.com/domrobo/Widgets/releases"),
            None
        );
    }

    #[test]
    fn parses_tag_from_atom_feed() {
        let xml = r#"<feed><entry><link rel="alternate" href="https://github.com/domrobo/Widgets/releases/tag/v3.0.1"/><title>v3.0.1</title></entry></feed>"#;
        assert_eq!(extract_tag_from_releases_atom(xml), Some("v3.0.1".to_string()));
        let empty = r#"<feed><title>Release notes</title></feed>"#;
        assert_eq!(extract_tag_from_releases_atom(empty), None);
    }

    #[test]
    fn compares_semver_tags() {
        assert!(parse_semver("v3.0.1") > parse_semver("3.0.0"));
        assert!(parse_semver("v3.1.0") > parse_semver("3.0.9"));
        assert!(parse_semver("v1") <= parse_semver("3.0.0"));
        assert!(parse_semver("v3.0.0") <= parse_semver("3.0.0"));
    }

    #[test]
    fn extracts_and_validates_pe_and_rejects_truncated_sections() {
        let fake_pe = build_minimal_valid_pe(120_000);

        let direct = extract_exe_from_update_payload(&fake_pe).expect("Raw PE failed");
        assert_eq!(direct.len(), fake_pe.len());

        // Truncated PE whose section extends beyond EOF must be rejected:
        let truncated = &fake_pe[..110_000];
        assert!(extract_exe_from_update_payload(truncated).is_err());

        // Pack > 6 MiB PE inside a portable ZIP and verify updater extracts all bytes intact:
        let large_pe = build_minimal_valid_pe(6 * 1024 * 1024 + 200_000);
        let dir = std::env::temp_dir().join(format!("aether_upd_zip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let exe_p = dir.join("AetherSuite.exe");
        let zip_p = dir.join("AetherSuite-win64-portable.zip");
        std::fs::write(&exe_p, &large_pe).unwrap();
        crate::services::share_prep::pack_files_to_zip(&[exe_p], &zip_p).unwrap();
        let zip_bytes = std::fs::read(&zip_p).unwrap();
        let extracted = extract_exe_from_update_payload(&zip_bytes).expect("ZIP >6MiB PE failed");
        assert_eq!(extracted.len(), large_pe.len());
        assert_eq!(extracted, large_pe);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_track_title_handles_case_expansion_unicode_without_panicking() {
        // Turkish 'İ' (2 bytes UTF-8) expands to "i\u{307}" (3 bytes) under to_lowercase();
        // German 'ẞ' (3 bytes UTF-8) shrinks to "ss" (2 bytes).
        assert_eq!(
            clean_track_title("İstanbul Geceleri (Official Video)"),
            "İstanbul Geceleri"
        );
        assert_eq!(
            clean_track_title("GROẞE FREIHEIT [official video]"),
            "GROẞE FREIHEIT"
        );
        assert_eq!(
            clean_track_title("İİİẞẞẞ Українська Пісня ✨ (FEAT. DJ Test) - Topic"),
            "İİİẞẞẞ Українська Пісня ✨"
        );
    }
}
