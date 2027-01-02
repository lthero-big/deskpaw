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
    #[cfg(target_os = "macos")]
    let mod_labels = [(2, "Ctrl+"), (1, "Option+"), (4, "Shift+"), (8, "Cmd+")];
    #[cfg(not(target_os = "macos"))]
    let mod_labels = [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+"), (8, "Win+")];
    for (bit, label) in mod_labels {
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
        0x08 => name.push_str("Backspace"),
        0x09 => name.push_str("Tab"),
        0x0D => name.push_str("Return"),
        0x20 => name.push_str("Space"),
        0x21 => name.push_str("PageUp"),
        0x22 => name.push_str("PageDown"),
        0x23 => name.push_str("End"),
        0x24 => name.push_str("Home"),
        0x25 => name.push_str("Left"),
        0x26 => name.push_str("Up"),
        0x27 => name.push_str("Right"),
        0x28 => name.push_str("Down"),
        0x2E => name.push_str("Delete"),
        0xBA => name.push(';'),
        0xBB => name.push('='),
        0xBC => name.push(','),
        0xBD => name.push('-'),
        0xBE => name.push('.'),
        0xBF => name.push('/'),
        0xC0 => name.push('`'),
        0xDB => name.push('['),
        0xDC => name.push('\\'),
        0xDD => name.push(']'),
        0xDE => name.push('\''),
        vk => name.push_str(&format!("VK {vk:02X}")),
    }
    name
}
