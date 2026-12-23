//! Native Win32 developer environment probe (zero external crates, zero console flicker).
//!
//! - Enumerates active localhost listening TCP ports + owning process names via `iphlpapi.dll`
//!   (`GetExtendedTcpTable`) and `kernel32.dll` (`CreateToolhelp32Snapshot`).
//! - Detects live status of **Docker**, **WSL**, and **VPN** adapters/tunnels.
//! - Safely terminates a selected dev server process by PID (`TerminateProcess`).

#![allow(non_snake_case, non_camel_case_types)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

use crate::win_utils::from_wide_nul;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPortEntry {
    pub port: u16,
    pub pid: u32,
    pub process: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DevEnvSnapshot {
    pub ports: Vec<LocalPortEntry>,
    pub docker_running: bool,
    pub wsl_running: bool,
    pub vpn_active: bool,
}

/// Well-known local development server ports shown at the top of Dev Quick Bar.
const PRIORITY_DEV_PORTS: &[u16] = &[
    3000, 3001, 3030, 4000, 4173, 4200, 4321, 5000, 5001, 5173, 5174, 5432, 5500, 6006, 6379,
    7000, 8000, 8001, 8080, 8081, 8443, 8888, 9000, 9090, 9229, 27017,
];

/// System processes excluded from the developer port list.
const IGNORED_SYSTEM_PROCS: &[&str] = &[
    "system",
    "svchost.exe",
    "lsass.exe",
    "services.exe",
    "wininit.exe",
    "spoolsv.exe",
    "dashost.exe",
    "searchindexer.exe",
    "msdtc.exe",
    "sqlwriter.exe",
];

// --- Native iphlpapi.dll + Toolhelp32 FFI ---

const AF_INET: u32 = 2;
const TCP_TABLE_OWNER_PID_LISTENER: u32 = 3;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_TUNNEL: u32 = 131;
const IF_OPER_STATUS_CONNECTED: u32 = 4;
const IF_OPER_STATUS_OPERATIONAL: u32 = 5;

#[repr(C)]
#[derive(Clone, Copy)]
struct MibTcpRowOwnerPid {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
    owning_pid: u32,
}

#[repr(C)]
struct MibTcpTableOwnerPid {
    num_entries: u32,
    table: [MibTcpRowOwnerPid; 1],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MibIfRow {
    wsz_name: [u16; 256],
    dw_index: u32,
    dw_type: u32,
    dw_mtu: u32,
    dw_speed: u32,
    dw_phys_addr_len: u32,
    b_phys_addr: [u8; 8],
    dw_admin_status: u32,
    dw_oper_status: u32,
    dw_last_change: u32,
    dw_in_octets: u32,
    dw_in_ucast_pkts: u32,
    dw_in_nucast_pkts: u32,
    dw_in_discards: u32,
    dw_in_errors: u32,
    dw_in_unknown_protos: u32,
    dw_out_octets: u32,
    dw_out_ucast_pkts: u32,
    dw_out_nucast_pkts: u32,
    dw_out_discards: u32,
    dw_out_errors: u32,
    dw_out_qlen: u32,
    dw_descr_len: u32,
    b_descr: [u8; 256],
}

#[repr(C)]
struct MibIfTable {
    dw_num_entries: u32,
    table: [MibIfRow; 1],
}

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        p_tcp_table: *mut c_void,
        pdw_size: *mut u32,
        b_order: BOOL,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;

    fn GetIfTable(p_if_table: *mut MibIfTable, pdw_size: *mut u32, b_order: BOOL) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> HANDLE;
    fn Process32FirstW(h_snapshot: HANDLE, lppe: *mut ProcessEntry32W) -> BOOL;
    fn Process32NextW(h_snapshot: HANDLE, lppe: *mut ProcessEntry32W) -> BOOL;
}

fn snapshot_processes() -> HashMap<u32, String> {
    let mut map = HashMap::with_capacity(192);
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_invalid() {
            return map;
        }
        let mut pe: ProcessEntry32W = std::mem::zeroed();
        pe.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if Process32FirstW(snap, &mut pe).as_bool() {
            loop {
                let name = from_wide_nul(&pe.sz_exe_file);
                if !name.is_empty() {
                    map.insert(pe.th32_process_id, name);
                }
                if !Process32NextW(snap, &mut pe).as_bool() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    map
}

fn list_listening_tcp_ipv4(proc_map: &HashMap<u32, String>) -> Vec<LocalPortEntry> {
    let mut out = Vec::new();
    unsafe {
        let mut size: u32 = 0;
        let _ = GetExtendedTcpTable(
            null_mut(),
            &mut size,
            BOOL(1),
            AF_INET,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if size < 8 || size > 4 * 1024 * 1024 {
            return out;
        }
        let mut buf = vec![0u8; size as usize + 64];
        let mut cap = buf.len() as u32;
        let rc = GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut c_void,
            &mut cap,
            BOOL(1),
            AF_INET,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if rc != 0 {
            return out;
        }
        let tbl = &*(buf.as_ptr() as *const MibTcpTableOwnerPid);
        let count = (tbl.num_entries as usize).min(4096);
        let rows_ptr = tbl.table.as_ptr();
        for i in 0..count {
            let row = *rows_ptr.add(i);
            // local_port is stored in network byte order in the low 16 bits
            let port = u16::from_be((row.local_port & 0xFFFF) as u16);
            if port == 0 {
                continue;
            }
            let pid = row.owning_pid;
            let process = proc_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| format!("pid:{pid}"));
            out.push(LocalPortEntry { port, pid, process });
        }
    }
    out
}

fn detect_vpn_adapter(proc_map: &HashMap<u32, String>) -> bool {
    // 1. Check active network interfaces via iphlpapi GetIfTable
    unsafe {
        let mut size: u32 = 0;
        let _ = GetIfTable(null_mut(), &mut size, BOOL(0));
        if size >= 8 && size <= 4 * 1024 * 1024 {
            let mut buf = vec![0u8; size as usize + 64];
            let mut cap = buf.len() as u32;
            if GetIfTable(buf.as_mut_ptr() as *mut MibIfTable, &mut cap, BOOL(0)) == 0 {
                let tbl = &*(buf.as_ptr() as *const MibIfTable);
                let count = (tbl.dw_num_entries as usize).min(512);
                let ptr = tbl.table.as_ptr();
                for i in 0..count {
                    let row = *ptr.add(i);
                    let is_up = row.dw_oper_status == IF_OPER_STATUS_CONNECTED
                        || row.dw_oper_status == IF_OPER_STATUS_OPERATIONAL;
                    if !is_up {
                        continue;
                    }
                    let dlen = (row.dw_descr_len as usize).min(256);
                    let descr = String::from_utf8_lossy(&row.b_descr[..dlen]).to_ascii_lowercase();
                    if descr.contains("wireguard")
                        || descr.contains("wintun")
                        || descr.contains("openvpn")
                        || descr.contains("tap-windows")
                        || descr.contains("tailscale")
                        || descr.contains("nordlynx")
                        || descr.contains("proton")
                        || descr.contains("zerotier")
                        || descr.contains("cloudflare")
                        || descr.contains("warp")
                        || descr.contains("cisco anyconnect")
                        || descr.contains("radmin vpn")
                        || descr.contains("fortinet")
                        || descr.contains("vpn")
                        || (row.dw_type == IF_TYPE_PPP && !descr.contains("wan miniport"))
                        || (row.dw_type == IF_TYPE_TUNNEL && descr.contains("tunnel") && !descr.contains("teredo") && !descr.contains("6to4"))
                    {
                        return true;
                    }
                }
            }
        }
    }

    // 2. Fallback: active VPN tunnel daemons
    proc_map.values().any(|n| {
        let low = n.to_ascii_lowercase();
        matches!(
            low.as_str(),
            "openvpn.exe"
                | "wireguard.exe"
                | "tailscaled.exe"
                | "nordvpn-service.exe"
                | "warp-svc.exe"
                | "protonvpnservice.exe"
        )
    })
}

/// Pure ranking/filtering logic for developer ports (100% unit-testable).
pub fn rank_and_filter_ports(raw: Vec<LocalPortEntry>) -> Vec<LocalPortEntry> {
    let mut seen_ports = Vec::new();
    let mut filtered = Vec::new();
    for entry in raw {
        if entry.port < 80 || entry.port > 49151 {
            continue;
        }
        let low = entry.process.to_ascii_lowercase();
        if IGNORED_SYSTEM_PROCS.iter().any(|&sys| low == sys) {
            continue;
        }
        if entry.pid <= 4 {
            continue;
        }
        if !PRIORITY_DEV_PORTS.contains(&entry.port) && entry.port < 1024 {
            continue;
        }
        if seen_ports.contains(&entry.port) {
            continue;
        }
        seen_ports.push(entry.port);
        filtered.push(entry);
    }

    filtered.sort_by_key(|e| {
        let prio = PRIORITY_DEV_PORTS
            .iter()
            .position(|&p| p == e.port)
            .unwrap_or(1000);
        (prio, e.port)
    });
    filtered.truncate(12);
    filtered
}

/// Samples current listening dev ports and Docker / WSL / VPN status.
pub fn sample_dev_env() -> DevEnvSnapshot {
    let proc_map = snapshot_processes();
    let raw_ports = list_listening_tcp_ipv4(&proc_map);
    let ports = rank_and_filter_ports(raw_ports);

    let docker_running = proc_map.values().any(|n| {
        let low = n.to_ascii_lowercase();
        low == "dockerd.exe" || low == "com.docker.backend.exe" || low == "docker desktop.exe"
    });

    let wsl_running = proc_map.values().any(|n| {
        let low = n.to_ascii_lowercase();
        low == "vmmem"
            || low == "vmmem.exe"
            || low == "vmmemwsl"
            || low == "vmmemwsl.exe"
            || low == "wslhost.exe"
            || low == "wslservice.exe"
    });

    let vpn_active = detect_vpn_adapter(&proc_map);

    DevEnvSnapshot {
        ports,
        docker_running,
        wsl_running,
        vpn_active,
    }
}

/// Safely kills a local dev server process by PID (refuses system PIDs <= 4 and self PID).
pub fn kill_process_by_pid(pid: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(h, 1).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_priority_dev_ports_first_and_filters_system_services() {
        let raw = vec![
            LocalPortEntry { port: 135, pid: 500, process: "svchost.exe".into() },
            LocalPortEntry { port: 445, pid: 4, process: "System".into() },
            LocalPortEntry { port: 12345, pid: 2222, process: "custom.exe".into() },
            LocalPortEntry { port: 8000, pid: 3001, process: "python.exe".into() },
            LocalPortEntry { port: 3000, pid: 3002, process: "node.exe".into() },
            LocalPortEntry { port: 3000, pid: 3002, process: "node.exe".into() }, // duplicate
            LocalPortEntry { port: 5173, pid: 3003, process: "node.exe".into() },
            LocalPortEntry { port: 55000, pid: 3004, process: "ephemeral.exe".into() },
        ];
        let ranked = rank_and_filter_ports(raw);
        let ports: Vec<u16> = ranked.iter().map(|e| e.port).collect();
        assert_eq!(ports, vec![3000, 5173, 8000, 12345]);
    }

    #[test]
    fn kill_process_refuses_system_and_self_pids() {
        assert!(!kill_process_by_pid(0));
        assert!(!kill_process_by_pid(4));
        assert!(!kill_process_by_pid(std::process::id()));
    }
}
