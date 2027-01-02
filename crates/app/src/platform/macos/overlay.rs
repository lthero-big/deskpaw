//! macOS 透明、置顶、不抢焦点的原生 `NSPanel` 悬浮窗：`Overlay`（Metal 宠物窗）与 `SpritePanel`（道具/圆点/提醒卡）。
use super::bitmap;
use super::desktop::WindowLayout;
use super::Result;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSStatusWindowLevel, NSView, NSWindowCollectionBehavior,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_core_graphics::CGImage;
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CALayer, CAMetalLayer};
use std::cell::Cell;
use std::ffi::c_void;

pub struct Overlay {
    panel: Retained<NSPanel>,
    _view: Retained<NSView>,
    metal_layer: Retained<CAMetalLayer>,
    origin: Cell<Option<(f64, f64)>>,
    size_pt: Cell<(f64, f64)>,
    backing: Cell<f64>,
    alpha: Cell<u8>,
    interactive: Cell<bool>,
    visible: Cell<bool>,
}

impl Overlay {
    /// 创建透明无边框悬浮窗（初始隐藏，等待首帧渲染后再显示，避免黑/白底闪烁）。
    pub fn new(mtm: MainThreadMarker, layout: WindowLayout) -> Result<Self> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(layout.size_pt.0, layout.size_pt.1));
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
        panel.setHasShadow(false);
        panel.setLevel(NSStatusWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        panel.setMovable(false);
        panel.setMovableByWindowBackground(false);
        panel.setIgnoresMouseEvents(true);

        let view = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(layout.size_pt.0, layout.size_pt.1)),
        );
        let metal_layer = CAMetalLayer::new();
        metal_layer.setOpaque(false);
        metal_layer.setBackgroundColor(None);
        metal_layer.setContentsScale(layout.backing);
        view.setLayer(Some(&metal_layer));
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));

        Ok(Self {
            panel,
            _view: view,
            metal_layer,
            origin: Cell::new(None),
            size_pt: Cell::new(layout.size_pt),
            backing: Cell::new(layout.backing),
            alpha: Cell::new(255),
            interactive: Cell::new(false),
            visible: Cell::new(false),
        })
    }

    pub fn window_number(&self) -> isize {
        self.panel.windowNumber()
    }

    /// 供 `wgpu::SurfaceTargetUnsafe::CoreAnimationLayer` 使用的裸指针。
    /// 调用方须保证 `Presenter` 在 `Overlay` 之前释放。
    pub fn layer_ptr(&self) -> *mut c_void {
        Retained::as_ptr(&self.metal_layer) as *mut c_void
    }

    pub fn set_backing_scale(&self, backing: f64) {
        if (self.backing.get() - backing).abs() > 1e-4 {
            self.metal_layer.setContentsScale(backing);
            self.backing.set(backing);
        }
    }

    pub fn place(&self, origin: (f64, f64), size_pt: (f64, f64)) {
        let size_changed = self.size_pt.get() != size_pt;
        let origin_changed = self.origin.get() != Some(origin);
        if size_changed {
            let rect = NSRect::new(NSPoint::new(origin.0, origin.1), NSSize::new(size_pt.0, size_pt.1));
            self.panel.setFrame_display(rect, false);
            self.size_pt.set(size_pt);
            self.origin.set(Some(origin));
        } else if origin_changed {
            self.panel.setFrameOrigin(NSPoint::new(origin.0, origin.1));
            self.origin.set(Some(origin));
        }
    }

    pub fn set_alpha(&self, alpha: u8) {
        if self.alpha.get() != alpha {
            self.panel.setAlphaValue(f64::from(alpha) / 255.0);
            self.alpha.set(alpha);
        }
    }

    /// 桌宠模式下悬停在角色身体上时接收鼠标事件，其余区域保持全透明点击穿透。
    pub fn set_interactive(&self, interactive: bool) {
        if self.interactive.get() != interactive {
            self.panel.setIgnoresMouseEvents(!interactive);
            self.interactive.set(interactive);
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if self.visible.get() != visible {
            if visible {
                self.panel.orderFrontRegardless();
            } else {
                self.panel.orderOut(None);
            }
            self.visible.set(visible);
        }
    }

    pub fn raise(&self) {
        if self.visible.get() {
            self.panel.orderFrontRegardless();
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.panel.orderOut(None);
        self.panel.close();
    }
}

/// 轻量级透明位图悬浮窗（供小鱼干、毛线球、点击圆点使用）。
pub struct SpritePanel {
    panel: Retained<NSPanel>,
    layer: Retained<CALayer>,
    frame: Cell<Option<NSRect>>,
    visible: Cell<bool>,
}

impl SpritePanel {
    pub fn new(mtm: MainThreadMarker, click_through: bool, level: isize) -> Self {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(16.0, 16.0));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect,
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
        panel.setHasShadow(false);
        panel.setLevel(level);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        panel.setMovable(false);
        panel.setMovableByWindowBackground(false);
        panel.setIgnoresMouseEvents(click_through);

        let view = NSView::initWithFrame(NSView::alloc(mtm), rect);
        let layer = CALayer::new();
        layer.setOpaque(false);
        layer.setBackgroundColor(None);
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));

        Self { panel, layer, frame: Cell::new(None), visible: Cell::new(false) }
    }

    pub fn window_number(&self) -> isize {
        self.panel.windowNumber()
    }

    pub fn set_image(&self, image: &CGImage, backing: f64) {
        bitmap::without_actions(|| {
            self.layer.setContentsScale(backing);
            bitmap::set_layer_image(&self.layer, image);
        });
    }

    pub fn place(&self, origin: (f64, f64), size_pt: (f64, f64)) {
        let next = NSRect::new(NSPoint::new(origin.0, origin.1), NSSize::new(size_pt.0, size_pt.1));
        if self.frame.get() != Some(next) {
            self.panel.setFrame_display(next, false);
            self.frame.set(Some(next));
        }
    }

    pub fn show_below(&self, anchor_window: isize) {
        self.panel.orderWindow_relativeTo(NSWindowOrderingMode::Below, anchor_window);
        self.visible.set(true);
    }

    pub fn show_front(&self) {
        if !self.visible.get() {
            self.panel.orderFrontRegardless();
            self.visible.set(true);
        }
    }

    pub fn hide(&self) {
        if self.visible.get() {
            self.panel.orderOut(None);
            self.visible.set(false);
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible.get()
    }
}

impl Drop for SpritePanel {
    fn drop(&mut self) {
        self.panel.orderOut(None);
        self.panel.close();
    }
}
