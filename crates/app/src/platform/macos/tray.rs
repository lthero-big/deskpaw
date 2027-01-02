//! macOS 顶部菜单栏图标（`NSStatusItem`）与完整菜单（与 `crate::menu::Menu` 对齐）。
use super::Result;
use crate::menu::{self, Menu};
use image::{ImageBuffer, ImageFormat, Rgba};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuDelegate, NSMenuItem,
    NSSquareStatusItemLength, NSStatusBar, NSStatusItem,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSData, NSObject, NSObjectProtocol, NSSize, NSString};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::Cursor;

#[derive(Default)]
struct TrayTargetIvars {
    commands: RefCell<VecDeque<usize>>,
    menu_open: Cell<bool>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = TrayTargetIvars]
    struct DeskPawTrayTarget;

    unsafe impl NSObjectProtocol for DeskPawTrayTarget {}

    unsafe impl NSMenuDelegate for DeskPawTrayTarget {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            self.ivars().menu_open.set(true);
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            self.ivars().menu_open.set(false);
        }
    }

    impl DeskPawTrayTarget {
        #[unsafe(method(onStudio:))]
        fn on_studio(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::STUDIO);
        }

        #[unsafe(method(onEnable:))]
        fn on_enable(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::ENABLE);
        }

        #[unsafe(method(onFollow:))]
        fn on_follow(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::FOLLOW);
        }

        #[unsafe(method(onFeed:))]
        fn on_feed(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::FEED);
        }

        #[unsafe(method(onBall:))]
        fn on_ball(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::BALL);
        }

        #[unsafe(method(onRandomOutfit:))]
        fn on_random_outfit(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::RANDOM);
        }

        #[unsafe(method(onUpdate:))]
        fn on_update(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::UPDATE);
        }

        #[unsafe(method(onContent:))]
        fn on_content(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::CONTENT);
        }

        #[unsafe(method(onQuit:))]
        fn on_quit(&self, _sender: Option<&AnyObject>) {
            self.ivars().commands.borrow_mut().push_back(menu::EXIT);
        }
    }
);

impl DeskPawTrayTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TrayTargetIvars::default());
        unsafe { msg_send![super(this), init] }
    }
}

pub struct Tray {
    item: Retained<NSStatusItem>,
    _menu: Retained<NSMenu>,
    target: Retained<DeskPawTrayTarget>,
    enable_item: Retained<NSMenuItem>,
    follow_item: Retained<NSMenuItem>,
    feed_item: Retained<NSMenuItem>,
    ball_item: Retained<NSMenuItem>,
    random_item: Retained<NSMenuItem>,
    update_sep: Retained<NSMenuItem>,
    update_item: Retained<NSMenuItem>,
    content_item: Retained<NSMenuItem>,
    last_ball: Cell<bool>,
    last_content: RefCell<Option<&'static str>>,
}

impl Tray {
    pub fn new(mtm: MainThreadMarker) -> Result<Self> {
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSSquareStatusItemLength);
        if let Some(button) = item.button(mtm) {
            let png = paw_template_png()?;
            let data = NSData::with_bytes(&png);
            if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
                image.setSize(NSSize::new(18.0, 18.0));
                image.setTemplate(true);
                button.setImage(Some(&image));
            }
            button.setToolTip(Some(ns_string!("DeskPaw（桌爪）")));
        }

        let target = DeskPawTrayTarget::new(mtm);
        let ns_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("DeskPaw"));
        ns_menu.setAutoenablesItems(false);
        ns_menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));

        let make_item = |title: &NSString, action: objc2::runtime::Sel| -> Retained<NSMenuItem> {
            let mi = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    title,
                    Some(action),
                    ns_string!(""),
                )
            };
            unsafe { mi.setTarget(Some(&target)) };
            mi
        };

        let studio_item = make_item(ns_string!("设置…"), sel!(onStudio:));
        let enable_item = make_item(ns_string!("启用桌宠"), sel!(onEnable:));
        let follow_item = make_item(ns_string!("跟随光标"), sel!(onFollow:));
        let feed_item = make_item(ns_string!("喂食"), sel!(onFeed:));
        let ball_item = make_item(ns_string!("扔出毛线球"), sel!(onBall:));
        let random_item = make_item(ns_string!("随机换装"), sel!(onRandomOutfit:));
        let update_sep = NSMenuItem::separatorItem(mtm);
        let update_item = make_item(ns_string!("重启更新"), sel!(onUpdate:));
        let content_item = make_item(ns_string!("更新内容"), sel!(onContent:));
        update_sep.setHidden(true);
        update_item.setHidden(true);
        content_item.setHidden(true);
        let quit_item = make_item(ns_string!("退出"), sel!(onQuit:));

        ns_menu.addItem(&studio_item);
        ns_menu.addItem(&enable_item);
        ns_menu.addItem(&follow_item);
        ns_menu.addItem(&NSMenuItem::separatorItem(mtm));
        ns_menu.addItem(&feed_item);
        ns_menu.addItem(&ball_item);
        ns_menu.addItem(&random_item);
        ns_menu.addItem(&update_sep);
        ns_menu.addItem(&update_item);
        ns_menu.addItem(&content_item);
        ns_menu.addItem(&NSMenuItem::separatorItem(mtm));
        ns_menu.addItem(&quit_item);
        item.setMenu(Some(&ns_menu));

        Ok(Self {
            item,
            _menu: ns_menu,
            target,
            enable_item,
            follow_item,
            feed_item,
            ball_item,
            random_item,
            update_sep,
            update_item,
            content_item,
            last_ball: Cell::new(false),
            last_content: RefCell::new(None),
        })
    }

    pub fn sync(&self, state: Menu, content_action: Option<&'static str>) {
        self.enable_item.setState(if state.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        self.follow_item.setState(if state.follow { NSControlStateValueOn } else { NSControlStateValueOff });
        self.feed_item.setEnabled(state.enabled && !state.feeding);
        self.ball_item.setEnabled(state.enabled);
        if self.last_ball.replace(state.ball) != state.ball {
            self.ball_item.setTitle(if state.ball { ns_string!("收起毛线球") } else { ns_string!("扔出毛线球") });
        }
        self.random_item.setEnabled(state.enabled && state.dress);

        self.update_item.setHidden(!state.ready);
        let mut last_ct = self.last_content.borrow_mut();
        if *last_ct != content_action {
            *last_ct = content_action;
            if let Some(label) = content_action {
                self.content_item.setTitle(&NSString::from_str(label));
                self.content_item.setHidden(false);
            } else {
                self.content_item.setHidden(true);
            }
        }
        self.update_sep.setHidden(!state.ready && content_action.is_none());
    }

    pub fn take_commands(&self) -> Vec<usize> {
        self.target.ivars().commands.borrow_mut().drain(..).collect()
    }

    pub fn is_menu_open(&self) -> bool {
        self.target.ivars().menu_open.get()
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

/// 生成 36×36（2x Retina，显示为 18×18 pt）的抗锯齿爪印模板 PNG，自动适配明暗菜单栏。
fn paw_template_png() -> Result<Vec<u8>> {
    const SIZE: u32 = 36;
    const SUB: u32 = 4;
    const TOTAL: f32 = (SUB * SUB) as f32;
    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(SIZE, SIZE);
    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut alpha = 0.0f32;
            for sy in 0..SUB {
                let y = py as f32 + (sy as f32 + 0.5) / SUB as f32;
                for sx in 0..SUB {
                    let x = px as f32 + (sx as f32 + 0.5) / SUB as f32;
                    let in_paw = crate::studio::PAW.iter().any(|&(a, b, r)| {
                        let u = x - a as f32;
                        let v = y - b as f32;
                        u * u + v * v <= (r as f32) * (r as f32)
                    });
                    if in_paw {
                        alpha += 1.0;
                    }
                }
            }
            let a = ((alpha / TOTAL) * 255.0).round().clamp(0.0, 255.0) as u8;
            img.put_pixel(px, py, Rgba([0, 0, 0, a]));
        }
    }
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_icon_png_is_valid_36x36_with_transparent_margin() {
        let png = paw_template_png().unwrap();
        let decoded = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (36, 36));
        assert_eq!(decoded.get_pixel(0, 0)[3], 0);
        let opaque = decoded.pixels().filter(|p| p[3] == 255).count();
        assert!(opaque > 150 && opaque < 900, "opaque={opaque}");
    }
}
