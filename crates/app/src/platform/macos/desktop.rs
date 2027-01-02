//! macOS 多显示器几何、Retina 缩放与 Cocoa ↔ `cat-core` / Y 向下道具坐标换算。
//!
//! Cocoa 全局桌面坐标（`NSEvent::mouseLocation`、`NSScreen::frame`/`visibleFrame`、
//! `NSWindow` 原点）与 `cat-core` 一致，均采用逻辑点且 Y 轴向上；
//! `Yarn`、脚印 `Steps` 与 `PetMenu` 使用 Y 轴向下的坐标系，通过 `(x, -y)` 严格对称映射，
//! 与 `Scene::see_ball` / `Scene::ball_hit`（`dpi = 1.0`）保持零误差对齐。
use super::Result;
use crate::render::Frame;
use crate::scene::Scene;
use cat_core::{
    math::{p2, P2},
    Screen,
};
use cat_effects::WorkArea;
use cat_settings::{Settings, Store};
use objc2_app_kit::NSScreen;
use objc2_foundation::{MainThreadMarker, NSRect};

/// 单个显示器的全局几何与 Retina 缩放倍率（Cocoa 点，Y 向上）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub frame: NSRect,
    pub visible: NSRect,
    pub backing: f64,
}

/// 逻辑窗口尺寸（点）与 Metal 物理画布（像素）的精确对应关系。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowLayout {
    /// 窗口逻辑宽高（点）。
    pub size_pt: (f64, f64),
    /// 脚底离窗口左下角的偏移（点，Y 向上）。
    pub feet_from_bottom_left_pt: (f64, f64),
    /// 当前所在屏幕的 `backingScaleFactor`（1.0 / 2.0 / 3.0）。
    pub backing: f64,
    /// 供 `cat-render` / `wgpu` 使用的物理像素画布布局。
    pub frame: Frame,
}

impl WindowLayout {
    /// 计算脚底对齐到 `feet_pt`（Cocoa 全局点）时窗口左下角原点；对齐到物理像素网格防止模糊。
    pub fn origin_for_feet(&self, feet_pt: P2) -> (f64, f64) {
        let snap = |v: f64| (v * self.backing).round() / self.backing;
        (snap(feet_pt.x - self.feet_from_bottom_left_pt.0), snap(feet_pt.y - self.feet_from_bottom_left_pt.1))
    }
}

/// 为逻辑最大缩放 `max_cat_scale` 与屏幕倍率 `backing` 计算窗口和 Metal 纹理布局。
pub fn layout(max_cat_scale: f64, backing: f64) -> WindowLayout {
    let backing = if backing.is_finite() && backing >= 1.0 { backing } else { 1.0 };
    let base = Frame::new(max_cat_scale.max(0.36));
    let width_pt = base.size.0;
    let height_pt = base.size.1;
    let feet_left_pt = base.feet.0;
    let feet_top_pt = base.feet.1;
    let feet_bottom_pt = height_pt - feet_top_pt;
    let px_w = (f64::from(width_pt) * backing).round().max(1.0) as u32;
    let px_h = (f64::from(height_pt) * backing).round().max(1.0) as u32;
    let px_feet_x = (f64::from(feet_left_pt) * backing).round() as u32;
    let px_feet_y = (f64::from(feet_top_pt) * backing).round() as u32;
    WindowLayout {
        size_pt: (f64::from(width_pt), f64::from(height_pt)),
        feet_from_bottom_left_pt: (f64::from(feet_left_pt), f64::from(feet_bottom_pt)),
        backing,
        frame: Frame { size: (px_w, px_h), feet: (px_feet_x, px_feet_y) },
    }
}

/// Cocoa 逻辑点（Y 向上）→ Y 向下逻辑点（供 `Yarn`、`Steps`、`PetMenu`）。
pub fn cocoa_to_ydown(pt: P2) -> (f64, f64) {
    (pt.x, -pt.y)
}

/// Y 向下逻辑点 → Cocoa 逻辑点（Y 向上）。
pub fn ydown_to_cocoa(x: f64, y: f64) -> P2 {
    p2(x, -y)
}

/// Cocoa 可见工作区矩形（Y 向上）→ `cat_effects::WorkArea`（Y 向下）。
pub fn visible_to_work_area(visible: NSRect) -> WorkArea {
    let min_x = visible.origin.x;
    let max_x = visible.origin.x + visible.size.width;
    let min_y = visible.origin.y;
    let max_y = visible.origin.y + visible.size.height;
    WorkArea::new(min_x, -max_y, max_x, -min_y)
}

pub fn monitors(mtm: MainThreadMarker) -> Vec<Monitor> {
    let screens = NSScreen::screens(mtm);
    screens
        .iter()
        .map(|s| Monitor { frame: s.frame(), visible: s.visibleFrame(), backing: s.backingScaleFactor().max(1.0) })
        .collect()
}

/// 点所在屏幕（或最近屏幕）的索引。
pub fn monitor_index_at(monitors: &[Monitor], pt: P2) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (idx, m) in monitors.iter().enumerate() {
        let min_x = m.frame.origin.x;
        let max_x = min_x + m.frame.size.width;
        let min_y = m.frame.origin.y;
        let max_y = min_y + m.frame.size.height;
        if pt.x >= min_x && pt.x <= max_x && pt.y >= min_y && pt.y <= max_y {
            return Some(idx);
        }
        let cx = pt.x.clamp(min_x, max_x);
        let cy = pt.y.clamp(min_y, max_y);
        let dist2 = (pt.x - cx).powi(2) + (pt.y - cy).powi(2);
        if best.is_none_or(|(d, _)| dist2 < d) {
            best = Some((dist2, idx));
        }
    }
    best.map(|(_, idx)| idx)
}

pub fn monitor_at(mtm: MainThreadMarker, pt: P2) -> Option<Monitor> {
    let list = monitors(mtm);
    monitor_index_at(&list, pt).map(|i| list[i])
}

/// 点所在屏幕（或最近屏幕）的 Retina 缩放倍率。
pub fn scale_for_monitors(monitors: &[Monitor], pt: P2) -> f64 {
    monitor_index_at(monitors, pt).map_or(1.0, |i| monitors[i].backing.max(1.0))
}

pub fn scale_at(mtm: MainThreadMarker, pt: P2) -> f64 {
    scale_for_monitors(&monitors(mtm), pt)
}

/// 多个 Cocoa 点是否都在同一块显示器上（供毛线球追逐判定）。
pub fn same_screen(mtm: MainThreadMarker, points: &[P2]) -> bool {
    let list = monitors(mtm);
    if list.is_empty() || points.len() < 2 {
        return true;
    }
    let first = monitor_index_at(&list, points[0]);
    points[1..].iter().all(|&p| monitor_index_at(&list, p) == first)
}

pub fn work_areas_from_monitors(monitors: &[Monitor]) -> Vec<Screen> {
    monitors
        .iter()
        .filter(|m| m.visible.size.width > 0.0 && m.visible.size.height > 0.0)
        .map(|m| Screen {
            min: p2(m.visible.origin.x, m.visible.origin.y),
            max: p2(m.visible.origin.x + m.visible.size.width, m.visible.origin.y + m.visible.size.height),
        })
        .collect()
}

pub fn work_areas(mtm: MainThreadMarker) -> Vec<Screen> {
    work_areas_from_monitors(&monitors(mtm))
}

/// 喂食：在宠物（桌宠模式）或光标（跟随模式）所在屏幕可见区域内放下小鱼干。
pub fn feed(mtm: MainThreadMarker, scene: &mut Scene, cursor: P2) -> Result<()> {
    let anchor = scene.cat.home().unwrap_or(cursor);
    let m = monitor_at(mtm, anchor).ok_or("找不到可用屏幕")?;
    let area = Screen {
        min: p2(m.visible.origin.x, m.visible.origin.y),
        max: p2(m.visible.origin.x + m.visible.size.width, m.visible.origin.y + m.visible.size.height),
    };
    scene.offer(anchor, area);
    Ok(())
}

/// 读取设置里保存的桌宠停放点（核心坐标，Y 向上；在 macOS 上直接对应 Cocoa 全局点）。
pub fn saved_home(settings: &Settings) -> Option<P2> {
    let [x, y] = settings.pet_position?;
    (x.is_finite() && y.is_finite()).then(|| p2(x, y))
}

/// 按当前所有屏幕的可见工作区修正桌宠停放位置，并在发生变化时保存。
pub fn fit(mtm: MainThreadMarker, scene: &mut Scene, store: &mut Store) -> Result<()> {
    if scene.cat.home().is_none() {
        return Ok(());
    }
    let areas = work_areas(mtm);
    if areas.is_empty() {
        super::log("暂时读不到显示区域，跳过位置校正");
        return Ok(());
    }
    scene.cat.fit_home(&areas);
    let current = scene.cat.home().map(|p| [p.x, p.y]);
    if current != store.settings().pet_position {
        store.update(|s| scene.save_home(s))?;
    }
    Ok(())
}

/// 启动或切换启用状态时把角色放到合适位置：桌宠模式恢复保存点并校正，跟随模式跳到光标处。
pub fn restore(mtm: MainThreadMarker, scene: &mut Scene, store: &mut Store, cursor: P2) -> Result<()> {
    if !store.settings().follow_cursor {
        let at = saved_home(store.settings()).unwrap_or(cursor);
        scene.cat.set_home(Some(at));
        fit(mtm, scene, store)?;
    } else {
        scene.cat.jump(cursor);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::{NSPoint, NSSize};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    #[test]
    fn retina_layouts_keep_feet_aligned_and_fit_canvas() {
        let max_cat = cat_settings::MAX_SIZE / 100.0;
        for backing in [1.0, 2.0, 3.0] {
            let win = layout(max_cat, backing);
            assert_eq!(win.frame.size.0, (win.size_pt.0 * backing).round() as u32);
            assert_eq!(win.frame.size.1, (win.size_pt.1 * backing).round() as u32);
            let feet_from_bottom_px = f64::from(win.frame.size.1 - win.frame.feet.1);
            assert!((f64::from(win.frame.feet.0) / backing - win.feet_from_bottom_left_pt.0).abs() < 1e-6);
            assert!((feet_from_bottom_px / backing - win.feet_from_bottom_left_pt.1).abs() < 1e-6);
            let origin = win.origin_for_feet(p2(500.25, 320.75));
            let rendered_feet_x = origin.0 + win.feet_from_bottom_left_pt.0;
            let rendered_feet_y = origin.1 + win.feet_from_bottom_left_pt.1;
            assert!((rendered_feet_x - 500.25).abs() <= 0.5 / backing + 1e-6);
            assert!((rendered_feet_y - 320.75).abs() <= 0.5 / backing + 1e-6);
        }
    }

    #[test]
    fn cocoa_ydown_roundtrip_and_work_area_match_scene_see_ball() {
        let pt = p2(-340.5, 420.25);
        let (x, y) = cocoa_to_ydown(pt);
        assert_eq!(ydown_to_cocoa(x, y), pt);

        let vis = rect(-1920.0, 40.0, 1920.0, 1015.0);
        let wa = visible_to_work_area(vis);
        assert_eq!(wa.left, -1920.0);
        assert_eq!(wa.right, 0.0);
        assert_eq!(wa.top, -1055.0);
        assert_eq!(wa.bottom, -40.0);
        // 与 Scene::see_ball 的 logical(x, y) = p2(x, -y) 对齐
        assert_eq!(ydown_to_cocoa(wa.left, wa.bottom), p2(-1920.0, 40.0));
        assert_eq!(ydown_to_cocoa(wa.right, wa.top), p2(0.0, 1055.0));
    }

    #[test]
    fn multi_monitor_scale_and_fit_home_handle_mixed_dpi_and_negative_coords() {
        let left_external = Monitor {
            frame: rect(-1920.0, 0.0, 1920.0, 1080.0),
            visible: rect(-1920.0, 0.0, 1920.0, 1055.0),
            backing: 1.0,
        };
        let built_in_retina = Monitor {
            frame: rect(0.0, 0.0, 1512.0, 982.0),
            visible: rect(0.0, 68.0, 1512.0, 882.0),
            backing: 2.0,
        };
        let screens = [left_external, built_in_retina];

        assert_eq!(scale_for_monitors(&screens, p2(400.0, 400.0)), 2.0);
        assert_eq!(scale_for_monitors(&screens, p2(-500.0, 500.0)), 1.0);
        assert_eq!(scale_for_monitors(&screens, p2(-2200.0, 500.0)), 1.0);
        assert_eq!(scale_for_monitors(&screens, p2(1800.0, 500.0)), 2.0);
        assert_eq!(monitor_index_at(&screens, p2(-500.0, 500.0)), Some(0));
        assert_eq!(monitor_index_at(&screens, p2(400.0, 400.0)), Some(1));

        let all = cat_core::builtins();
        let mut settings = Settings::default();
        settings.follow_cursor = false;
        let mut scene = Scene::new(&all[0], 1, &settings);
        scene.cat.set_home(Some(p2(-800.0, 400.0)));
        let remaining = work_areas_from_monitors(&[built_in_retina]);
        scene.cat.fit_home(&remaining);
        let home = scene.cat.home().unwrap();
        assert!(home.x >= remaining[0].min.x && home.x <= remaining[0].max.x);
        assert!(home.y >= remaining[0].min.y && home.y <= remaining[0].max.y);
    }
}
