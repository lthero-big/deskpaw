//! 系统层。每个系统提供 `run` 和 `report`。
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod zones;
#[cfg(any(windows, test))]
mod shell;
#[cfg(any(windows, test))]
mod location;
#[cfg(target_os = "macos")]
pub use self::macos::{report, run};
#[cfg(windows)]
pub use self::windows::{report, run};

#[cfg(not(any(windows, target_os = "macos")))]
mod other {
    pub fn run(_: crate::options::Command) -> Result<(), Box<dyn std::error::Error>> {
        Err("目前支持 Windows 10/11 和 macOS".into())
    }
    pub fn report(message: &str) {
        eprintln!("{message}");
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
pub use other::{report, run};

pub fn key_name(k: cat_settings::Hotkey) -> String {
    let mut name = String::new();
    for (bit, label) in [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+"), (8, "Win+")] {
        if k.mods & bit != 0 {
            name.push_str(label)
        }
    }
    #[cfg(windows)]
    unsafe {
        use ::windows::Win32::UI::Input::KeyboardAndMouse::*;
        let scan = MapVirtualKeyW(k.vk.into(), MAPVK_VK_TO_VSC_EX);
        let mut buf = [0; 64];
        let count =
            GetKeyNameTextW((((scan & 255) << 16) | if scan >> 8 == 0xe0 { 1 << 24 } else { 0 }) as i32, &mut buf);
        if count > 0 {
            name.push_str(&String::from_utf16_lossy(&buf[..count as usize]));
            return name;
        }
    }
    match k.vk {
        112..=123 => name.push_str(&format!("F{}", k.vk - 111)),
        b'A'..=b'Z' | b'0'..=b'9' => name.push(k.vk as char),
        vk => name.push_str(&format!("VK {vk:02X}")),
    }
    name
}
