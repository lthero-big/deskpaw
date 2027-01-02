//! macOS 可选「隐藏系统鼠标箭头」与点击位置小圆点浮窗。
//!
//! 默认关闭（`Settings::default().hide_pointer == false`）。
//! 用户开启后在跟随模式下尽力通过 CoreGraphics 后台隐藏系统光标，并可叠加小圆点点击穿透浮窗；
//! 若受系统策略限制则安全降级不崩溃，在切桌宠、停用宠物、弹菜单或程序退出时始终立即恢复系统光标。
use super::bitmap;
use super::overlay::SpritePanel;
use cat_core::math::P2;
use objc2_app_kit::NSStatusWindowLevel;
use objc2_core_foundation::{kCFBooleanTrue, CFString};
use objc2_core_graphics::{CGDisplayHideCursor, CGDisplayShowCursor, CGError, CGMainDisplayID};
use objc2_foundation::MainThreadMarker;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

static CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);

/// 通过 `dlsym` 尝试调用 CoreGraphics `SetsCursorInBackground`，避免硬链接私有符号。
fn enable_background_cursor_setting() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| unsafe {
        type MainConnFn = unsafe extern "C" fn() -> c_int;
        type SetPropFn = unsafe extern "C" fn(c_int, c_int, *const c_void, *const c_void) -> c_int;
        let sym_conn = libc::dlsym(libc::RTLD_DEFAULT, c"CGSMainConnectionID".as_ptr());
        let sym_prop = libc::dlsym(libc::RTLD_DEFAULT, c"CGSSetConnectionProperty".as_ptr());
        if sym_conn.is_null() || sym_prop.is_null() {
            return;
        }
        let main_conn: MainConnFn = std::mem::transmute(sym_conn);
        let set_prop: SetPropFn = std::mem::transmute(sym_prop);
        let cid = main_conn();
        let key = CFString::from_static_str("SetsCursorInBackground");
        if let Some(val) = kCFBooleanTrue {
            let _ = set_prop(
                cid,
                cid,
                objc2_core_foundation::CFRetained::as_ptr(&key).as_ptr().cast(),
                std::ptr::from_ref(val).cast(),
            );
        }
    });
}

pub fn is_hidden() -> bool {
    CURSOR_HIDDEN.load(Ordering::SeqCst)
}

pub fn restore() {
    if CURSOR_HIDDEN.swap(false, Ordering::SeqCst) {
        let _ = CGDisplayShowCursor(CGMainDisplayID());
    }
}

pub struct RestoreOnDrop;
impl Drop for RestoreOnDrop {
    fn drop(&mut self) {
        restore();
    }
}

/// 管理光标隐藏状态与可选小圆点浮窗。
pub struct CursorOverlay {
    dot_panel: Option<SpritePanel>,
    dot_backing: f64,
}

impl CursorOverlay {
    pub fn new() -> Self {
        Self { dot_panel: None, dot_backing: 0.0 }
    }

    pub fn sync(&mut self, mtm: MainThreadMarker, hide: bool, show_dot: bool, cursor: P2, backing: f64) {
        if !hide {
            restore();
            if let Some(panel) = &self.dot_panel {
                panel.hide();
            }
            return;
        }

        if !CURSOR_HIDDEN.load(Ordering::SeqCst) {
            enable_background_cursor_setting();
            if CGDisplayHideCursor(CGMainDisplayID()) == CGError::Success {
                CURSOR_HIDDEN.store(true, Ordering::SeqCst);
            }
        }

        if show_dot {
            let backing = backing.max(1.0);
            let panel = self.dot_panel.get_or_insert_with(|| SpritePanel::new(mtm, true, NSStatusWindowLevel + 1));
            if (self.dot_backing - backing).abs() > 1e-4 {
                if let Some((img, size_pt)) = render_dot_image(backing) {
                    panel.set_image(&img, backing);
                    self.dot_backing = backing;
                    let half = size_pt * 0.5;
                    panel.place((cursor.x - half, cursor.y - half), (size_pt, size_pt));
                }
            } else {
                let size_pt = 16.0;
                let half = size_pt * 0.5;
                panel.place((cursor.x - half, cursor.y - half), (size_pt, size_pt));
            }
            panel.show_front();
        } else if let Some(panel) = &self.dot_panel {
            panel.hide();
        }
    }
}

impl Drop for CursorOverlay {
    fn drop(&mut self) {
        restore();
    }
}

fn render_dot_image(backing: f64) -> Option<(objc2_core_foundation::CFRetained<objc2_core_graphics::CGImage>, f64)> {
    const SIZE_PT: f64 = 16.0;
    let px = (SIZE_PT * backing).round().max(16.0) as u32;
    let mut pixmap = Pixmap::new(px, px)?;
    let ts = Transform::from_scale(backing as f32, backing as f32);
    let mut shadow = Paint { anti_alias: true, ..Default::default() };
    shadow.set_color_rgba8(54, 47, 44, 70);
    if let Some(c) = PathBuilder::from_circle(8.0, 8.6, 5.2) {
        pixmap.fill_path(&c, &shadow, FillRule::Winding, ts, None);
    }
    let mut rim = Paint { anti_alias: true, ..Default::default() };
    rim.set_color_rgba8(255, 255, 255, 255);
    if let Some(c) = PathBuilder::from_circle(8.0, 8.0, 4.6) {
        pixmap.fill_path(&c, &rim, FillRule::Winding, ts, None);
    }
    let mut core = Paint { anti_alias: true, ..Default::default() };
    core.set_color_rgba8(0xd9, 0x51, 0x2c, 255);
    if let Some(c) = PathBuilder::from_circle(8.0, 8.0, 2.8) {
        pixmap.fill_path(&c, &core, FillRule::Winding, ts, None);
    }
    let cg = bitmap::rgba_to_cgimage(pixmap.data(), pixmap.width(), pixmap.height())?;
    Some((cg, SIZE_PT))
}
