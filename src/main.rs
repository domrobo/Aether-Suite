#![windows_subsystem = "windows"]

//! `AetherSuite.exe` — Unified single-binary executable containing:
//! - Aether Suite Launcher & Visual Settings Hub (default / double-click / `Alt + A`)
//! - Desktop 2.0 translucent curtain (`--module desktop2`)
//! - Aether Media Widget (`--module widget`)
//! - Aether Control Center (`--module dashboard`)
//! - Silent Windows login autostart (`--minimized`)

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let mut minimized = false;

    while i < args.len() {
        match args[i].as_str() {
            "--module" | "-m" => {
                if let Some(m) = args.get(i + 1) {
                    match m.as_str() {
                        "desktop2" => aether_widgets::modules::desktop2::run(),
                        "widget" => aether_widgets::modules::widget::run(),
                        "dashboard" => aether_widgets::modules::dashboard::run(),
                        "island" => aether_widgets::modules::island::run(),
                        "pocket" => aether_widgets::modules::pocket::run(),
                        "spotlight" => aether_widgets::modules::spotlight::run(),
                        _ => {}
                    }
                    return;
                }
            }
            "--minimized" | "--autostart" | "--silent" => {
                minimized = true;
            }
            "--quit-all" | "--stop" => {
                aether_widgets::suite_ipc::broadcast_msg(
                    aether_widgets::suite_ipc::MSG_SUITE_QUIT_ALL,
                    0,
                );
                return;
            }
            _ => {}
        }
        i += 1;
    }

    aether_widgets::modules::launcher::run_launcher(minimized);
}
