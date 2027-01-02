//! macOS 15 块键盘区域互动监听器（隐私边界：默认关闭、关闭不监听、仅换算区域并立刻丢弃原始键码）。
//!
//! 开启前检查「输入监控（Input Monitoring）」权限；未授权时安全降级不崩溃，引导用户前往系统设置授权。
use super::{keymap, log};
use cat_core::KeyZone;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSWorkspace};
use objc2_core_foundation::{kCFRunLoopCommonModes, CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType, CGPreflightListenEventAccess, CGRequestListenEventAccess,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSURL};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

const INPUT_MONITORING_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent";
const RECHECK_INTERVAL: Duration = Duration::from_secs(2);

/// 255 表示本帧暂无按键区域；0..15 对应 `KeyZone::ALL[n]`。
const NO_ZONE: u8 = 255;

struct SharedTap {
    typed: AtomicBool,
    zone: AtomicU8,
    port_ptr: std::sync::atomic::AtomicPtr<c_void>,
}

unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    let shared = &*(user_info as *const SharedTap);
    if event_type == CGEventType::TapDisabledByTimeout || event_type == CGEventType::TapDisabledByUserInput {
        let raw_port = shared.port_ptr.load(Ordering::Acquire);
        if !raw_port.is_null() {
            let port = &*(raw_port as *const CFMachPort);
            CGEvent::tap_enable(port, true);
        }
        return event.as_ptr();
    }
    if event_type == CGEventType::KeyDown {
        let ev = event.as_ref();
        // 忽略长按自动重复，只响应真实按下，并立即把硬件 keyCode 换算成 15 块区域之一，原始键码立刻丢弃。
        if CGEvent::integer_value_field(Some(ev), CGEventField::KeyboardEventAutorepeat) == 0 {
            let keycode = CGEvent::integer_value_field(Some(ev), CGEventField::KeyboardEventKeycode) as u16;
            shared.typed.store(true, Ordering::Release);
            if let Some(zone) = keymap::keycode_to_zone(keycode) {
                if let Some(idx) = KeyZone::ALL.iter().position(|&z| z == zone) {
                    shared.zone.store(idx as u8, Ordering::Release);
                }
            }
        }
    }
    event.as_ptr()
}

struct ActiveTap {
    port: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    shared: Box<SharedTap>,
}

impl ActiveTap {
    fn start() -> Option<Self> {
        let shared = Box::new(SharedTap {
            typed: AtomicBool::new(false),
            zone: AtomicU8::new(NO_ZONE),
            port_ptr: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
        });
        let user_info = std::ptr::from_ref(&*shared) as *mut c_void;
        let mask: CGEventMask = 1u64 << CGEventType::KeyDown.0;
        let port = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::HIDEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::ListenOnly,
                mask,
                Some(tap_callback),
                user_info,
            )
        }?;
        shared.port_ptr.store(CFRetained::as_ptr(&port).as_ptr().cast(), Ordering::Release);
        let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
        let run_loop = CFRunLoop::main()?;
        unsafe {
            run_loop.add_source(Some(&source), kCFRunLoopCommonModes);
        }
        CGEvent::tap_enable(&port, true);
        Some(Self { port, source, shared })
    }
}

impl Drop for ActiveTap {
    fn drop(&mut self) {
        CGEvent::tap_enable(&self.port, false);
        if let Some(run_loop) = CFRunLoop::main() {
            unsafe {
                run_loop.remove_source(Some(&self.source), kCFRunLoopCommonModes);
            }
        }
        self.shared.port_ptr.store(std::ptr::null_mut(), Ordering::Release);
    }
}

/// 主循环持有的键盘区域互动控制器。
pub struct KeyboardMonitor {
    active: Option<ActiveTap>,
    prompted_missing_permission: bool,
    last_check: Instant,
}

impl Default for KeyboardMonitor {
    fn default() -> Self {
        Self {
            active: None,
            prompted_missing_permission: false,
            last_check: Instant::now() - RECHECK_INTERVAL,
        }
    }
}

impl KeyboardMonitor {
    /// 按当前开关状态同步监听；`user_toggled_on` 为 `true` 且尚未获输入监控权限时返回 `true`，
    /// 由调用方在释放主状态借用后再弹出模态权限引导，避免嵌套事件循环重入 panic。
    pub fn sync(&mut self, wanted: bool, user_toggled_on: bool) -> bool {
        if !wanted {
            if self.active.take().is_some() {
                log("键盘区域互动已关闭，停止输入监听");
            }
            if user_toggled_on {
                self.prompted_missing_permission = false;
            }
            return false;
        }
        if self.active.is_some() {
            return false;
        }
        if !user_toggled_on && self.last_check.elapsed() < RECHECK_INTERVAL {
            return false;
        }
        self.last_check = Instant::now();

        if !CGPreflightListenEventAccess() {
            if user_toggled_on || !self.prompted_missing_permission {
                self.prompted_missing_permission = true;
                log("键盘区域互动尚未获得 macOS「输入监控」权限，已降级等待授权");
                if user_toggled_on {
                    return true;
                }
            }
            return false;
        }

        match ActiveTap::start() {
            Some(tap) => {
                self.active = Some(tap);
                self.prompted_missing_permission = false;
                log("键盘区域互动已启动（只读 15 区映射，不记录具体按键）");
            }
            None => {
                log("暂时无法创建只读键盘事件监听（请确认「输入监控」权限已生效）");
            }
        }
        false
    }

    pub fn sample(&self) -> (bool, Option<KeyZone>) {
        let Some(tap) = &self.active else {
            return (false, None);
        };
        let typed = tap.shared.typed.swap(false, Ordering::AcqRel);
        let raw = tap.shared.zone.swap(NO_ZONE, Ordering::AcqRel);
        let zone = (usize::from(raw) < KeyZone::ALL.len()).then(|| KeyZone::ALL[usize::from(raw)]);
        (typed, zone)
    }
}

/// 引导用户前往「系统设置 → 隐私与安全性 → 输入监控」授权（仅在用户主动开启键盘互动且未授权时弹出）。
pub fn prompt_input_monitoring(mtm: MainThreadMarker) {
    if std::env::var_os("DESKPAW_QUIET").is_some() {
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(ns_string!("需要「输入监控」权限以启用键盘互动"));
    alert.setInformativeText(ns_string!(
        "DeskPaw 仅将按键换算为约 15 块键盘区域用于让宠物踩小键盘，绝不记录、不保存、不上传具体按键。\n\n请在「系统设置 → 隐私与安全性 → 输入监控」中勾选 DeskPaw（授权后如未立即生效，重启 DeskPaw 即可）。"
    ));
    alert.addButtonWithTitle(ns_string!("前往系统设置"));
    alert.addButtonWithTitle(ns_string!("稍后再说"));
    let response = alert.runModal();
    if response == NSAlertFirstButtonReturn {
        let _ = CGRequestListenEventAccess();
        if let Some(url) = NSURL::URLWithString(ns_string!(INPUT_MONITORING_URL)) {
            let _ = NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_monitor_never_samples_or_panics() {
        let monitor = KeyboardMonitor::default();
        assert_eq!(monitor.sample(), (false, None));
    }
}
