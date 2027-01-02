//! 设置窗口宿主层的纯 Rust 调度、滚动惯性与多图层提交规划（供 macOS 宿主直接使用并在全平台单测）。
//!
//! 将窗口尺寸对齐、帧间隔调度、触控板/滚轮输入汇聚与四图层增量路由抽离为无平台依赖的纯逻辑，
//! 便于在 Linux / Windows / macOS CI 中直接验证“滚动时左侧预览不抽动、不丢帧、不移位”。
use std::time::Duration;

/// 滚动后短暂抑制微小鼠标抖动（避免触控板/滚轮期间 1–2px 抖动反复触发换装悬停试穿）。
pub const HOVER_SUPPRESS_WINDOW: Duration = Duration::from_millis(180);
/// 超过该逻辑距离的主动鼠标移动立刻解除滚动悬停抑制。
pub const HOVER_BREAK_DIST_SQ: i32 = 6 * 6;

/// 按可见屏幕区域计算逻辑窗口宽高（点），严格保持 960:640（3:2）整数比。
///
/// `w` 向下对齐到 3 的倍数后，`h = w * 2 / 3` 恒为精确整数，避免缩放屏（如 MacBook `visible_h = 651`
/// 产生的 `928×619`）在整窗 `base_layer` 与局部 `stage_layer` 之间出现亚像素拉伸跳动。
pub fn fit_logical_size(visible_w: f64, visible_h: f64) -> (f64, f64) {
    let max_w = (visible_w - 32.0).max(480.0);
    let max_h = (visible_h - 32.0).max(320.0);
    let raw_w = 960.0_f64.min(max_w).min(max_h * 1.5).floor();
    let w = ((raw_w as i64 / 3) * 3).max(480) as f64;
    let h = (w * 2.0) / 3.0;
    (w, h)
}

/// 窗口刷新节拍调度器（与 Windows `Studio` 宿主保持一致语义）。
///
/// 核心不变式：
/// 1. 提前提交输入/滚动帧时，`next_draw` 以 `now + interval` 重置，绝不在旧 `next_draw` 上叠加，
///    彻底杜绝连续 60Hz 滚动把 `next_draw` 推到未来数百毫秒导致预览停顿后抽动的问题；
/// 2. 从 30Hz 静置切入 60Hz 预览互动时，立即缩短尚未到期的等待时间。
#[derive(Clone, Debug)]
pub struct FrameScheduler {
    last: Option<Duration>,
    next: Duration,
}

impl Default for FrameScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameScheduler {
    pub fn new() -> Self {
        Self { last: None, next: Duration::ZERO }
    }

    /// 判定 `now` 时刻是否应当绘制一帧；返回 `true` 时同步更新下一帧目标时刻。
    pub fn should_draw(&mut self, now: Duration, dirty: bool, interacting: bool, interval: Duration) -> bool {
        if interacting {
            if let Some(last) = self.last {
                if self.next <= last + Duration::from_millis(33) {
                    self.next = self.next.min(last + interval);
                }
            }
        }
        if !dirty && now < self.next {
            return false;
        }
        self.last = Some(now);
        self.next = now + interval;
        true
    }

    /// 窗口最小化或恢复时重设下一帧目标时刻。
    pub fn defer_to(&mut self, next: Duration) {
        self.next = next;
    }
}

/// 滚动手势或惯性阶段（对应 macOS `NSEventPhase`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPhase {
    None,
    Began,
    Changed,
    Ended,
    Cancelled,
}

impl ScrollPhase {
    fn is_terminal(self) -> bool {
        matches!(self, Self::Ended | Self::Cancelled)
    }
}

/// 单条原生滚轮/触控板事件采样。
#[derive(Clone, Copy, Debug)]
pub struct ScrollSample {
    /// Cocoa `scrollingDeltaY`（正值向顶部滚、负值向底部滚）。
    pub delta_y: f64,
    /// 是否为触控板/精密滚动（`NSEvent::hasPreciseScrollingDeltas`）。
    pub precise: bool,
    /// 手指触摸阶段（`NSEvent::phase`）。
    pub phase: ScrollPhase,
    /// 松手后的惯性滚动阶段（`NSEvent::momentumPhase`）。
    pub momentum: ScrollPhase,
}

/// 合并后的单 tick 滚动指令。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollBatch {
    /// 像素滚动页（角色/换装/动作）的逻辑点位移（正值向下，负值向上）。
    pub pixels: i32,
    /// 离散格/行滚动（普通滚轮或设置页/缩放弹层，正值向下，负值向上）。
    pub steps: i32,
    /// 本批是否包含真实滚动手势/惯性活动（用于悬停抖动抑制）。
    pub active: bool,
}

/// 触控板（含松手惯性）与普通鼠标滚轮的统一累加器与悬停抖动抑制器。
#[derive(Clone, Debug, Default)]
pub struct ScrollController {
    pixel_acc: f64,
    step_acc: f64,
    last_scroll: Option<Duration>,
    hover_anchor: Option<(i32, i32)>,
}

impl ScrollController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 吸收一条滚动事件并累积到 `batch`（同一 tick 内多条事件自动合并）。
    pub fn push(
        &mut self,
        sample: ScrollSample,
        pixel_page: bool,
        size_pt_h: f64,
        now: Duration,
        batch: &mut ScrollBatch,
    ) {
        if sample.phase == ScrollPhase::Began {
            self.pixel_acc = 0.0;
            self.step_acc = 0.0;
        }

        let content_delta = -sample.delta_y;
        if content_delta.abs() > 1e-6 {
            batch.active = true;
            self.last_scroll = Some(now);
            let scale_to_dp = 640.0 / size_pt_h.max(1.0);
            if sample.precise {
                if pixel_page {
                    let dp = content_delta * scale_to_dp;
                    if self.pixel_acc != 0.0 && dp.signum() != self.pixel_acc.signum() {
                        self.pixel_acc = 0.0;
                    }
                    self.pixel_acc += dp;
                    let px = self.pixel_acc.trunc() as i32;
                    if px != 0 {
                        self.pixel_acc -= f64::from(px);
                        batch.pixels += px;
                    }
                } else {
                    // 设置页每行高 46dp，按 46dp = 1 行换算触控板平滑滚动。
                    let rows = (content_delta * scale_to_dp) / 46.0;
                    if self.step_acc != 0.0 && rows.signum() != self.step_acc.signum() {
                        self.step_acc = 0.0;
                    }
                    self.step_acc += rows;
                    let steps = self.step_acc.trunc() as i32;
                    if steps != 0 {
                        self.step_acc -= f64::from(steps);
                        batch.steps += steps;
                    }
                }
            } else {
                if self.step_acc != 0.0 && content_delta.signum() != self.step_acc.signum() {
                    self.step_acc = 0.0;
                }
                self.step_acc += content_delta;
                let steps = self.step_acc.trunc() as i32;
                if steps != 0 {
                    self.step_acc -= f64::from(steps);
                    batch.steps += steps;
                }
            }
        }

        if sample.momentum.is_terminal()
            || (sample.phase.is_terminal() && sample.momentum == ScrollPhase::None && content_delta.abs() <= 1e-6)
        {
            self.pixel_acc = 0.0;
            self.step_acc = 0.0;
        }
    }

    /// 滚动期间抑制微小指针抖动导致的意外悬停试穿；主动大幅移动或拖拽立即放行。
    pub fn should_suppress_hover(&mut self, x: i32, y: i32, now: Duration, dragging: bool) -> bool {
        if dragging {
            self.hover_anchor = None;
            return false;
        }
        let Some(last) = self.last_scroll else {
            self.hover_anchor = Some((x, y));
            return false;
        };
        if now.saturating_sub(last) >= HOVER_SUPPRESS_WINDOW {
            self.hover_anchor = Some((x, y));
            return false;
        }
        let (ax, ay) = *self.hover_anchor.get_or_insert((x, y));
        let dx = x - ax;
        let dy = y - ay;
        if dx * dx + dy * dy >= HOVER_BREAK_DIST_SQ {
            self.hover_anchor = Some((x, y));
            self.last_scroll = None;
            return false;
        }
        true
    }

    /// 鼠标点击、抬起或离开窗口时清理悬停锚点与残留累加。
    pub fn reset_pointer(&mut self) {
        self.hover_anchor = None;
    }

    /// 切页时重置残余小数滚动，避免带入下一页。
    pub fn reset_scroll(&mut self) {
        self.pixel_acc = 0.0;
        self.step_acc = 0.0;
    }
}

/// macOS 设置窗口的四层 `CALayer` 职责划分（从底到顶）：
/// `Base`（整窗静态底图） < `Right`（右侧滚动内容区） < `Move`（动作页活跃动作卡片） < `Stage`（左侧实时预览/放大舞台）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerSlot {
    Base,
    Right,
    Move,
    Stage,
}

/// 目标 `CALayer` 的逻辑点矩形（左上原点，`geometryFlipped = true`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// `Studio::window_patches` 输出的单个像素块描述。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatchDesc {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// 单层更新指令。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerUpdate {
    pub patch_index: usize,
    pub slot: LayerSlot,
    pub rect: LayerRect,
}

/// 一帧内对四层 `CALayer` 的原子提交计划（在同一 `CATransaction` 中无动画执行）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommitPlan {
    pub updates: Vec<LayerUpdate>,
    pub hide_right: bool,
    pub hide_move: bool,
    pub hide_stage: bool,
}

/// 将 `Studio::window_patches` 的像素块路由到各自独立的 `CALayer`，确保左侧 `Stage` 永远不被右侧块覆盖或隐藏。
pub fn plan_commit(patches: &[PatchDesc], size_pt: (f64, f64), backing: f64) -> CommitPlan {
    let full_w = (size_pt.0 * backing).round() as u32;
    let full_h = (size_pt.1 * backing).round() as u32;
    let render_scale = (size_pt.0 * backing) / 960.0;
    let right_x_px = (320.0 * render_scale).floor() as i32;
    let right_y_px = (84.0 * render_scale).floor() as i32;

    let mut plan = CommitPlan::default();
    let mut has_base = false;
    let mut has_right = false;
    let mut has_move = false;

    for (idx, p) in patches.iter().enumerate() {
        let is_full = p.x == 0 && p.y == 0 && p.w + 2 >= full_w && p.h + 2 >= full_h;
        let is_right_pane = !is_full
            && p.x >= right_x_px - 1
            && p.y <= right_y_px + 2
            && p.w + right_x_px.max(0) as u32 + 2 >= full_w
            && p.h + right_y_px.max(0) as u32 + 2 >= full_h;

        let (slot, rect) = if is_full {
            has_base = true;
            (LayerSlot::Base, LayerRect { x: 0.0, y: 0.0, w: size_pt.0, h: size_pt.1 })
        } else if is_right_pane {
            has_right = true;
            (
                LayerSlot::Right,
                LayerRect {
                    x: f64::from(p.x) / backing,
                    y: f64::from(p.y) / backing,
                    w: f64::from(p.w) / backing,
                    h: f64::from(p.h) / backing,
                },
            )
        } else if p.x >= right_x_px - 1 {
            has_move = true;
            (
                LayerSlot::Move,
                LayerRect {
                    x: f64::from(p.x) / backing,
                    y: f64::from(p.y) / backing,
                    w: f64::from(p.w) / backing,
                    h: f64::from(p.h) / backing,
                },
            )
        } else {
            (
                LayerSlot::Stage,
                LayerRect {
                    x: f64::from(p.x) / backing,
                    y: f64::from(p.y) / backing,
                    w: f64::from(p.w) / backing,
                    h: f64::from(p.h) / backing,
                },
            )
        };
        plan.updates.push(LayerUpdate { patch_index: idx, slot, rect });
    }

    if has_base {
        plan.hide_right = true;
        plan.hide_move = true;
        plan.hide_stage = true;
    } else if has_right || !has_move {
        plan.hide_move = true;
    }

    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_logical_size_keeps_exact_three_to_two_ratio() {
        for (vw, vh) in [
            (1024.0, 651.0),
            (1280.0, 720.0),
            (1440.0, 875.0),
            (1512.0, 982.0),
            (1728.0, 1117.0),
            (800.0, 500.0),
            (520.0, 400.0),
        ] {
            let (w, h) = fit_logical_size(vw, vh);
            assert_eq!(w as i64 % 3, 0, "({vw}x{vh}) -> w={w} 应为 3 的倍数");
            assert!((w * 2.0 - h * 3.0).abs() < 1e-9, "({vw}x{vh}) -> {w}x{h} 应严格满足 3:2");
            for backing in [1.0, 2.0, 3.0] {
                let scale = ((w * backing) / 960.0) as f32;
                let canvas_w = (960.0 * scale).round() as u32;
                let canvas_h = (640.0 * scale).round() as u32;
                assert_eq!(canvas_w, (w * backing).round() as u32);
                assert_eq!(canvas_h, (h * backing).round() as u32);
            }
        }
    }

    #[test]
    fn frame_scheduler_does_not_drift_under_continuous_scroll() {
        let mut sched = FrameScheduler::new();
        let mut drawn_ms = Vec::new();
        // 前 60 tick（1 秒）以 60Hz 连续触发滚动（dirty=true），随后 60 tick 静置（dirty=false）
        for tick in 0..120u64 {
            let now = Duration::from_secs_f64(tick as f64 / 60.0);
            let dirty = tick < 60;
            if sched.should_draw(now, dirty, false, Duration::from_millis(33)) {
                drawn_ms.push(now.as_secs_f64() * 1000.0);
            }
        }
        let max_gap = drawn_ms.windows(2).map(|w| w[1] - w[0]).fold(0.0f64, f64::max);
        assert!(max_gap <= 34.0, "滚动停下后预览帧间隔不得超过正常 33ms 节拍，实测 {max_gap:.1}ms");
    }

    #[test]
    fn scroll_controller_handles_trackpad_momentum_reversal_and_mouse_wheel() {
        let mut ctrl = ScrollController::new();
        let mut batch = ScrollBatch::default();

        // 1. 触控板细粒度平滑滚动（像素页）
        ctrl.push(
            ScrollSample { delta_y: -12.0, precise: true, phase: ScrollPhase::Began, momentum: ScrollPhase::None },
            true,
            640.0,
            Duration::from_millis(10),
            &mut batch,
        );
        ctrl.push(
            ScrollSample { delta_y: -8.0, precise: true, phase: ScrollPhase::Changed, momentum: ScrollPhase::None },
            true,
            640.0,
            Duration::from_millis(16),
            &mut batch,
        );
        assert_eq!(batch.pixels, 20);
        assert_eq!(batch.steps, 0);
        assert!(batch.active);

        // 2. 反向滑动立刻清零残余小数，无迟滞
        let mut rev = ScrollBatch::default();
        ctrl.push(
            ScrollSample { delta_y: -0.6, precise: true, phase: ScrollPhase::Changed, momentum: ScrollPhase::None },
            true,
            640.0,
            Duration::from_millis(32),
            &mut rev,
        );
        ctrl.push(
            ScrollSample { delta_y: 1.2, precise: true, phase: ScrollPhase::Changed, momentum: ScrollPhase::None },
            true,
            640.0,
            Duration::from_millis(48),
            &mut rev,
        );
        assert_eq!(rev.pixels, -1);

        // 3. 松手惯性阶段继续滚动，惯性结束后清空残余
        let mut mom = ScrollBatch::default();
        ctrl.push(
            ScrollSample { delta_y: -5.5, precise: true, phase: ScrollPhase::None, momentum: ScrollPhase::Changed },
            true,
            640.0,
            Duration::from_millis(64),
            &mut mom,
        );
        assert_eq!(mom.pixels, 5);
        ctrl.push(
            ScrollSample { delta_y: 0.0, precise: true, phase: ScrollPhase::None, momentum: ScrollPhase::Ended },
            true,
            640.0,
            Duration::from_millis(80),
            &mut mom,
        );
        assert_eq!(ctrl.pixel_acc, 0.0);

        // 4. 滚动后 180ms 内微小指针抖动被抑制，大幅移动立刻放行
        assert!(ctrl.should_suppress_hover(400, 300, Duration::from_millis(90), false));
        assert!(ctrl.should_suppress_hover(402, 301, Duration::from_millis(120), false));
        assert!(!ctrl.should_suppress_hover(420, 300, Duration::from_millis(130), false));

        // 5. 普通鼠标滚轮按格触发
        let mut wheel = ScrollBatch::default();
        ctrl.push(
            ScrollSample { delta_y: -2.0, precise: false, phase: ScrollPhase::None, momentum: ScrollPhase::None },
            true,
            640.0,
            Duration::from_millis(300),
            &mut wheel,
        );
        assert_eq!(wheel.steps, 2);
        assert_eq!(wheel.pixels, 0);
    }

    #[test]
    fn plan_commit_isolates_stage_right_and_move_layers() {
        let size = (927.0_f64, 618.0_f64);
        let backing = 2.0_f64;
        let scale = (size.0 * backing) / 960.0;
        let stage = PatchDesc {
            x: (24.0 * scale).round() as i32,
            y: (142.0 * scale).round() as i32,
            w: (288.0 * scale).ceil() as u32,
            h: (298.0 * scale).ceil() as u32,
        };
        let right = PatchDesc {
            x: (320.0 * scale).floor() as i32,
            y: (84.0 * scale).floor() as i32,
            w: (size.0 * backing).round() as u32 - (320.0 * scale).floor() as u32,
            h: (size.1 * backing).round() as u32 - (84.0 * scale).floor() as u32,
        };
        let mv = PatchDesc {
            x: (346.0 * scale).floor() as i32,
            y: (206.0 * scale).floor() as i32,
            w: (184.0 * scale).ceil() as u32,
            h: (96.0 * scale).ceil() as u32,
        };

        // 滚动帧：Stage + Right 分别提交，隐藏旧 Move，不隐藏 Stage
        let scroll_plan = plan_commit(&[stage, right], size, backing);
        assert_eq!(scroll_plan.updates.len(), 2);
        assert_eq!(scroll_plan.updates[0].slot, LayerSlot::Stage);
        assert_eq!(scroll_plan.updates[1].slot, LayerSlot::Right);
        assert!(!scroll_plan.hide_stage);
        assert!(!scroll_plan.hide_right);
        assert!(scroll_plan.hide_move);

        // 动作页双 patch：Stage + Move 分别提交，互不覆盖
        let action_plan = plan_commit(&[stage, mv], size, backing);
        assert_eq!(action_plan.updates.len(), 2);
        assert_eq!(action_plan.updates[0].slot, LayerSlot::Stage);
        assert_eq!(action_plan.updates[1].slot, LayerSlot::Move);
        assert!(!action_plan.hide_stage);
        assert!(!action_plan.hide_move);
    }
}
