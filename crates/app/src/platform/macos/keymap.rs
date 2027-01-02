//! macOS ANSI/ISO 硬件 `keyCode` ↔ `cat_settings::Hotkey`（VK 编码）与 15 块 `cat_core::KeyZone` 映射。
//!
//! 键盘区域互动仅通过 [`keycode_to_zone`] 将硬件位置换算为 15 块区域之一，不保留任何按键字符或历史。
use cat_core::KeyZone;
use cat_settings::Hotkey;

/// Carbon 修饰键位掩码（与 HIToolbox `<Carbon/Events.h>` 保持一致）。
pub const CARBON_CMD_KEY: u32 = 1 << 8;
pub const CARBON_SHIFT_KEY: u32 = 1 << 9;
pub const CARBON_OPTION_KEY: u32 = 1 << 11;
pub const CARBON_CONTROL_KEY: u32 = 1 << 12;

/// `cat_settings::Hotkey.mods`（bit0=Option, bit1=Ctrl, bit2=Shift, bit3=Cmd）→ Carbon 修饰键掩码。
pub fn mods_to_carbon(mods: u8) -> u32 {
    let mut out = 0u32;
    if mods & 1 != 0 {
        out |= CARBON_OPTION_KEY;
    }
    if mods & 2 != 0 {
        out |= CARBON_CONTROL_KEY;
    }
    if mods & 4 != 0 {
        out |= CARBON_SHIFT_KEY;
    }
    if mods & 8 != 0 {
        out |= CARBON_CMD_KEY;
    }
    out
}

/// `NSEventModifierFlags` 原始位 → `cat_settings::Hotkey.mods`。
pub fn ns_flags_to_mods(flags: usize) -> u8 {
    // NSEventModifierFlags: Shift=1<<17, Control=1<<18, Option=1<<19, Command=1<<20
    let mut mods = 0u8;
    if flags & (1 << 19) != 0 {
        mods |= 1;
    }
    if flags & (1 << 18) != 0 {
        mods |= 2;
    }
    if flags & (1 << 17) != 0 {
        mods |= 4;
    }
    if flags & (1 << 20) != 0 {
        mods |= 8;
    }
    mods
}

/// 跨平台 `Hotkey` 映射表：(macOS Carbon keyCode, 共享 VK 编码)。
const KEY_TABLE: &[(u16, u8)] = &[
    // 字母 A–Z
    (0x00, b'A'),
    (0x0B, b'B'),
    (0x08, b'C'),
    (0x02, b'D'),
    (0x0E, b'E'),
    (0x03, b'F'),
    (0x05, b'G'),
    (0x04, b'H'),
    (0x22, b'I'),
    (0x26, b'J'),
    (0x28, b'K'),
    (0x25, b'L'),
    (0x2E, b'M'),
    (0x2D, b'N'),
    (0x1F, b'O'),
    (0x23, b'P'),
    (0x0C, b'Q'),
    (0x0F, b'R'),
    (0x01, b'S'),
    (0x11, b'T'),
    (0x20, b'U'),
    (0x09, b'V'),
    (0x0D, b'W'),
    (0x07, b'X'),
    (0x10, b'Y'),
    (0x06, b'Z'),
    // 主键盘数字 0–9
    (0x1D, b'0'),
    (0x12, b'1'),
    (0x13, b'2'),
    (0x14, b'3'),
    (0x15, b'4'),
    (0x17, b'5'),
    (0x16, b'6'),
    (0x1A, b'7'),
    (0x1C, b'8'),
    (0x19, b'9'),
    // 功能键 F1–F12
    (0x7A, 112),
    (0x78, 113),
    (0x63, 114),
    (0x76, 115),
    (0x60, 116),
    (0x61, 117),
    (0x62, 118),
    (0x64, 119),
    (0x65, 120),
    (0x6D, 121),
    (0x67, 122),
    (0x6F, 123),
    // 常用控制/导航/标点键
    (0x35, 27),   // Escape
    (0x33, 0x08), // Backspace
    (0x30, 0x09), // Tab
    (0x24, 0x0D), // Return
    (0x31, 0x20), // Space
    (0x74, 0x21), // PageUp
    (0x79, 0x22), // PageDown
    (0x77, 0x23), // End
    (0x73, 0x24), // Home
    (0x7B, 0x25), // Left
    (0x7E, 0x26), // Up
    (0x7C, 0x27), // Right
    (0x7D, 0x28), // Down
    (0x75, 0x2E), // Forward Delete
    (0x29, 0xBA), // ;
    (0x18, 0xBB), // =
    (0x2B, 0xBC), // ,
    (0x1B, 0xBD), // -
    (0x2F, 0xBE), // .
    (0x2C, 0xBF), // /
    (0x32, 0xC0), // `
    (0x21, 0xDB), // [
    (0x2A, 0xDC), // \
    (0x1E, 0xDD), // ]
    (0x27, 0xDE), // '
];

/// macOS `keyCode` → 共享 VK 编码（供快捷键录制）。
pub fn keycode_to_vk(keycode: u16) -> Option<u8> {
    KEY_TABLE.iter().find_map(|&(kc, vk)| (kc == keycode).then_some(vk))
}

/// 共享 VK 编码 → macOS Carbon `keyCode`（供 `RegisterEventHotKey`）。
pub fn vk_to_keycode(vk: u8) -> Option<u32> {
    KEY_TABLE.iter().find_map(|&(kc, v)| (v == vk).then_some(u32::from(kc)))
}

/// 将 `NSEvent` 按键转为 `cat_settings::Hotkey`（仅在设置窗口录制快捷键时使用）。
pub fn hotkey_from_macos(keycode: u16, ns_modifier_flags: usize) -> Option<Hotkey> {
    let vk = keycode_to_vk(keycode)?;
    Some(Hotkey { mods: ns_flags_to_mods(ns_modifier_flags), vk })
}

/// macOS ANSI/ISO 硬件 `keyCode` → 15 块键盘区域（与 Windows `zones.rs` 布局一致）。
/// 返回后立刻丢弃原始 `keyCode`，不记录具体按键。
pub fn keycode_to_zone(keycode: u16) -> Option<KeyZone> {
    let n = match keycode {
        // 顶行 / 数字行 / Q 行 / F1–F12（共 6 列：0..=5）
        0x35 | 0x32 | 0x12 | 0x13 | 0x30 | 0x0C | 0x7A | 0x78 => 0,
        0x14 | 0x15 | 0x0D | 0x0E | 0x63 | 0x76 => 1,
        0x17 | 0x0F | 0x11 | 0x60 | 0x61 => 2,
        0x16 | 0x1A | 0x10 | 0x20 | 0x62 | 0x64 => 3,
        0x1C | 0x19 | 0x22 | 0x1F | 0x65 | 0x6D => 4,
        0x1D | 0x1B | 0x18 | 0x33 | 0x23 | 0x21 | 0x1E | 0x2A | 0x67 | 0x6F | 0x73 | 0x74 | 0x47 | 0x51 | 0x4B
        | 0x43 | 0x4E => 5,
        // A 行 / Z 行与数字小键盘（共 6 列：6..=11）
        0x39 | 0x00 | 0x06 | 0x0A => 6,
        0x01 | 0x02 | 0x07 | 0x08 => 7,
        0x03 | 0x05 | 0x09 | 0x0B => 8,
        0x04 | 0x26 | 0x2D | 0x2E => 9,
        0x28 | 0x25 | 0x2B | 0x2F => 10,
        0x29 | 0x27 | 0x24 | 0x2C | 0x77 | 0x79 | 0x4C | 0x45 | 0x53..=0x59 | 0x5B..=0x5C => 11,
        // 底行修饰键（左 12）、空格（中 13）、右修饰与方向键（右 14）
        0x37 | 0x38 | 0x3A | 0x3B | 0x3F => 12,
        0x31 => 13,
        0x36 | 0x3C | 0x3D | 0x3E | 0x75 | 0x7B..=0x7E | 0x52 | 0x41 => 14,
        _ => return None,
    };
    Some(KeyZone::ALL[n])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vk_and_macos_keycode_roundtrip_all_supported_keys() {
        for &(kc, vk) in KEY_TABLE {
            assert_eq!(keycode_to_vk(kc), Some(vk));
            assert_eq!(vk_to_keycode(vk), Some(u32::from(kc)));
        }
        assert_eq!(keycode_to_vk(0xFFFF), None);
        assert_eq!(vk_to_keycode(0xFF), None);
        // 默认快捷键 Ctrl+Option+Shift+C (mods = 7, vk = 'C')
        let default = cat_settings::DEFAULT_KEYS[0].unwrap();
        assert_eq!(vk_to_keycode(default.vk), Some(0x08));
        assert_eq!(mods_to_carbon(default.mods), CARBON_OPTION_KEY | CARBON_CONTROL_KEY | CARBON_SHIFT_KEY);
    }

    #[test]
    fn physical_zones_cover_left_right_space_and_ignore_unknown() {
        // 左侧常用键：Q/W/E/R/T, A/S/D/F/G, Z/X/C/V/B
        for kc in [0x0C, 0x0D, 0x0E, 0x0F, 0x11, 0x00, 0x01, 0x02, 0x03, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0B] {
            let z = keycode_to_zone(kc).unwrap();
            assert!(z.left(), "kc=0x{kc:02X} should be left");
        }
        // 右侧常用键：Y/U/I/O/P, H/J/K/L, N/M, Return, Arrows
        for kc in [0x10, 0x20, 0x22, 0x1F, 0x23, 0x04, 0x26, 0x28, 0x25, 0x2D, 0x2E, 0x24, 0x7B, 0x7C, 0x7D, 0x7E] {
            let z = keycode_to_zone(kc).unwrap();
            assert!(!z.left() && z != KeyZone::SPACE, "kc=0x{kc:02X} should be right");
        }
        // 空格键
        assert_eq!(keycode_to_zone(0x31), Some(KeyZone::SPACE));
        // 未知键码安全忽略
        assert_eq!(keycode_to_zone(0xFF), None);
    }
}
