//! Procedurally generates a multi-resolution (16, 32, 48, 64, 128 px) 32-bit anti-aliased
//! Aether Eclipse `.ico` icon and embeds it directly into `AetherSuite.exe` via Windows SDK `rc.exe`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn render_icon_dib(size: u32) -> Vec<u8> {
    let s = size as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;

    let mut xor_bgra = Vec::with_capacity((size * size * 4) as usize);
    let mask_stride = ((size + 31) / 32) * 4;
    let mut and_mask = vec![0u8; (mask_stride * size) as usize];

    // Bottom-up rows for DIB
    for row_bottom in 0..size {
        let y = (size - 1 - row_bottom) as f32 + 0.5;
        for col in 0..size {
            let x = col as f32 + 0.5;

            // Normalized coordinates -1..1
            let nx = (x - cx) / (s * 0.46);
            let ny = (y - cy) / (s * 0.46);

            // Superellipse squircle SDF (p = 4.2)
            let dist_sq = (nx.abs().powf(4.2) + ny.abs().powf(4.2)).powf(1.0 / 4.2);
            let px_aa = 2.2 / s;
            let bg_alpha = ((1.0 - dist_sq) / px_aa + 0.5).clamp(0.0, 1.0);

            if bg_alpha <= 0.001 {
                xor_bgra.extend_from_slice(&[0, 0, 0, 0]);
                let byte_idx = (row_bottom * mask_stride + (col / 8)) as usize;
                and_mask[byte_idx] |= 1 << (7 - (col % 8));
                continue;
            }

            // Deep obsidian-violet base gradient
            let t_diag = ((nx + ny) * 0.5 + 0.5).clamp(0.0, 1.0);
            let mut r = 24.0 * (1.0 - t_diag) + 11.0 * t_diag;
            let mut g = 18.0 * (1.0 - t_diag) + 9.0 * t_diag;
            let mut b = 42.0 * (1.0 - t_diag) + 21.0 * t_diag;

            // Glowing eclipse ring
            let rad = (nx * nx + ny * ny).sqrt();
            let ring_dist = (rad - 0.68).abs();
            let ring_w = 0.085;
            let ring_t = ((ring_w - ring_dist) / (px_aa * 1.4) + 0.5).clamp(0.0, 1.0);
            let ring_glow = (-((rad - 0.68) * 5.2).powi(2)).exp() * 0.38;

            // Amber top-left -> Violet bottom-right hue along ring
            let hue_t = ((nx * 0.6 + ny * 0.8) * 0.5 + 0.5).clamp(0.0, 1.0);
            let rr = 250.0 * (1.0 - hue_t) + 168.0 * hue_t;
            let rg = 178.0 * (1.0 - hue_t) + 132.0 * hue_t;
            let rb = 72.0 * (1.0 - hue_t) + 252.0 * hue_t;

            let blend_ring = (ring_t + ring_glow).clamp(0.0, 1.0);
            r = r * (1.0 - blend_ring) + rr * blend_ring;
            g = g * (1.0 - blend_ring) + rg * blend_ring;
            b = b * (1.0 - blend_ring) + rb * blend_ring;

            // 4-point Aether diamond star in center
            let ax = nx.abs();
            let ay = ny.abs();
            let star_d = (ax.powf(0.62) + ay.powf(0.62)).powf(1.0 / 0.62);
            let star_t = ((0.36 - star_d) / (px_aa * 1.3) + 0.5).clamp(0.0, 1.0);
            r = r * (1.0 - star_t) + 255.0 * star_t;
            g = g * (1.0 - star_t) + 232.0 * star_t;
            b = b * (1.0 - star_t) + 175.0 * star_t;

            // Crisp squircle specular border
            let border_d = (dist_sq - 0.94).abs();
            let border_t = ((0.045 - border_d) / px_aa).clamp(0.0, 1.0) * 0.55;
            r = (r + border_t * 210.0).min(255.0);
            g = (g + border_t * 195.0).min(255.0);
            b = (b + border_t * 255.0).min(255.0);

            let a_u8 = (bg_alpha * 255.0).round() as u8;
            xor_bgra.push(b.round().clamp(0.0, 255.0) as u8);
            xor_bgra.push(g.round().clamp(0.0, 255.0) as u8);
            xor_bgra.push(r.round().clamp(0.0, 255.0) as u8);
            xor_bgra.push(a_u8);
        }
    }

    let img_bytes = (xor_bgra.len() + and_mask.len()) as u32;
    let mut dib = Vec::with_capacity(40 + img_bytes as usize);
    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(size as i32).to_le_bytes());
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&img_bytes.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    dib.extend_from_slice(&xor_bgra);
    dib.extend_from_slice(&and_mask);
    dib
}

fn write_ico(path: &Path) -> std::io::Result<()> {
    let sizes: [u32; 5] = [16, 32, 48, 64, 128];
    let dibs: Vec<Vec<u8>> = sizes.iter().map(|&sz| render_icon_dib(sz)).collect();

    let count = sizes.len() as u16;
    let mut ico = Vec::new();
    // ICONDIR
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (sizes.len() as u32) * 16;
    for (i, &sz) in sizes.iter().enumerate() {
        let len = dibs[i].len() as u32;
        ico.push(sz as u8);
        ico.push(sz as u8);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&len.to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += len;
    }

    for dib in &dibs {
        ico.extend_from_slice(dib);
    }

    fs::write(path, ico)
}

fn find_rc_exe() -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(kits_bin) {
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("x64").join("rc.exe"))
            .filter(|p| p.is_file())
            .collect();
        candidates.sort();
        if let Some(best) = candidates.pop() {
            return Some(best);
        }
    }
    None
}

fn find_windres_exe() -> Option<PathBuf> {
    if Command::new("windres.exe").arg("--version").output().is_ok() {
        return Some(PathBuf::from("windres.exe"));
    }
    for cand in [
        r"C:\msys64\mingw64\bin\windres.exe",
        r"C:\msys64\ucrt64\bin\windres.exe",
        r"C:\mingw64\bin\windres.exe",
    ] {
        let p = Path::new(cand);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn try_compile_with_rc(out_path: &Path) -> bool {
    let Some(rc_exe) = find_rc_exe() else {
        return false;
    };
    let res_path = out_path.join("aether_suite.res");
    let output = Command::new(rc_exe)
        .current_dir(out_path)
        .args(["/nologo", "/fo", "aether_suite.res", "aether_suite.rc"])
        .output();
    if let Ok(out) = output {
        if out.status.success() && res_path.is_file() {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
            return true;
        }
    }
    false
}

fn try_compile_with_windres(out_path: &Path) -> bool {
    let Some(windres_exe) = find_windres_exe() else {
        return false;
    };
    let obj_path = out_path.join("aether_suite_res.o");
    let mut cmd = Command::new(&windres_exe);
    cmd.current_dir(out_path).args([
        "--use-temp-file",
        "-i",
        "aether_suite.rc",
        "-O",
        "coff",
        "-o",
        "aether_suite_res.o",
    ]);
    if let Some(bin_dir) = windres_exe.parent() {
        if !bin_dir.as_os_str().is_empty() {
            let cur_path = env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![bin_dir.to_path_buf()];
            paths.extend(env::split_paths(&cur_path));
            if let Ok(joined) = env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() && obj_path.is_file() {
            println!("cargo:rustc-link-arg-bins={}", obj_path.display());
            return true;
        }
    }
    false
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let out_path = PathBuf::from(&out_dir);
    let ico_path = out_path.join("aether_suite.ico");
    if write_ico(&ico_path).is_err() {
        return;
    }

    let rc_path = out_path.join("aether_suite.rc");
    // Use relative filenames + current_dir so rc.exe / windres.exe handles non-ASCII paths cleanly
    let rc_content = "1 ICON \"aether_suite.ico\"\n";
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "gnu" {
        if !try_compile_with_windres(&out_path) {
            let _ = try_compile_with_rc(&out_path);
        }
    } else if !try_compile_with_rc(&out_path) {
        let _ = try_compile_with_windres(&out_path);
    }
}
