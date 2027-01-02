//! macOS 全局快捷键注册（基于 Carbon `RegisterEventHotKey`，无需辅助功能权限即可全局生效）。
//!
//! 6 项功能与 Windows 完全对齐；每项交替使用两个 ID，确保新键注册成功后才释放旧键，
//! 并能识别系统占用/无效键码；析构时全部干净注销。
use super::keymap;
use crate::menu;
use cat_settings::{Hotkey, Hotkeys};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

const SIGNATURE: u32 = u32::from_be_bytes(*b"DPAW");
const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const NO_ERR: i32 = 0;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

type EventHandlerUPP = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        in_target: *mut c_void,
        in_handler: EventHandlerUPP,
        in_num_types: u32,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn RemoveEventHandler(in_handler_ref: *mut c_void) -> i32;
    fn GetEventParameter(
        in_event: *mut c_void,
        in_name: u32,
        in_desired_type: u32,
        out_actual_type: *mut u32,
        in_buffer_size: u32,
        out_actual_size: *mut u32,
        out_data: *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyID,
        in_target: *mut c_void,
        in_options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(in_hot_key: *mut c_void) -> i32;
}

static QUEUE: OnceLock<Mutex<VecDeque<u32>>> = OnceLock::new();

fn queue() -> &'static Mutex<VecDeque<u32>> {
    QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

extern "C" fn on_hotkey(_next_handler: *mut c_void, event: *mut c_void, _user_data: *mut c_void) -> i32 {
    let mut hk_id = EventHotKeyID::default();
    let status = unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>() as u32,
            std::ptr::null_mut(),
            (&raw mut hk_id).cast(),
        )
    };
    if status == NO_ERR && hk_id.signature == SIGNATURE {
        if let Ok(mut q) = queue().lock() {
            q.push_back(hk_id.id);
        }
    }
    NO_ERR
}

#[derive(Clone, Copy)]
struct Bound {
    id: u32,
    key: Hotkey,
    raw_ref: *mut c_void,
}

pub struct Registry {
    handler_ref: *mut c_void,
    slots: [Option<Bound>; 6],
    pub busy: [bool; 6],
}

impl Registry {
    pub fn new(keys: Hotkeys) -> Self {
        let mut handler_ref: *mut c_void = std::ptr::null_mut();
        let spec = EventTypeSpec { event_class: K_EVENT_CLASS_KEYBOARD, event_kind: K_EVENT_HOT_KEY_PRESSED };
        unsafe {
            let target = GetApplicationEventTarget();
            let _ = InstallEventHandler(target, on_hotkey, 1, &spec, std::ptr::null_mut(), &mut handler_ref);
        }
        let mut r = Self { handler_ref, slots: [None; 6], busy: [false; 6] };
        for (i, key) in keys.into_iter().enumerate() {
            r.busy[i] = !r.replace(i, key);
        }
        r
    }

    pub fn replace(&mut self, i: usize, key: Option<Hotkey>) -> bool {
        if i >= 6 {
            return false;
        }
        let old = self.slots[i];
        let mut next = None;
        if let Some(k) = key {
            if !k.valid() {
                return false;
            }
            // 同应用内已有其他槽位绑定同一组合键时直接判定占用。
            if self.slots.iter().enumerate().any(|(j, b)| j != i && b.is_some_and(|x| x.key == k)) {
                return false;
            }
            let Some(keycode) = keymap::vk_to_keycode(k.vk) else {
                return false;
            };
            let mods = keymap::mods_to_carbon(k.mods);
            let base = 1 + 2 * i as u32;
            let id = base + u32::from(old.is_some_and(|b| b.id == base));
            let hk_id = EventHotKeyID { signature: SIGNATURE, id };
            let mut raw_ref: *mut c_void = std::ptr::null_mut();
            let status = unsafe {
                RegisterEventHotKey(keycode, mods, hk_id, GetApplicationEventTarget(), 0, &mut raw_ref)
            };
            if status != NO_ERR || raw_ref.is_null() {
                return false;
            }
            next = Some(Bound { id, key: k, raw_ref });
        }

        if let Some(prev) = old {
            let status = unsafe { UnregisterEventHotKey(prev.raw_ref) };
            if status != NO_ERR {
                if let Some(created) = next {
                    unsafe {
                        let _ = UnregisterEventHotKey(created.raw_ref);
                    }
                }
                return false;
            }
        }
        self.slots[i] = next;
        self.busy[i] = false;
        true
    }

    /// 取出本帧触发的快捷键，返回 `(菜单命令 ID, 原始 Hotkey)` 列表。
    pub fn poll(&self) -> Vec<(usize, Hotkey)> {
        let ids: Vec<u32> = queue().lock().map(|mut q| q.drain(..).collect()).unwrap_or_default();
        const COMMANDS: [usize; 6] = [menu::ENABLE, menu::STUDIO, menu::FOLLOW, menu::FEED, menu::BALL, menu::RANDOM];
        let mut out = Vec::new();
        for id in ids {
            if let Some((idx, bound)) = self
                .slots
                .iter()
                .enumerate()
                .find_map(|(idx, slot)| slot.filter(|b| b.id == id).map(|b| (idx, b)))
            {
                out.push((COMMANDS[idx], bound.key));
            }
        }
        out
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        for slot in self.slots.iter_mut() {
            if let Some(bound) = slot.take() {
                unsafe {
                    let _ = UnregisterEventHotKey(bound.raw_ref);
                }
            }
        }
        if !self.handler_ref.is_null() {
            unsafe {
                let _ = RemoveEventHandler(self.handler_ref);
            }
            self.handler_ref = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_replace_duplicate_and_drop_work_on_macos() {
        let k1 = Hotkey { mods: 7, vk: b'C' }; // Ctrl+Option+Shift+C
        let k2 = Hotkey { mods: 7, vk: b'J' };
        let mut keys = [None; 6];
        keys[0] = Some(k1);
        let mut reg = Registry::new(keys);
        // 无头 CI 环境下若系统拒绝全局热键，也不应崩溃；有 GUI 会话时验证防重与释放。
        if !reg.busy[0] {
            assert!(!reg.replace(1, Some(k1)));
            assert!(reg.replace(1, Some(k2)));
            assert!(reg.replace(0, None));
            assert!(reg.replace(1, None));
        }
        // 非法键码与越界槽位始终拒绝
        assert!(!reg.replace(6, Some(k1)));
        assert!(!reg.replace(0, Some(Hotkey { mods: 0, vk: b'A' })));
        drop(reg);
    }
}
