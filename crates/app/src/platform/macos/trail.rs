//! macOS 脚印图层池：每块显示器一个全屏透明点击穿透 `NSPanel`，每个脚印为一个轻量 `CALayer` 子图层。
//!
//! 避免创建数百个独立 WindowServer 窗口，淡出阶段仅更新 `CALayer.opacity`，
//! 且通过 `orderWindow(Below, lowest_anchor)` 严格排在宠物、毛线球与小鱼干下方。
use super::bitmap;
use super::desktop::{self, Monitor};
use crate::prints::{make_room, Stamp, Steps};
use crate::scene::Scene;
use cat_settings::Track;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSStatusWindowLevel, NSView, NSWindowCollectionBehavior,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSRect};
use objc2_quartz_core::CALayer;
use std::time::Instant;

struct ScreenCanvas {
    frame: NSRect,
    backing: f64,
    panel: Retained<NSPanel>,
    root_layer: Retained<CALayer>,
    visible: bool,
}

impl ScreenCanvas {
    fn new(mtm: MainThreadMarker, monitor: Monitor) -> Self {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            monitor.frame,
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

        let local = NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), monitor.frame.size);
        let view = NSView::initWithFrame(NSView::alloc(mtm), local);
        let root_layer = CALayer::new();
        root_layer.setOpaque(false);
        root_layer.setBackgroundColor(None);
        root_layer.setContentsScale(monitor.backing);
        view.setLayer(Some(&root_layer));
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));

        Self { frame: monitor.frame, backing: monitor.backing, panel, root_layer, visible: false }
    }

    fn show_below(&mut self, anchor_window: isize) {
        self.panel.orderWindow_relativeTo(NSWindowOrderingMode::Below, anchor_window);
        self.visible = true;
    }

    fn hide(&mut self) {
        if self.visible {
            self.panel.orderOut(None);
            self.visible = false;
        }
    }
}

impl Drop for ScreenCanvas {
    fn drop(&mut self) {
        self.panel.orderOut(None);
        self.panel.close();
    }
}

struct Mark {
    layer: Retained<CALayer>,
    screen_idx: usize,
    backing: f64,
    stamp: Stamp,
    born: Instant,
    peak_newer: usize,
    drawn: Option<(u8, u8)>,
}

impl Drop for Mark {
    fn drop(&mut self) {
        bitmap::without_actions(|| {
            self.layer.removeFromSuperlayer();
        });
    }
}

#[derive(Default)]
pub struct Trail {
    steps: Steps,
    screens: Vec<ScreenCanvas>,
    marks: Vec<Mark>,
    last_anchor: Option<isize>,
}

impl Trail {
    pub fn clear(&mut self) {
        self.marks.clear();
        self.screens.clear();
        self.steps = Steps::default();
        self.last_anchor = None;
    }

    fn ensure_screens(&mut self, mtm: MainThreadMarker) {
        let current = desktop::monitors(mtm);
        let same = self.screens.len() == current.len()
            && self.screens.iter().zip(&current).all(|(s, m)| {
                s.frame == m.frame && (s.backing - m.backing).abs() < 1e-4
            });
        if !same {
            self.marks.clear();
            self.screens = current.into_iter().map(|m| ScreenCanvas::new(mtm, m)).collect();
            self.last_anchor = None;
        }
    }

    /// 更新所有脚印；`anchor_window` 为宠物与所有可见道具中最底层那个窗口的 `windowNumber`。
    pub fn update(
        &mut self,
        mtm: MainThreadMarker,
        anchor_window: isize,
        scene: &Scene,
        settings: &cat_settings::Settings,
        footprints: &cat_core::FootprintLibrary,
        now: Instant,
        reset: bool,
    ) {
        if reset || scene.cat.grabbed() {
            self.steps = Steps::default();
            if reset {
                self.marks.clear();
            }
        }
        if settings.track == Track::Off && self.marks.is_empty() {
            return;
        }
        self.ensure_screens(mtm);
        if self.screens.is_empty() {
            return;
        }

        if !reset && !scene.cat.grabbed() && settings.track != Track::Off {
            let (fx, fy) = desktop::cocoa_to_ydown(scene.cat.pos);
            let mut pending = [None, None, None, None];
            let mut count = 0usize;
            self.steps.sample(
                settings,
                footprints,
                &scene.body,
                &scene.cat.state,
                [fx, fy],
                scene.cat.scale(),
                |stamp| {
                    if count < pending.len() {
                        pending[count] = Some(stamp);
                        count += 1;
                    }
                },
            );

            for stamp in pending.into_iter().flatten() {
                if self.marks.iter().rev().any(|m| m.stamp.covers(&stamp, now.duration_since(m.born).as_secs_f32())) {
                    continue;
                }
                let cocoa_pt = desktop::ydown_to_cocoa(f64::from(stamp.at[0]), f64::from(stamp.at[1]));
                let screen_idx = self.screen_index_for(cocoa_pt);
                let backing = self.screens[screen_idx].backing;
                let mark = if let Some(mut old) = make_room(&mut self.marks) {
                    if old.screen_idx != screen_idx {
                        bitmap::without_actions(|| {
                            old.layer.removeFromSuperlayer();
                            self.screens[screen_idx].root_layer.addSublayer(&old.layer);
                        });
                    }
                    old.screen_idx = screen_idx;
                    old.backing = backing;
                    old.stamp = stamp;
                    old.born = now;
                    old.peak_newer = 0;
                    old.drawn = None;
                    old
                } else {
                    let layer = CALayer::new();
                    layer.setOpaque(false);
                    layer.setBackgroundColor(None);
                    layer.setContentsScale(backing);
                    bitmap::without_actions(|| {
                        self.screens[screen_idx].root_layer.addSublayer(&layer);
                    });
                    Mark { layer, screen_idx, backing, stamp, born: now, peak_newer: 0, drawn: None }
                };
                self.marks.push(mark);
            }
        }

        let mut newer = 0usize;
        let mut any_new = false;
        bitmap::without_actions(|| {
            for mark in self.marks.iter_mut().rev() {
                let age = now.duration_since(mark.born).as_secs_f32();
                mark.peak_newer = mark.peak_newer.max(newer);
                let Some((alpha, dry)) = mark.stamp.appearance(age, mark.peak_newer) else {
                    continue;
                };
                newer += 1;
                if mark.drawn == Some((alpha, dry)) {
                    continue;
                }
                if mark.drawn.is_none() {
                    any_new = true;
                }
                if mark.drawn.is_none_or(|(_, d)| d != dry) {
                    let mut hi = mark.stamp.clone();
                    hi.scale *= mark.backing as f32;
                    let pixmap = hi.bitmap(dry);
                    if let Some(cg) = bitmap::rgba_to_cgimage(pixmap.data(), pixmap.width(), pixmap.height()) {
                        let w_pt = f64::from(pixmap.width()) / mark.backing;
                        let h_pt = f64::from(pixmap.height()) / mark.backing;
                        let cocoa_pt =
                            desktop::ydown_to_cocoa(f64::from(mark.stamp.at[0]), f64::from(mark.stamp.at[1]));
                        let screen_origin = self.screens[mark.screen_idx].frame.origin;
                        let lx = cocoa_pt.x - screen_origin.x - w_pt * 0.5;
                        let ly = cocoa_pt.y - screen_origin.y - h_pt * 0.5;
                        mark.layer.setContentsScale(mark.backing);
                        mark.layer.setFrame(CGRect::new(CGPoint::new(lx, ly), CGSize::new(w_pt, h_pt)));
                        bitmap::set_layer_image(&mark.layer, &cg);
                    }
                }
                mark.layer.setOpacity(f32::from(alpha) / 255.0);
                mark.drawn = Some((alpha, dry));
            }
        });

        self.marks.retain(|m| m.stamp.appearance(now.duration_since(m.born).as_secs_f32(), 0).is_some());

        if self.marks.is_empty() {
            for screen in &mut self.screens {
                screen.hide();
            }
            self.last_anchor = None;
        } else if any_new || self.last_anchor != Some(anchor_window) {
            for (idx, screen) in self.screens.iter_mut().enumerate() {
                let has_marks = self.marks.iter().any(|m| m.screen_idx == idx);
                if has_marks {
                    screen.show_below(anchor_window);
                } else {
                    screen.hide();
                }
            }
            self.last_anchor = Some(anchor_window);
        }
    }

    fn screen_index_for(&self, pt: cat_core::math::P2) -> usize {
        let mut best: Option<(f64, usize)> = None;
        for (idx, s) in self.screens.iter().enumerate() {
            let min_x = s.frame.origin.x;
            let max_x = min_x + s.frame.size.width;
            let min_y = s.frame.origin.y;
            let max_y = min_y + s.frame.size.height;
            if pt.x >= min_x && pt.x <= max_x && pt.y >= min_y && pt.y <= max_y {
                return idx;
            }
            let cx = pt.x.clamp(min_x, max_x);
            let cy = pt.y.clamp(min_y, max_y);
            let d2 = (pt.x - cx).powi(2) + (pt.y - cy).powi(2);
            if best.is_none_or(|(d, _)| d2 < d) {
                best = Some((d2, idx));
            }
        }
        best.map_or(0, |(_, idx)| idx)
    }
}
