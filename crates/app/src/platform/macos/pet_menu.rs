//! 自绘宠物右键菜单的 macOS 原生 `NSPanel` 宿主。
//!
//! 桌面宠物模式下右键点击宠物时弹出，直接复用 `crate::pet_menu::PetMenu` 的布局、避让定位、
//! 矢量绘制与过渡动画；关闭后立即销毁面板并释放位图与字体，不留常驻开销。
use super::bitmap;
use super::desktop;
use super::Result;
use crate::menu::Menu;
use crate::pet_menu::{self, Event, PetMenu, Placement, Rect, Transition};
use cat_core::math::P2;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSColor, NSCursor, NSEvent, NSPanel, NSResponder, NSStatusWindowLevel,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSNotification, NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_quartz_core::CALayer;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
enum ViewEvent {
    Move(i32, i32),
    Leave,
    Down(i32, i32),
    Up(i32, i32),
    Key(u16),
    ResignKey,
}

#[derive(Default)]
struct MenuViewIvars {
    events: Rc<RefCell<VecDeque<ViewEvent>>>,
    backing: Cell<f64>,
    height_pt: Cell<f64>,
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuViewIvars]
    struct DeskPawMenuView;

    unsafe impl NSObjectProtocol for DeskPawMenuView {}

    impl DeskPawMenuView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            let (x, y) = self.event_px(event);
            self.ivars().events.borrow_mut().push_back(ViewEvent::Move(x, y));
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.ivars().events.borrow_mut().push_back(ViewEvent::Leave);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let (x, y) = self.event_px(event);
            self.ivars().events.borrow_mut().push_back(ViewEvent::Down(x, y));
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            let (x, y) = self.event_px(event);
            self.ivars().events.borrow_mut().push_back(ViewEvent::Down(x, y));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let (x, y) = self.event_px(event);
            self.ivars().events.borrow_mut().push_back(ViewEvent::Up(x, y));
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            let (x, y) = self.event_px(event);
            self.ivars().events.borrow_mut().push_back(ViewEvent::Up(x, y));
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.ivars().events.borrow_mut().push_back(ViewEvent::Key(event.keyCode()));
        }
    }
);

impl DeskPawMenuView {
    fn new(
        mtm: MainThreadMarker,
        size_pt: (f64, f64),
        backing: f64,
        events: Rc<RefCell<VecDeque<ViewEvent>>>,
    ) -> Retained<Self> {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size_pt.0, size_pt.1));
        let ivars = MenuViewIvars { events, backing: Cell::new(backing), height_pt: Cell::new(size_pt.1) };
        let this = Self::alloc(mtm).set_ivars(ivars);
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: rect] };
        let opts = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                rect,
                opts,
                Some(&*view),
                None,
            )
        };
        view.addTrackingArea(&area);
        view
    }

    /// 窗口内 Cocoa 点（左下原点）→ `PetMenu` 局部像素坐标（左上原点）。
    fn event_px(&self, event: &NSEvent) -> (i32, i32) {
        let pt = self.convertPoint_fromView(event.locationInWindow(), None);
        let backing = self.ivars().backing.get();
        let h_pt = self.ivars().height_pt.get();
        let x = (pt.x * backing).round() as i32;
        let y = ((h_pt - pt.y) * backing).round() as i32;
        (x, y)
    }
}

#[derive(Default)]
struct MenuPanelIvars {
    events: Rc<RefCell<VecDeque<ViewEvent>>>,
}

define_class!(
    #[unsafe(super = NSPanel)]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuPanelIvars]
    struct DeskPawMenuPanel;

    unsafe impl NSObjectProtocol for DeskPawMenuPanel {}

    unsafe impl NSWindowDelegate for DeskPawMenuPanel {
        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _notification: &NSNotification) {
            self.ivars().events.borrow_mut().push_back(ViewEvent::ResignKey);
        }
    }

    impl DeskPawMenuPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

impl DeskPawMenuPanel {
    fn new(mtm: MainThreadMarker, frame: NSRect, events: Rc<RefCell<VecDeque<ViewEvent>>>) -> Retained<Self> {
        let style = NSWindowStyleMask::Borderless;
        let this = Self::alloc(mtm).set_ivars(MenuPanelIvars { events });
        let panel: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setFloatingPanel(true);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setLevel(NSStatusWindowLevel + 1);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        panel.setAcceptsMouseMovedEvents(true);
        panel.setDelegate(Some(ProtocolObject::from_ref(&*panel)));
        panel
    }
}

/// 一次打开的宠物右键菜单；关闭后由宿主丢弃以立即释放窗口、图层与字体资源。
pub struct Session {
    panel: Retained<DeskPawMenuPanel>,
    _view: Retained<DeskPawMenuView>,
    layer: Retained<CALayer>,
    events: Rc<RefCell<VecDeque<ViewEvent>>>,
    ui: PetMenu,
    placed: Placement,
    backing: f64,
    size_pt: (f64, f64),
    card_cocoa: NSRect,
    transition: Transition,
    last_tick: Instant,
    pending_cmd: Option<usize>,
    delivered: bool,
    over_active: bool,
}

impl Session {
    pub fn open(mtm: MainThreadMarker, anchor: P2, feet: P2, pet_scale: f64, menu: Menu) -> Result<Self> {
        let monitor = desktop::monitor_at(mtm, anchor).ok_or("找不到可用屏幕")?;
        let backing = monitor.backing.max(1.0);
        let ui = PetMenu::new(menu, backing as f32)?;

        // 使用 Y 向下物理像素坐标调用共享 `pet_menu::place_menu`，避免与宠物和屏幕边缘重叠。
        let to_px = |p: P2| ((p.x * backing).round() as i32, (-p.y * backing).round() as i32);
        let anchor_px = to_px(anchor);
        let feet_px = to_px(feet);
        let work_x = (monitor.visible.origin.x * backing).round() as i32;
        let work_top = (-(monitor.visible.origin.y + monitor.visible.size.height) * backing).round() as i32;
        let work_w = (monitor.visible.size.width * backing).round() as i32;
        let work_h = (monitor.visible.size.height * backing).round() as i32;
        let work = Rect::new(work_x, work_top, work_w, work_h);

        let pet_rect = pet_menu::pet_bounds(feet_px, pet_scale * backing);
        let placed = pet_menu::place_menu(
            ui.card_size_px(),
            ui.shadow_margins(),
            pet_rect,
            anchor_px,
            work,
            backing as f32,
        );

        let win_px = ui.window_size();
        let size_pt = (f64::from(win_px.0) / backing, f64::from(win_px.1) / backing);

        // 将放置后的可见卡片区域转为 Cocoa 全局矩形，供外部点击检测。
        let card_cocoa = NSRect::new(
            NSPoint::new(
                f64::from(placed.card_rect.x) / backing,
                f64::from(-(placed.card_rect.y + placed.card_rect.h)) / backing,
            ),
            NSSize::new(f64::from(placed.card_rect.w) / backing, f64::from(placed.card_rect.h) / backing),
        );

        let transition = Transition::open(true);
        let (alpha, off) = transition.frame(placed.side, backing as f32);
        let frame = frame_for(&placed, off, size_pt, backing);

        let events = Rc::new(RefCell::new(VecDeque::new()));
        let panel = DeskPawMenuPanel::new(mtm, frame, Rc::clone(&events));
        let view = DeskPawMenuView::new(mtm, size_pt, backing, Rc::clone(&events));
        let layer = CALayer::new();
        layer.setOpaque(false);
        layer.setBackgroundColor(None);
        layer.setContentsScale(backing);
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));

        let pixmap = ui.render();
        if let Some(cg) = bitmap::rgba_to_cgimage(pixmap.data(), pixmap.width(), pixmap.height()) {
            bitmap::without_actions(|| {
                bitmap::set_layer_image(&layer, &cg);
            });
        }
        panel.setAlphaValue(f64::from(alpha) / 255.0);

        let app = NSApplication::sharedApplication(mtm);
        app.activate();
        panel.makeKeyAndOrderFront(None);
        let _ = panel.makeFirstResponder(Some(&*view as &NSResponder));

        Ok(Self {
            panel,
            _view: view,
            layer,
            events,
            ui,
            placed,
            backing,
            size_pt,
            card_cocoa,
            transition,
            last_tick: Instant::now(),
            pending_cmd: None,
            delivered: false,
            over_active: false,
        })
    }

    pub fn dismiss_if_outside(&mut self, cursor_cocoa: P2) {
        let inside = cursor_cocoa.x >= self.card_cocoa.origin.x
            && cursor_cocoa.x <= self.card_cocoa.origin.x + self.card_cocoa.size.width
            && cursor_cocoa.y >= self.card_cocoa.origin.y
            && cursor_cocoa.y <= self.card_cocoa.origin.y + self.card_cocoa.size.height;
        if !inside {
            self.begin_close(0);
        }
    }

    fn begin_close(&mut self, cmd: usize) {
        if !self.delivered {
            self.delivered = true;
            if cmd != 0 {
                self.pending_cmd = Some(cmd);
            }
        }
        if !self.transition.closing {
            self.transition.begin_close();
            self.panel.setIgnoresMouseEvents(true);
            self.last_tick = Instant::now();
        }
    }

    /// 每帧推进事件、重绘与过渡动画；返回 `(触发的命令, 是否已彻底关闭可销毁)`。
    pub fn tick(&mut self, cursor_hidden: bool) -> (Option<usize>, bool) {
        let mut dirty = false;
        let drained: Vec<ViewEvent> = self.events.borrow_mut().drain(..).collect();
        for ev in drained {
            match ev {
                ViewEvent::ResignKey => self.begin_close(0),
                ViewEvent::Move(x, y) if !self.transition.closing => {
                    dirty |= self.ui.on_mouse_move(x, y);
                    dirty |= self.ui.set_cursor_hint(cursor_hidden.then_some((x, y)));
                    let over = self.ui.is_over_active_item(x, y);
                    if over != self.over_active {
                        self.over_active = over;
                        if over {
                            NSCursor::pointingHandCursor().set();
                        } else {
                            NSCursor::arrowCursor().set();
                        }
                    }
                }
                ViewEvent::Leave if !self.transition.closing => {
                    dirty |= self.ui.on_mouse_leave();
                    if self.over_active {
                        self.over_active = false;
                        NSCursor::arrowCursor().set();
                    }
                }
                ViewEvent::Down(x, y) if !self.transition.closing => match self.ui.on_mouse_down(x, y) {
                    Event::Redraw => dirty = true,
                    Event::Dismiss => self.begin_close(0),
                    Event::Trigger(cmd) => self.begin_close(cmd),
                    Event::None => {}
                },
                ViewEvent::Up(x, y) if !self.transition.closing => {
                    if let Event::Trigger(cmd) = self.ui.on_mouse_up(x, y) {
                        self.begin_close(cmd);
                    }
                }
                ViewEvent::Key(kc) if !self.transition.closing => match kc {
                    0x35 => self.begin_close(0),                     // Escape
                    0x7D => dirty |= self.ui.move_focus(1),          // Down
                    0x7E => dirty |= self.ui.move_focus(-1),         // Up
                    0x73 => dirty |= self.ui.focus_edge(false),      // Home
                    0x77 => dirty |= self.ui.focus_edge(true),       // End
                    0x24 | 0x4C | 0x31 => {                          // Return / Enter / Space
                        if let Event::Trigger(cmd) = self.ui.activate_focused() {
                            self.begin_close(cmd);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        let now = Instant::now();
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;
        let was_anim = self.transition.is_animating();
        let still_anim = self.transition.advance(dt);

        if dirty {
            let pixmap = self.ui.render();
            if let Some(cg) = bitmap::rgba_to_cgimage(pixmap.data(), pixmap.width(), pixmap.height()) {
                bitmap::without_actions(|| {
                    bitmap::set_layer_image(&self.layer, &cg);
                });
            }
        }

        if dirty || was_anim || still_anim {
            let (alpha, off) = self.transition.frame(self.placed.side, self.backing as f32);
            let frame = frame_for(&self.placed, off, self.size_pt, self.backing);
            self.panel.setFrameOrigin(frame.origin);
            self.panel.setAlphaValue(f64::from(alpha) / 255.0);
        }

        let cmd = self.pending_cmd.take();
        let finished = self.transition.finished_closing();
        (cmd, finished)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.panel.setDelegate(None);
        self.panel.orderOut(None);
        self.panel.close();
    }
}

fn frame_for(placed: &Placement, off_px: (i32, i32), size_pt: (f64, f64), backing: f64) -> NSRect {
    let x_pt = f64::from(placed.window_pos.0 + off_px.0) / backing;
    let top_ydown_pt = f64::from(placed.window_pos.1 + off_px.1) / backing;
    // Y 向下顶边 → Cocoa（Y 向上）底边原点
    let bottom_cocoa_pt = -top_ydown_pt - size_pt.1;
    NSRect::new(NSPoint::new(x_pt, bottom_cocoa_pt), NSSize::new(size_pt.0, size_pt.1))
}
