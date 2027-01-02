//! macOS 7 类内容包更新提醒卡片（复用 `crate::notice::Painter`）。
//!
//! 全屏应用时不弹出打扰；点击「以后再说/关闭」隐藏，点击主按钮触发下载、取消或直达对应设置页。
use super::bitmap;
use super::desktop;
use super::Result;
use crate::update::{ContentStatus, Updates};
use cat_core::math::P2;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen, NSStatusWindowLevel, NSView, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFNumberType};
use objc2_core_graphics::{kCGWindowBounds, kCGWindowLayer, kCGWindowOwnerPID, CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_quartz_core::CALayer;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// 检测当前是否有其他应用的原生全屏窗口覆盖主屏，全屏时暂不弹出更新卡片。
pub fn fullscreen(mtm: MainThreadMarker) -> bool {
    let screens = NSScreen::screens(mtm);
    let Some(main_screen) = screens.firstObject() else {
        return false;
    };
    let sframe = main_screen.frame();
    let my_pid = std::process::id() as i64;
    let Some(list) = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    ) else {
        return false;
    };
    let count = list.count();
    for i in 0..count {
        let ptr = unsafe { list.value_at_index(i) };
        if ptr.is_null() {
            continue;
        }
        let dict = unsafe { &*(ptr.cast::<CFDictionary>()) };
        let layer = dict_i64(dict, unsafe { kCGWindowLayer }).unwrap_or(1);
        if layer != 0 {
            continue;
        }
        let owner_pid = dict_i64(dict, unsafe { kCGWindowOwnerPID }).unwrap_or(0);
        if owner_pid == my_pid {
            continue;
        }
        if let Some((w, h)) = dict_bounds_size(dict, unsafe { kCGWindowBounds }) {
            if w >= sframe.size.width - 2.0 && h >= sframe.size.height - 2.0 {
                return true;
            }
        }
    }
    false
}

fn dict_i64(dict: &CFDictionary, key: &objc2_core_foundation::CFString) -> Option<i64> {
    let val = unsafe { dict.value(std::ptr::from_ref(key).cast()) };
    if val.is_null() {
        return None;
    }
    let num = unsafe { &*(val.cast::<CFNumber>()) };
    let mut out = 0i64;
    unsafe { num.value(CFNumberType::SInt64Type, (&raw mut out).cast()) }.then_some(out)
}

fn dict_bounds_size(dict: &CFDictionary, key: &objc2_core_foundation::CFString) -> Option<(f64, f64)> {
    let val = unsafe { dict.value(std::ptr::from_ref(key).cast()) };
    if val.is_null() {
        return None;
    }
    let bounds = unsafe { &*(val.cast::<CFDictionary>()) };
    let w_key = objc2_core_foundation::CFString::from_static_str("Width");
    let h_key = objc2_core_foundation::CFString::from_static_str("Height");
    let get_f64 = |k: &objc2_core_foundation::CFString| -> Option<f64> {
        let v = unsafe { bounds.value(std::ptr::from_ref(k).cast()) };
        if v.is_null() {
            return None;
        }
        let num = unsafe { &*(v.cast::<CFNumber>()) };
        let mut out = 0.0f64;
        unsafe { num.value(CFNumberType::Float64Type, (&raw mut out).cast()) }.then_some(out)
    };
    Some((get_f64(&w_key)?, get_f64(&h_key)?))
}

fn same_action(a: &ContentStatus, b: &ContentStatus) -> bool {
    a == b || matches!((a, b), (ContentStatus::Downloading(_), ContentStatus::Downloading(_)))
}

#[derive(Default)]
struct NoticeViewIvars {
    clicks: Rc<RefCell<VecDeque<(f64, f64)>>>,
    size_pt: Cell<(f64, f64)>,
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = NoticeViewIvars]
    struct DeskPawNoticeView;

    unsafe impl NSObjectProtocol for DeskPawNoticeView {}

    impl DeskPawNoticeView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let pt = self.convertPoint_fromView(event.locationInWindow(), None);
            let (w, h) = self.ivars().size_pt.get();
            let lx = (pt.x / w.max(1.0)) * 384.0;
            let ly = ((h - pt.y) / h.max(1.0)) * 278.0;
            self.ivars().clicks.borrow_mut().push_back((lx, ly));
        }
    }
);

impl DeskPawNoticeView {
    fn new(mtm: MainThreadMarker, size_pt: (f64, f64), clicks: Rc<RefCell<VecDeque<(f64, f64)>>>) -> Retained<Self> {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size_pt.0, size_pt.1));
        let this = Self::alloc(mtm).set_ivars(NoticeViewIvars { clicks, size_pt: Cell::new(size_pt) });
        unsafe { msg_send![super(this), initWithFrame: rect] }
    }
}

pub struct Card {
    panel: Retained<NSPanel>,
    _view: Retained<DeskPawNoticeView>,
    layer: Retained<CALayer>,
    clicks: Rc<RefCell<VecDeque<(f64, f64)>>>,
    backing: f64,
    scale_px: f32,
    painter: crate::notice::Painter,
    drawn: Option<ContentStatus>,
}

impl Card {
    pub fn new(mtm: MainThreadMarker, at: P2) -> Result<Self> {
        let monitor = desktop::monitor_at(mtm, at).ok_or("找不到可用屏幕")?;
        let backing = monitor.backing.max(1.0);
        let fit = (monitor.visible.size.width / 384.0).min(monitor.visible.size.height / 278.0).min(1.0);
        let w_pt = (384.0 * fit).round();
        let h_pt = (278.0 * fit).round();
        let scale_px = (fit * backing) as f32;
        let origin_x = monitor.visible.origin.x + monitor.visible.size.width - w_pt - 12.0;
        let origin_y = monitor.visible.origin.y + 12.0;
        let frame = NSRect::new(NSPoint::new(origin_x, origin_y), NSSize::new(w_pt, h_pt));

        let painter = crate::notice::Painter::new()?;
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setFloatingPanel(true);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setLevel(NSStatusWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle,
        );

        let clicks = Rc::new(RefCell::new(VecDeque::new()));
        let view = DeskPawNoticeView::new(mtm, (w_pt, h_pt), Rc::clone(&clicks));
        let layer = CALayer::new();
        layer.setOpaque(false);
        layer.setBackgroundColor(None);
        layer.setContentsScale(backing);
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));

        Ok(Self { panel, _view: view, layer, clicks, backing, scale_px, painter, drawn: None })
    }

    pub fn tick(&mut self, updates: &mut Updates) -> bool {
        let status = updates.content_status().clone();
        while let Some((x, y)) = self.clicks.borrow_mut().pop_front() {
            if (214.0..=250.0).contains(&y) {
                if (28.0..=186.0).contains(&x) {
                    updates.show_card = false;
                    return false;
                }
                if (198.0..=356.0).contains(&x) && self.drawn.as_ref().is_some_and(|v| same_action(v, &status)) {
                    return true;
                }
            }
        }
        if self.drawn.as_ref() != Some(&status) {
            let image = self.painter.draw(self.scale_px, &status, updates.offer.as_deref());
            if let Some(cg) = bitmap::rgba_to_cgimage(image.data(), image.width(), image.height()) {
                bitmap::without_actions(|| {
                    self.layer.setContentsScale(self.backing);
                    bitmap::set_layer_image(&self.layer, &cg);
                });
                self.panel.orderFrontRegardless();
                self.drawn = Some(status);
                updates.shown();
            }
        }
        false
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.panel.orderOut(None);
        self.panel.close();
    }
}
