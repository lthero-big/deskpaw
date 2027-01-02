//! DeskPaw（桌爪）的桌面程序。共用部分在本目录，系统相关部分在 `platform/`。
#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod autostart;
mod backoff;
mod fonts;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod macos_install;
mod menu;
mod notice;
mod options;
mod perf;
mod pet_menu;
mod platform;
mod playback;
mod prints;
mod redraw;
mod render;
mod scene;
mod studio;
mod update;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| {
            #[cfg(target_os = "macos")]
            {
                !arg.starts_with("-psn_")
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = arg;
                true
            }
        })
        .collect();
    if let [flag, dir] = args.as_slice() {
        if flag == "--render-dmg-assets" {
            if let Err(message) = macos_install::write_dmg_assets(std::path::Path::new(dir)) {
                eprintln!("{message}");
                return std::process::ExitCode::FAILURE;
            }
            return std::process::ExitCode::SUCCESS;
        }
    }
    let done = options::parse(args).and_then(|command| platform::run(command).map_err(|e| e.to_string()));
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            platform::report(&message);
            std::process::ExitCode::FAILURE
        }
    }
}
