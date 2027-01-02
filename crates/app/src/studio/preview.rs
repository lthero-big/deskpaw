//! 设置窗口左侧可互动实时预览舞台与放大预览弹层。
//!
//! 与桌面宠物共用 [`cat_core::Follower`]、[`cat_core::Puppet`]、[`cat_effects::Yarn`]、
//! [`cat_effects::render_food`] 与 [`cat_effects::render_effect`]，不另写一套动作或物理。

use super::{
    paint::{Canvas, Rect, INK, MUTED, PALE, RED, WHITE},
};
use cat_core::{
    math::{p2, wrap_angle, P2, PI},
    Act, Ball, Body, Character, Drawing, Follower, IdleMove, Look, MouseSample, MoveLibrary, Outfit, Puppet, Screen,
    State, Wardrobe,
};
use cat_effects::{
    render_effect, render_food, Anchors, EffectInput, EffectKind, FontSet, RenderTarget, Rgb, Vec2, WorkArea, Yarn,
    YarnInput, YarnStyle, YARN_CANVAS_SIZE, YARN_RADIUS,
};
use tiny_skia::{
    Color, FillRule, FilterQuality, IntSize, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    Rect as SkRect, Stroke, StrokeDash, Transform,
};

/// 左侧标准预览可动舞台区域（`288 × 298`，小于 300×300，位于顶部状态胶囊下方与底部分隔线上方）。
pub const STAGE_RECT: [f32; 4] = [24.0, 142.0, 288.0, 298.0];
/// 放大预览弹层卡片区域（`832 × 540`，居中覆盖设置窗口内容区，留出顶部导航栏）。
pub const ZOOM_CARD_RECT: [f32; 4] = [64.0, 80.0, 832.0, 540.0];
/// 放大预览可动舞台区域（`832 × 404`）。
pub const ZOOM_STAGE_RECT: [f32; 4] = [64.0, 128.0, 832.0, 404.0];

/// 默认正面 3/4 朝向。
pub const FRONT_HEADING: f32 = -1.08;
/// 放大预览的三档倍率。
pub const ZOOM_LEVELS: [f32; 3] = [1.0, 1.5, 2.0];

const STAGE_PAD: f32 = 8.0;
const ZOOM_PAD: f32 = 10.0;
const STAGE_MEADOW_TOP: f32 = 344.0;
const ZOOM_MEADOW_TOP: f32 = 376.0;
const ORBIT_DRAG_THRESHOLD: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewAction {
    Stage,
    Feed,
    Yarn,
    Reset,
    Zoom,
    CloseZoom,
    ZoomLevel(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusBadge {
    Live,
    HoverTryOn(String),
    ActionSync(String),
    Orbiting(String),
    Feeding,
    PlayingYarn,
}

/// 角色与当前穿搭在核心 `240 × 220` 画布上的实际可视包络（相对脚底原点 `(120, 58)`，单位为未缩放画布点）。
#[derive(Clone, Copy, Debug)]
pub struct Extents {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub jump_top: f32,
}

impl Default for Extents {
    fn default() -> Self {
        Self { left: 68.0, right: 68.0, top: 118.0, bottom: 26.0, jump_top: 146.0 }
    }
}

/// 按当前状态、朝向与缩放算出的舞台安全区（逻辑 dp，y 向下）。
#[derive(Clone, Copy, Debug)]
pub struct StageLayout {
    pub stage: [f32; 4],
    pub pet_scale: f32,
    pub center: (f64, f64),
    pub walk: WorkArea,
    pub yarn_area: WorkArea,
}

pub struct Preview {
    character: Character,
    saved_outfit: Outfit,
    hover_outfit: Option<(String, Outfit)>,
    coat: Vec<(String, [f32; 3])>,
    outline: (f32, Option<[f32; 3]>),
    extents: Extents,
    pub follower: Follower,
    pub puppet: Puppet,
    pub yarn: Yarn,
    interacted: bool,
    zoomed: bool,
    zoom_index: u8,
    pressed_stage: bool,
    orbit_dragging: bool,
    orbit_start: Option<(f64, f64)>,
    orbit_last_x: Option<f64>,
    resetting: bool,
    action_sync: Option<IdleMove>,
    action_loop_pause: f32,
    cursor_in_stage: bool,
    last_cursor: (f64, f64),
    cursor_idle: f32,
    zoom_boost: f32,
    hover_btn: Option<PreviewAction>,
    hover_random: bool,
    flash_btn: Option<(PreviewAction, f32)>,
    last_time: Option<f32>,
    last_badge: StatusBadge,
    needs_extras_retry: bool,
    stage_dirty_chrome: bool,
}

impl Preview {
    pub fn new(
        c: &Character,
        outfit: Outfit,
        wardrobe: &Wardrobe,
        coat: Vec<(String, [f32; 3])>,
        outline: (f32, Option<[f32; 3]>),
    ) -> Self {
        let mut follower = Follower::new(c.anchor, 0xD35C_1065);
        follower.allow_sleep = false;
        follower.idle_moves = false;
        follower.bat_cursor = true;
        follower.state.heading = FRONT_HEADING;

        let mut puppet = Puppet::with_wardrobe(c, wardrobe);
        puppet.wear(&outfit, wardrobe);
        puppet.set_coat(coat.iter().map(|(k, v)| (k.as_str(), *v)));
        puppet.set_outline(outline.0, outline.1);
        puppet.snap(&follower.state);

        let extents = measure_extents(c, &outfit, wardrobe, outline.0);
        let mut this = Self {
            character: c.clone(),
            saved_outfit: outfit,
            hover_outfit: None,
            coat,
            outline,
            extents,
            follower,
            puppet,
            yarn: Yarn::new(),
            interacted: false,
            zoomed: false,
            zoom_index: 1, // 默认 1.5×
            pressed_stage: false,
            orbit_dragging: false,
            orbit_start: None,
            orbit_last_x: None,
            resetting: false,
            action_sync: None,
            action_loop_pause: 0.0,
            cursor_in_stage: false,
            last_cursor: (168.0, 380.0),
            cursor_idle: 10.0,
            zoom_boost: 0.,
            hover_btn: None,
            hover_random: false,
            flash_btn: None,
            last_time: None,
            last_badge: StatusBadge::Live,
            needs_extras_retry: false,
            stage_dirty_chrome: false,
        };
        let layout = this.layout();
        this.follower.size = f64::from(layout.pet_scale);
        this.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
        this.follower.state.heading = FRONT_HEADING;
        this.puppet.snap(&this.follower.state);
        this
    }

    pub fn zoomed(&self) -> bool {
        self.zoomed
    }

    pub fn zoom_level(&self) -> f32 {
        ZOOM_LEVELS[self.zoom_index.min(2) as usize]
    }

    pub fn is_dragging(&self) -> bool {
        self.pressed_stage || self.orbit_dragging
    }

    #[cfg(test)]
    pub fn has_hover_outfit(&self) -> bool {
        self.hover_outfit.is_some()
    }

    #[cfg(test)]
    pub fn extents(&self) -> Extents {
        self.extents
    }

    pub fn effective_outfit(&self) -> &Outfit {
        self.hover_outfit.as_ref().map(|(_, o)| o).unwrap_or(&self.saved_outfit)
    }

    /// 预览当前是否有活跃互动（无互动时不提高刷新率，也不做多余物理模拟）。
    pub fn is_interacting(&self) -> bool {
        self.zoom_boost > 0.
            || self.hover_outfit.is_some()
            || self.interacted
                && ((self.cursor_in_stage && self.cursor_idle < 0.5)
                    || self.orbit_dragging
                    || self.pressed_stage
                    || self.resetting
                    || self.yarn.is_present()
                    || self.follower.food().is_some()
                    || self.action_sync.is_some()
                    || self.flash_btn.is_some()
                    || !matches!(self.follower.state.act, Act::Idle | Act::Sit | Act::Sleep)
                    || self.follower.state.idle_move.is_some())
    }

    /// 取出是否需要重绘静态外壳（例如顶部状态胶囊文字变化）。
    pub fn take_chrome_dirty(&mut self) -> bool {
        std::mem::take(&mut self.stage_dirty_chrome)
    }

    /// 扩展着色器刚在后台编译完成时，清掉等待标记并通知外壳刷新。
    pub fn on_extras_ready(&mut self) -> bool {
        if std::mem::take(&mut self.needs_extras_retry) {
            self.stage_dirty_chrome = true;
            return true;
        }
        false
    }

    /// 同步角色、已保存穿搭、毛色与描边；尽量保留当前互动姿势与朝向，无硬切。
    pub fn sync_appearance(
        &mut self,
        c: &Character,
        outfit: Outfit,
        wardrobe: &Wardrobe,
        coat: Vec<(String, [f32; 3])>,
        outline: (f32, Option<[f32; 3]>),
    ) {
        let char_changed = self.character.id != c.id;
        let outfit_changed = self.saved_outfit != outfit;
        let outline_changed = (self.outline.0 - outline.0).abs() > 1e-4 || self.outline.1 != outline.1;
        let coat_changed = self.coat != coat;

        if !char_changed && !outfit_changed && !outline_changed && !coat_changed {
            return;
        }

        self.character = c.clone();
        self.saved_outfit = outfit;
        self.coat = coat;
        self.outline = outline;

        let eff = self.effective_outfit().clone();
        if char_changed {
            self.follower.anchor = c.anchor;
            self.puppet.replace_look(c, wardrobe, outline.0, outline.1, &eff, &self.follower.state);
        } else {
            self.puppet.wear(&eff, wardrobe);
            self.puppet.set_outline(outline.0, outline.1);
        }
        self.puppet.set_coat(self.coat.iter().map(|(k, v)| (k.as_str(), *v)));

        if char_changed || outfit_changed || outline_changed {
            self.extents = measure_extents(c, &eff, wardrobe, outline.0);
            self.clamp_entities_to_layout();
        }
    }

    /// 悬停试穿：只改变预览视觉，绝不修改 `Settings`；传 `None` 立即恢复原装。
    pub fn set_hover_outfit(&mut self, next: Option<(String, Outfit)>, wardrobe: &Wardrobe) -> bool {
        if self.hover_outfit == next {
            return false;
        }
        self.hover_outfit = next;
        let eff = self.effective_outfit().clone();
        self.puppet.wear(&eff, wardrobe);
        self.extents = measure_extents(&self.character, &eff, wardrobe, self.outline.0);
        self.clamp_entities_to_layout();
        self.stage_dirty_chrome = true;
        true
    }

    pub fn clear_hover_outfit(&mut self, wardrobe: &Wardrobe) -> bool {
        self.set_hover_outfit(None, wardrobe)
    }

    /// 同步最新动作库（支持内容包热更新新增/覆盖/移除闲置小动作）。
    pub fn set_moves(&mut self, moves: MoveLibrary) {
        self.follower.set_moves(moves.clone());
        if let Some(cur) = self.action_sync.as_ref() {
            let next = moves.get(cur.id()).cloned();
            if next != self.action_sync {
                self.set_action_sync(next);
            }
        }
    }

    /// 与动作页联动：点击或悬停动作卡片时，左侧大预览同步播放同一动作。
    pub fn set_action_sync(&mut self, mv: Option<IdleMove>) -> bool {
        if self.action_sync == mv {
            return false;
        }
        self.action_sync = mv.clone();
        self.action_loop_pause = 0.0;
        if let Some(m) = mv {
            self.wake_interactive();
            self.orbit_dragging = false;
            self.pressed_stage = false;
            self.resetting = false;
            self.yarn.remove();
            self.follower.ball = None;
            let layout = self.layout();
            self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
            self.follower.try_idle_move(m);
        } else if self.interacted && self.follower.state.idle_move.is_some() {
            self.follower.state.play(Act::Idle, false);
        }
        self.stage_dirty_chrome = true;
        true
    }

    pub fn set_zoomed(&mut self, on: bool) -> bool {
        if self.zoomed == on {
            return false;
        }
        let old = self.layout();
        let old_p = core_to_stage(self.follower.pos);
        let rel = (old_p.0 - old.center.0, old_p.1 - old.center.1);
        self.zoomed = on;
        self.zoom_boost = 0.5;
        self.pressed_stage = false;
        self.orbit_dragging = false;
        self.orbit_start = None;
        self.orbit_last_x = None;
        self.hover_btn = None;
        if on {
            self.wake_interactive();
        }
        if self.yarn.is_present() {
            self.yarn.remove();
            self.follower.ball = None;
        }
        let next = self.layout();
        let heading = self.follower.state.heading;
        self.follower.size = f64::from(next.pet_scale);
        let nx = (next.center.0 + rel.0 * 0.5).clamp(next.walk.left, next.walk.right);
        let ny = (next.center.1 + rel.1 * 0.5).clamp(next.walk.top, next.walk.bottom);
        self.follower.jump(stage_to_core(nx, ny));
        if self.follower.home().is_some() {
            self.follower.set_home(Some(stage_to_core(next.center.0, next.center.1)));
            self.follower.state.heading = heading;
        }
        self.puppet.snap(&self.follower.state);
        self.stage_dirty_chrome = true;
        true
    }

    pub fn set_zoom_index(&mut self, idx: u8) -> bool {
        let idx = idx.min(2);
        if self.zoom_index == idx {
            return false;
        }
        self.zoom_index = idx;
        self.zoom_boost = 0.5;
        self.clamp_entities_to_layout();
        self.stage_dirty_chrome = true;
        true
    }

    pub fn step_zoom_wheel(&mut self, delta: i32) -> bool {
        if !self.zoomed || delta == 0 {
            return false;
        }
        let next = if delta < 0 {
            self.zoom_index.saturating_add(1).min(2)
        } else {
            self.zoom_index.saturating_sub(1)
        };
        self.set_zoom_index(next)
    }

    pub fn flash_random(&mut self) {
        self.stage_dirty_chrome = true;
    }

    pub fn trigger(&mut self, action: PreviewAction, x: i32, y: i32) -> bool {
        match action {
            PreviewAction::Stage => {
                self.wake_interactive();
                self.pressed_stage = true;
                self.orbit_dragging = false;
                self.orbit_start = Some((f64::from(x), f64::from(y)));
                self.orbit_last_x = Some(f64::from(x));
                self.resetting = false;
                self.action_sync = None;
                true
            }
            PreviewAction::Feed => {
                self.wake_interactive();
                self.action_sync = None;
                self.orbit_dragging = false;
                self.pressed_stage = false;
                self.resetting = false;
                self.yarn.remove();
                self.follower.ball = None;
                let layout = self.layout();
                let (px, _) = core_to_stage(self.follower.pos);
                let half_span = ((layout.walk.right - layout.walk.left) * 0.42).min(if self.zoomed { 150.0 } else { 72.0 });
                let target_x = if px > layout.center.0 + 8.0 {
                    (layout.center.0 - half_span).max(layout.walk.left)
                } else {
                    (layout.center.0 + half_span).min(layout.walk.right)
                };
                let target_y = (layout.center.1 + 8.0).clamp(layout.walk.top, layout.walk.bottom);
                let heading = self.follower.state.heading;
                let pos = self.follower.pos;
                self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
                self.follower.jump(pos);
                self.follower.state.heading = heading;
                self.follower.feed(stage_to_core(target_x, target_y));
                self.flash_btn = Some((PreviewAction::Feed, 0.35));
                self.stage_dirty_chrome = true;
                true
            }
            PreviewAction::Yarn => {
                self.wake_interactive();
                self.action_sync = None;
                self.orbit_dragging = false;
                self.pressed_stage = false;
                self.resetting = false;
                let layout = self.layout();
                if self.yarn.is_present() {
                    self.yarn.remove();
                    self.follower.ball = None;
                    let heading = self.follower.state.heading;
                    let pos = self.follower.pos;
                    self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
                    self.follower.jump(pos);
                    self.follower.state.heading = heading;
                } else {
                    let heading = self.follower.state.heading;
                    let pos = self.follower.pos;
                    self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
                    self.follower.jump(pos);
                    self.follower.state.heading = heading;
                    let yscale = self.yarn_scale();
                    let start_x = (layout.yarn_area.left + 26.0).min(layout.center.0);
                    let start_y = (layout.yarn_area.bottom - 14.0).max(layout.yarn_area.top);
                    self.yarn.toss_with_velocity(start_x, start_y, 260.0, -70.0, yscale);
                }
                self.flash_btn = Some((PreviewAction::Yarn, 0.35));
                self.stage_dirty_chrome = true;
                true
            }
            PreviewAction::Reset => {
                self.wake_interactive();
                self.action_sync = None;
                self.orbit_dragging = false;
                self.pressed_stage = false;
                self.yarn.remove();
                self.follower.ball = None;
                self.resetting = true;
                let layout = self.layout();
                let heading = self.follower.state.heading;
                let pos = self.follower.pos;
                self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
                self.follower.jump(pos);
                self.follower.state.heading = heading;
                self.flash_btn = Some((PreviewAction::Reset, 0.35));
                self.stage_dirty_chrome = true;
                true
            }
            PreviewAction::Zoom => self.set_zoomed(true),
            PreviewAction::CloseZoom => self.set_zoomed(false),
            PreviewAction::ZoomLevel(i) => self.set_zoom_index(i),
        }
    }

    /// 鼠标移动：驱动悬停高亮、拖拽 360° 转身、以及舞台内追光标。
    pub fn pointer_move(&mut self, x: i32, y: i32, hovered_action: Option<super::Action>) -> bool {
        let mut changed = false;
        let btn = match hovered_action {
            Some(super::Action::Preview(a)) if a != PreviewAction::Stage => Some(a),
            _ => None,
        };
        let rand_hover = matches!(hovered_action, Some(super::Action::Random))
            && (if self.zoomed {
                (486..=624).contains(&x) && (568..=608).contains(&y)
            } else {
                (38..=164).contains(&x) && (556..=594).contains(&y)
            });
        if self.hover_btn != btn || self.hover_random != rand_hover {
            self.hover_btn = btn;
            self.hover_random = rand_hover;
            self.stage_dirty_chrome = true;
            changed = true;
        }
        let fx = f64::from(x);
        let fy = f64::from(y);
        let stage = self.active_stage_rect();
        let in_stage = fx >= f64::from(stage[0])
            && fx <= f64::from(stage[0] + stage[2])
            && fy >= f64::from(stage[1])
            && fy <= f64::from(stage[1] + stage[3]);

        if self.pressed_stage {
            if let Some((sx, sy)) = self.orbit_start {
                if !self.orbit_dragging && (fx - sx).hypot(fy - sy) >= ORBIT_DRAG_THRESHOLD {
                    self.orbit_dragging = true;
                    self.orbit_last_x = Some(fx);
                    self.stage_dirty_chrome = true;
                    changed = true;
                }
            }
            if self.orbit_dragging {
                if let Some(prev_x) = self.orbit_last_x {
                    let dx = fx - prev_x;
                    let sensitivity = if self.zoomed { 0.018 } else { 0.026 };
                    let d_angle = (dx * sensitivity) as f32;
                    self.follower.state.heading = wrap_angle(self.follower.state.heading + d_angle);
                    self.follower.state.turn_rate = (d_angle / 0.033).clamp(-14.0, 14.0);
                }
                self.orbit_last_x = Some(fx);
            }
            self.last_cursor = (fx, fy);
            return changed;
        }

        if in_stage {
            self.wake_interactive();
            if (fx - self.last_cursor.0).hypot(fy - self.last_cursor.1) > 0.5 {
                self.cursor_idle = 0.0;
            }
            self.last_cursor = (fx, fy);
        }
        self.cursor_in_stage = in_stage;
        changed
    }

    /// 鼠标松开：短按触发开心互动（呼噜/爱心），拖拽则平滑停在当前角度以便查看侧面/背面。
    pub fn release(&mut self) -> bool {
        if !self.pressed_stage && !self.orbit_dragging {
            return false;
        }
        let was_click = self.pressed_stage && !self.orbit_dragging;
        self.pressed_stage = false;
        self.orbit_dragging = false;
        self.orbit_start = None;
        self.orbit_last_x = None;
        self.follower.state.turn_rate = 0.0;
        if was_click {
            let heading = self.follower.state.heading;
            let pos = self.follower.pos;
            if self.follower.home().is_none() {
                self.follower.set_home(Some(pos));
                self.follower.state.heading = heading;
            }
            self.follower.state.loudness = 0.8;
            self.follower.state.play(Act::Purr, true);
        }
        self.stage_dirty_chrome = true;
        true
    }

    /// 鼠标离开窗口或窗口失焦：安全释放拖拽与悬停状态，不触发误保存。
    pub fn leave(&mut self) -> bool {
        let mut changed = false;
        if self.hover_btn.take().is_some() || std::mem::take(&mut self.hover_random) {
            self.stage_dirty_chrome = true;
            changed = true;
        }
        self.cursor_in_stage = false;
        if self.pressed_stage || self.orbit_dragging {
            self.pressed_stage = false;
            self.orbit_dragging = false;
            self.orbit_start = None;
            self.orbit_last_x = None;
            self.follower.state.turn_rate = 0.0;
            self.stage_dirty_chrome = true;
            changed = true;
        }
        changed
    }

    /// 计算当前舞台与安全活动区：综合角色与当前服饰实际宽度/高度/跳跃余量，保证任何缩放都不裁切。
    pub fn layout(&self) -> StageLayout {
        let (stage, pad, meadow_top, requested) = if self.zoomed {
            (ZOOM_STAGE_RECT, ZOOM_PAD, ZOOM_MEADOW_TOP, 1.15 * self.zoom_level())
        } else {
            (STAGE_RECT, STAGE_PAD, STAGE_MEADOW_TOP, 1.12)
        };
        let avail_w = (stage[2] - 2.0 * pad).max(40.0);
        let avail_h = (stage[3] - 2.0 * pad).max(40.0);
        let total_w = (self.extents.left + self.extents.right).max(40.0);
        let total_h = (self.extents.jump_top + self.extents.bottom).max(40.0);
        let fit_scale = (avail_w / total_w).min(avail_h / total_h);
        let pet_scale = requested.min(fit_scale).max(0.35);

        let left_margin = f64::from(pad + self.extents.left * pet_scale);
        let right_margin = f64::from(pad + self.extents.right * pet_scale);
        let top_margin = f64::from(pad + self.extents.jump_top * pet_scale);
        let bottom_margin = f64::from(pad + self.extents.bottom * pet_scale);

        let stage_l = f64::from(stage[0]);
        let stage_t = f64::from(stage[1]);
        let stage_r = f64::from(stage[0] + stage[2]);
        let stage_b = f64::from(stage[1] + stage[3]);

        let mut min_x = stage_l + left_margin;
        let mut max_x = stage_r - right_margin;
        if min_x > max_x {
            let mid = (stage_l + stage_r) * 0.5;
            min_x = mid;
            max_x = mid;
        }
        let mut min_y = (stage_t + top_margin).max(f64::from(meadow_top));
        let mut max_y = stage_b - bottom_margin;
        if min_y > max_y {
            // 若跳跃最高点略高于草地上沿，优先保证头顶与脚底都在舞台内
            let safe_min_y = stage_t + top_margin;
            if safe_min_y <= max_y {
                min_y = safe_min_y;
            } else {
                let mid = (stage_t + stage_b) * 0.5 + f64::from(self.extents.top - self.extents.bottom) * 0.25 * f64::from(pet_scale);
                let mid = mid.clamp(stage_t + 20.0, stage_b - 12.0);
                min_y = mid;
                max_y = mid;
            }
        }
        let center_x = ((stage_l + stage_r) * 0.5).clamp(min_x, max_x);
        let center_y = (max_y - (max_y - min_y) * 0.28).clamp(min_y, max_y);

        // 毛线球活动区也限制在舞台安全区内，防止角色追球时把尾巴或披风挤出舞台边缘
        let yr = YARN_RADIUS * self.yarn_scale() + 4.0;
        let yarn_l = (min_x.max(stage_l + yr)).min(max_x);
        let yarn_r = (max_x.min(stage_r - yr)).max(yarn_l);
        let yarn_t = (min_y.max(stage_t + yr)).min(max_y);
        let yarn_b = (max_y.min(stage_b - yr)).max(yarn_t);

        StageLayout {
            stage,
            pet_scale,
            center: (center_x, center_y),
            walk: WorkArea::new(min_x, min_y, max_x, max_y),
            yarn_area: WorkArea::new(yarn_l, yarn_t, yarn_r, yarn_b),
        }
    }

    fn active_stage_rect(&self) -> [f32; 4] {
        if self.zoomed { ZOOM_STAGE_RECT } else { STAGE_RECT }
    }

    fn yarn_scale(&self) -> f64 {
        if self.zoomed { 0.92 } else { 0.78 }
    }

    fn wake_interactive(&mut self) {
        if !self.interacted {
            self.interacted = true;
            let layout = self.layout();
            self.follower.size = f64::from(layout.pet_scale);
            self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
            self.follower.state.heading = FRONT_HEADING;
            self.puppet.snap(&self.follower.state);
        }
    }

    fn clamp_entities_to_layout(&mut self) {
        let layout = self.layout();
        self.follower.size = f64::from(layout.pet_scale);
        let (mut px, mut py) = core_to_stage(self.follower.pos);
        px = px.clamp(layout.walk.left, layout.walk.right);
        py = py.clamp(layout.walk.top, layout.walk.bottom);
        self.follower.pos = stage_to_core(px, py);
        if self.follower.home().is_some() {
            let heading = self.follower.state.heading;
            let act = self.follower.state.act;
            let t = self.follower.state.t;
            let mv = self.follower.state.idle_move.clone();
            self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
            self.follower.jump(stage_to_core(px, py));
            self.follower.state.heading = heading;
            self.follower.state.act = act;
            self.follower.state.t = t;
            self.follower.state.idle_move = mv;
        }
    }

    /// 推进一帧模拟。无互动时直接按 `time` 取稳定呼吸态，既零额外开销又保持静止测试确定性。
    pub fn step(&mut self, time: f32) {
        let prev = self.last_time.replace(time);
        let dt = prev.map(|p| (time - p).clamp(0.0, 0.05)).unwrap_or(0.0);

        self.zoom_boost = (self.zoom_boost - dt).max(0.);
        if let Some((_, rem)) = &mut self.flash_btn {
            *rem -= dt;
            if *rem <= 0.0 {
                self.flash_btn = None;
                self.stage_dirty_chrome = true;
            }
        }

        let layout = self.layout();
        self.follower.size = f64::from(layout.pet_scale);

        if !self.interacted {
            self.follower.pos = stage_to_core(layout.center.0, layout.center.1);
            self.follower.state = State::still(Act::Idle, time, FRONT_HEADING, 1.6);
            self.puppet.snap(&self.follower.state);
            self.sync_badge();
            return;
        }

        if dt <= 1e-6 {
            self.sync_badge();
            return;
        }

        let dt64 = f64::from(dt);

        // 1. 拖拽 360° 转身中：保持平滑呼吸与服饰飘动，不硬切
        if self.orbit_dragging {
            self.follower.state.play(Act::Idle, false);
            self.follower.state.gaze = Default::default();
            let mut rng = cat_core::Rng::new(0x1065 ^ (time.to_bits() as u64));
            self.follower.state.step(dt, &mut rng);
            self.puppet.tick(&self.follower.state, dt);
            self.sync_badge();
            return;
        }

        // 2. 回到正面平滑归位
        if self.resetting {
            let (px, py) = core_to_stage(self.follower.pos);
            let k = 1.0 - (-10.0 * dt64).exp();
            let nx = (px + (layout.center.0 - px) * k).clamp(layout.walk.left, layout.walk.right);
            let ny = (py + (layout.center.1 - py) * k).clamp(layout.walk.top, layout.walk.bottom);
            self.follower.pos = stage_to_core(nx, ny);
            let diff = wrap_angle(FRONT_HEADING - self.follower.state.heading);
            let step_h = diff * (1.0 - (-11.0 * dt).exp());
            self.follower.state.heading = wrap_angle(self.follower.state.heading + step_h);
            self.follower.state.turn_rate = step_h / dt;
            self.follower.state.gaze = Default::default();
            self.follower.state.play(Act::Idle, false);
            let mut rng = cat_core::Rng::new(0x1066 ^ (time.to_bits() as u64));
            self.follower.state.step(dt, &mut rng);
            self.puppet.tick(&self.follower.state, dt);
            if diff.abs() < 0.02 && (nx - layout.center.0).hypot(ny - layout.center.1) < 1.0 {
                self.follower.state.heading = FRONT_HEADING;
                self.follower.state.turn_rate = 0.0;
                self.follower.pos = stage_to_core(layout.center.0, layout.center.1);
                self.resetting = false;
                self.stage_dirty_chrome = true;
            }
            self.sync_badge();
            return;
        }

        // 3. 动作页同步循环播放
        if let Some(mv) = self.action_sync.as_ref() {
            if self.follower.home().is_none() {
                self.follower.set_home(Some(stage_to_core(layout.center.0, layout.center.1)));
            }
            if self.follower.state.idle_move.as_ref() != Some(mv) {
                self.action_loop_pause += dt;
                if self.action_loop_pause >= 0.30 {
                    self.action_loop_pause = 0.0;
                    self.follower.try_idle_move(mv.clone());
                }
            } else {
                self.action_loop_pause = 0.0;
            }
        }

        // 4. 毛线球物理（限定在舞台安全区内）
        if self.yarn.is_present() {
            let yscale = self.yarn_scale();
            self.yarn.step(&YarnInput {
                cursor_x: self.last_cursor.0,
                cursor_y: self.last_cursor.1,
                held: false,
                just_pressed: false,
                dt: dt64,
                scale: yscale,
                work_area: layout.yarn_area,
            });
            let (yx, yy) = self.yarn.position();
            let (vx, vy) = self.yarn.velocity();
            self.follower.ball = Some(Ball {
                pos: stage_to_core(yx, yy),
                vel: p2(vx, -vy),
                grabbed: self.yarn.is_grabbed(),
                area: Some(Screen {
                    min: stage_to_core(layout.yarn_area.left, layout.yarn_area.bottom),
                    max: stage_to_core(layout.yarn_area.right, layout.yarn_area.top),
                }),
            });
        } else {
            self.follower.ball = None;
        }

        // 5. 鼠标在舞台内移动时追光标；离开或静置后自然停在原地/居中
        self.cursor_idle += dt;
        let can_chase = self.cursor_in_stage
            && !self.yarn.is_present()
            && self.follower.food().is_none()
            && self.action_sync.is_none()
            && self.follower.state.act != Act::Purr;

        if can_chase {
            if self.follower.home().is_some() {
                let heading = self.follower.state.heading;
                let pos = self.follower.pos;
                self.follower.set_home(None);
                self.follower.jump(pos);
                self.follower.state.heading = heading;
            }
        } else if self.follower.home().is_none() {
            // 离开舞台后留在当前位置，不突兀跳回，保留自然过渡
            let heading = self.follower.state.heading;
            let pos = self.follower.pos;
            let act = self.follower.state.act;
            let t = self.follower.state.t;
            self.follower.set_home(Some(pos));
            self.follower.state.heading = heading;
            self.follower.state.act = act;
            self.follower.state.t = t;
        }

        let target_x = self.last_cursor.0.clamp(layout.walk.left, layout.walk.right);
        let target_y = self.last_cursor.1.clamp(layout.walk.top, layout.walk.bottom);
        let sample = MouseSample { p: stage_to_core(target_x, target_y), ..MouseSample::default() };
        self.follower.step(dt64, &sample, &mut self.puppet);

        // 6. 二次安全边界约束：先按预估安全区夹紧，再按本帧实际 Drawing 实时包络修正，确保零裁切
        let (mut px, mut py) = core_to_stage(self.follower.pos);
        px = px.clamp(layout.walk.left, layout.walk.right);
        py = py.clamp(layout.walk.top, layout.walk.bottom);
        self.follower.pos = stage_to_core(px, py);

        if let Some(hit) = self.follower.ball_hit {
            self.yarn.hit(hit.x * 0.72, -hit.y * 0.72);
        }

        self.sync_badge();
    }

    pub fn status_badge(&self) -> StatusBadge {
        if let Some((name, _)) = &self.hover_outfit {
            return StatusBadge::HoverTryOn(name.clone());
        }
        if self.orbit_dragging {
            let (dir, deg) = heading_label(self.follower.state.heading);
            return StatusBadge::Orbiting(format!("转身 · {dir} {deg}°"));
        }
        if let Some(mv) = &self.action_sync {
            return StatusBadge::ActionSync(mv.name().to_owned());
        }
        if self.follower.food().is_some() || self.follower.state.act == Act::Eat {
            return StatusBadge::Feeding;
        }
        if self.yarn.is_present() {
            return StatusBadge::PlayingYarn;
        }
        StatusBadge::Live
    }

    fn sync_badge(&mut self) {
        let now = self.status_badge();
        if now != self.last_badge {
            // 连续转身时角度文字随舞台更新，只有切换状态才需重画外壳。
            if !matches!((&self.last_badge, &now), (StatusBadge::Orbiting(_), StatusBadge::Orbiting(_))) {
                self.stage_dirty_chrome = true;
            }
            self.last_badge = now;
        }
    }

    /// 把左侧预览卡片静态外壳画到 `Canvas::base`（含背景、状态胶囊、放大按钮、名称、提示与 2×2 快捷按钮）。
    pub fn paint_panel(&self, p: &mut Canvas, follow_cursor: bool) {
        let scale = p.scale();
        let font = p.font().clone();
        let bold = p.bold().clone();
        let dst = p.base_mut();

        draw_stage_backdrop(dst, scale, [24.0, 92.0, 288.0, 524.0], 22.0, 444.0);
        fill_rrect_tb(dst, scale, [24.0, 444.0, 288.0, 172.0], 0.0, 22.0, 0xfff3df, 255);

        let badge = self.status_badge();
        if !self.orbit_dragging || self.zoomed {
            draw_status_pill(dst, scale, &bold, 38.0, 106.0, 190.0, &badge);
        }

        // 右上角「放大」按钮
        let zoom_hover = self.hover_btn == Some(PreviewAction::Zoom);
        let (zb, zbg, zfg) = if zoom_hover { (RED, PALE, RED) } else { (0xe8d7c6, 0xfffaf3, INK) };
        fill_rrect(dst, scale, [236.0, 106.0, 62.0, 28.0], 14.0, zb, 255);
        fill_rrect(dst, scale, [237.0, 107.0, 60.0, 26.0], 13.0, zbg, 255);
        stroke_poly(dst, scale, &[(248.0, 117.0), (252.5, 112.5), (249.0, 112.5)], 1.5, zfg, 255);
        stroke_poly(dst, scale, &[(252.5, 112.5), (252.5, 116.0)], 1.5, zfg, 255);
        stroke_poly(dst, scale, &[(250.0, 121.0), (245.5, 125.5), (249.0, 125.5)], 1.5, zfg, 255);
        stroke_poly(dst, scale, &[(245.5, 125.5), (245.5, 122.0)], 1.5, zfg, 255);
        draw_text(dst, scale, &bold, 258.0, 120.0, "放大", 12.0, zfg, false);

        // 分隔线 + 角色名称 + 模式标签
        fill_rrect(dst, scale, [38.0, 444.0, 260.0, 1.0], 0.0, 0xf0dfc9, 255);
        draw_text_fit(dst, scale, &bold, 40.0, 466.0, 160.0, super::name(&self.character), 19.0, INK, false);

        fill_rrect(dst, scale, [206.0, 454.0, 92.0, 24.0], 12.0, 0xffe3c8, 255);
        let brown = 0x994c2c;
        stroke_poly(
            dst,
            scale,
            &[
                (217.0, 461.0),
                (219.0, 471.5),
                (221.5, 468.5),
                (224.0, 472.5),
                (226.0, 471.0),
                (223.5, 467.0),
                (227.5, 466.0),
                (217.0, 461.0),
            ],
            1.4,
            brown,
            255,
        );
        draw_text(
            dst,
            scale,
            &bold,
            233.0,
            466.0,
            if follow_cursor { "跟随光标" } else { "桌面宠物" },
            12.0,
            brown,
            false,
        );

        let (hint, hint_col) = match &badge {
            StatusBadge::HoverTryOn(_) => ("试穿预览中 · 点击卡片换上并保存", RED),
            StatusBadge::ActionSync(_) => ("与右侧动作卡片同步 · 点击舞台可互动", 0x3b7a61),
            StatusBadge::Orbiting(_) => ("按住拖拽 360° 查看侧面与背面服饰", 0x994c2c),
            StatusBadge::Feeding => ("正在享受小鱼干 · 不影响桌面宠物", 0x994c2c),
            StatusBadge::PlayingYarn => ("正在追毛线球 · 点击下方可收起", 0x994c2c),
            StatusBadge::Live => ("移入追光标 · 拖拽转身 · 点击互动", 0x8f7968),
        };
        draw_text_fit(dst, scale, &font, 40.0, 492.0, 258.0, hint, 11.5, hint_col, false);

        let dressable = !matches!(self.character.look, Look::Picture(_));
        let feed_active = self.follower.food().is_some()
            || self.follower.state.act == Act::Eat
            || self.flash_btn.is_some_and(|(b, _)| b == PreviewAction::Feed);
        let yarn_active = self.yarn.is_present() || self.flash_btn.is_some_and(|(b, _)| b == PreviewAction::Yarn);
        let reset_active = self.resetting || self.flash_btn.is_some_and(|(b, _)| b == PreviewAction::Reset);

        draw_quick_btn(
            dst,
            scale,
            &bold,
            [38.0, 510.0, 126.0, 38.0],
            QuickIcon::Feed,
            "喂食",
            feed_active,
            self.hover_btn == Some(PreviewAction::Feed),
            false,
        );
        draw_quick_btn(
            dst,
            scale,
            &bold,
            [172.0, 510.0, 126.0, 38.0],
            QuickIcon::Yarn,
            if self.yarn.is_present() { "收起毛线球" } else { "丢毛线球" },
            yarn_active,
            self.hover_btn == Some(PreviewAction::Yarn),
            false,
        );
        draw_quick_btn(
            dst,
            scale,
            &bold,
            [38.0, 556.0, 126.0, 38.0],
            QuickIcon::Random,
            "随机搭配",
            false,
            self.hover_random,
            !dressable,
        );
        draw_quick_btn(
            dst,
            scale,
            &bold,
            [172.0, 556.0, 126.0, 38.0],
            QuickIcon::Reset,
            "回到正面",
            reset_active,
            self.hover_btn == Some(PreviewAction::Reset),
            false,
        );

        // 命中区：只有非放大态才响应左侧面板控件
        if !self.zoomed {
            p.hit(24, 142, 288, 298, super::Action::Preview(PreviewAction::Stage));
            p.hit(236, 106, 62, 28, super::Action::Preview(PreviewAction::Zoom));
            p.hit(38, 510, 126, 38, super::Action::Preview(PreviewAction::Feed));
            p.hit(172, 510, 126, 38, super::Action::Preview(PreviewAction::Yarn));
            if dressable {
                p.hit(38, 556, 126, 38, super::Action::Random);
            }
            p.hit(172, 556, 126, 38, super::Action::Preview(PreviewAction::Reset));
        }
    }

    /// 放大预览弹层的静态外壳画到 `Canvas::base` 并注册顶层命中区。
    pub fn paint_zoom_overlay(&self, p: &mut Canvas) {
        if !self.zoomed {
            return;
        }
        let scale = p.scale();
        let font = p.font().clone();
        let bold = p.bold().clone();
        let dst = p.base_mut();

        // 遮罩设置窗口内容区（保留顶栏清晰可见）
        fill_rrect(dst, scale, [0.0, 69.0, 960.0, 571.0], 0.0, 0x261f1c, 92);

        // 柔和投影 + 边框 + 卡片底色
        let [cx, cy, cw, ch] = ZOOM_CARD_RECT;
        fill_rrect(dst, scale, [cx - 4.0, cy + 4.0, cw + 8.0, ch + 4.0], 26.0, 0x261f1c, 36);
        fill_rrect(dst, scale, [cx - 1.0, cy - 1.0, cw + 2.0, ch + 2.0], 25.0, 0xe2cebc, 255);
        draw_stage_backdrop(dst, scale, ZOOM_CARD_RECT, 24.0, 532.0);
        fill_rrect_tb(dst, scale, [cx, 532.0, cw, cy + ch - 532.0], 0.0, 24.0, 0xfff3df, 255);

        // 左上角状态胶囊
        let bx0 = cx + 18.0;
        let by0 = cy + 14.0;
        // 拖动期间预留最长角度文字的空间，倍率按钮与命中区域保持不动。
        let bw = if self.orbit_dragging { 310.0 } else { self.zoom_badge(dst, scale, &bold, bx0, by0) };

        // 倍率切换分段胶囊（1× / 1.5× / 2×）
        let sx = bx0 + bw + 10.0;
        fill_rrect(dst, scale, [sx, by0, 136.0, 30.0], 15.0, 0xead8c7, 255);
        fill_rrect(dst, scale, [sx + 1.0, by0 + 1.0, 134.0, 28.0], 14.0, 0xf7e6d4, 255);
        for (idx, lbl) in ["1×", "1.5×", "2×"].into_iter().enumerate() {
            let lx = sx + 3.0 + idx as f32 * 44.0;
            let on = self.zoom_index == idx as u8;
            if on {
                fill_rrect(dst, scale, [lx, by0 + 3.0, 42.0, 24.0], 12.0, WHITE, 255);
            } else if self.hover_btn == Some(PreviewAction::ZoomLevel(idx as u8)) {
                fill_rrect(dst, scale, [lx, by0 + 3.0, 42.0, 24.0], 12.0, 0xfffaf3, 180);
            }
            draw_text(dst, scale, &bold, lx + 21.0, by0 + 15.0, lbl, 12.0, if on { RED } else { MUTED }, true);
        }

        // 右上角「收起」按钮
        let close_x = cx + cw - 90.0;
        let close_hover = self.hover_btn == Some(PreviewAction::CloseZoom);
        fill_rrect(dst, scale, [close_x, by0, 72.0, 30.0], 15.0, if close_hover { RED } else { 0xe6d3c1 }, 255);
        fill_rrect(dst, scale, [close_x + 1.0, by0 + 1.0, 70.0, 28.0], 14.0, if close_hover { PALE } else { 0xfffaf3 }, 255);
        let ccol = if close_hover { RED } else { INK };
        stroke_poly(dst, scale, &[(close_x + 14.0, by0 + 11.0), (close_x + 21.0, by0 + 18.0)], 1.6, ccol, 255);
        stroke_poly(dst, scale, &[(close_x + 21.0, by0 + 11.0), (close_x + 14.0, by0 + 18.0)], 1.6, ccol, 255);
        draw_text(dst, scale, &bold, close_x + 29.0, by0 + 15.0, "收起", 13.0, ccol, false);

        // 底部分隔线 + 提示 + 单排 4 按钮
        fill_rrect(dst, scale, [cx + 24.0, 532.0, cw - 48.0, 1.0], 0.0, 0xf0dfc9, 255);
        draw_text_fit(
            dst,
            scale,
            &font,
            cx + cw * 0.5,
            550.0,
            cw - 48.0,
            "按住拖拽可 360° 查看侧面与背面穿搭细节 · 滚轮或上方切换倍率 · Esc 收起",
            12.0,
            0x8f7968,
            true,
        );

        let dressable = !matches!(self.character.look, Look::Picture(_));
        let feed_active = self.follower.food().is_some() || self.follower.state.act == Act::Eat;
        let yarn_active = self.yarn.is_present();
        let row_y = 568.0;
        let start_x = 186.0;
        draw_quick_btn(
            dst,
            scale,
            &bold,
            [start_x, row_y, 138.0, 40.0],
            QuickIcon::Feed,
            "喂食",
            feed_active,
            self.hover_btn == Some(PreviewAction::Feed),
            false,
        );
        draw_quick_btn(
            dst,
            scale,
            &bold,
            [start_x + 150.0, row_y, 138.0, 40.0],
            QuickIcon::Yarn,
            if yarn_active { "收起毛线球" } else { "丢毛线球" },
            yarn_active,
            self.hover_btn == Some(PreviewAction::Yarn),
            false,
        );
        draw_quick_btn(
            dst,
            scale,
            &bold,
            [start_x + 300.0, row_y, 138.0, 40.0],
            QuickIcon::Random,
            "随机搭配",
            false,
            self.hover_random,
            !dressable,
        );
        draw_quick_btn(
            dst,
            scale,
            &bold,
            [start_x + 450.0, row_y, 138.0, 40.0],
            QuickIcon::Reset,
            "回到正面",
            self.resetting,
            self.hover_btn == Some(PreviewAction::Reset),
            false,
        );

        // 顶层命中区：点遮罩空白关闭放大层；卡片内部点不穿透
        p.hit(0, 69, 960, 571, super::Action::Preview(PreviewAction::CloseZoom));
        p.hit(cx as i32, cy as i32, cw as i32, ch as i32, super::Action::Hold);
        p.hit(
            ZOOM_STAGE_RECT[0] as i32,
            ZOOM_STAGE_RECT[1] as i32,
            ZOOM_STAGE_RECT[2] as i32,
            ZOOM_STAGE_RECT[3] as i32,
            super::Action::Preview(PreviewAction::Stage),
        );
        for idx in 0..3u8 {
            let lx = (sx + 3.0 + idx as f32 * 44.0).round() as i32;
            p.hit(lx, (by0 + 2.0) as i32, 42, 26, super::Action::Preview(PreviewAction::ZoomLevel(idx)));
        }
        p.hit(close_x as i32, by0 as i32, 72, 30, super::Action::Preview(PreviewAction::CloseZoom));
        p.hit(start_x as i32, row_y as i32, 138, 40, super::Action::Preview(PreviewAction::Feed));
        p.hit((start_x + 150.0) as i32, row_y as i32, 138, 40, super::Action::Preview(PreviewAction::Yarn));
        if dressable {
            p.hit((start_x + 300.0) as i32, row_y as i32, 138, 40, super::Action::Random);
        }
        p.hit((start_x + 450.0) as i32, row_y as i32, 138, 40, super::Action::Preview(PreviewAction::Reset));
    }

    fn zoom_badge(&self, dst: &mut Pixmap, scale: f32, bold: &FontSet, x: f32, y: f32) -> f32 {
        let (dir, deg) = heading_label(self.follower.state.heading);
        let angle_off = wrap_angle(self.follower.state.heading - FRONT_HEADING).abs() > 0.35;
        let label = if self.orbit_dragging || angle_off {
            format!("放大预览 · {} · {dir} {deg}°", super::name(&self.character))
        } else {
            format!("放大预览 · {}", super::name(&self.character))
        };
        let w = (bold.measure_text_width(&label, 13.0).ceil() + 36.0).clamp(140.0, 310.0);
        fill_rrect(dst, scale, [x, y, w, 30.0], 15.0, 0xead8c7, 255);
        fill_rrect(dst, scale, [x + 1.0, y + 1.0, w - 2.0, 28.0], 14.0, 0xfffaf3, 255);
        fill_circle(dst, scale, x + 15.0, y + 15.0, 4.0, if self.orbit_dragging { RED } else { 0x488b70 }, 255);
        draw_text_fit(dst, scale, bold, x + 25.0, y + 15.0, w - 34.0, &label, 13.0, INK, false);
        w
    }

    pub fn orbiting(&self) -> bool {
        self.orbit_dragging
    }

    /// 把实时宠物、食物、毛线球与特效画进给定的局部舞台缓冲 `stage_buf`（相对于窗口 `(ox, oy)` 像素原点）。
    pub fn draw_live_into(
        &mut self,
        stage_buf: &mut Pixmap,
        ox: i32,
        oy: i32,
        scale: f32,
        gpu: &cat_render::Offscreen,
        wardrobe: &Wardrobe,
        bold: &FontSet,
    ) {
        let layout = self.layout();
        let stage = layout.stage;
        if self.orbit_dragging {
            let (x, y) = (ox as f32 / scale, oy as f32 / scale);
            if self.zoomed {
                self.zoom_badge(stage_buf, scale, bold, ZOOM_CARD_RECT[0] + 18.0 - x, ZOOM_CARD_RECT[1] + 14.0 - y);
            } else {
                draw_status_pill(stage_buf, scale, bold, 38.0 - x, 106.0 - y, 190.0, &self.status_badge());
            }
        }
        let pad = if self.zoomed { ZOOM_PAD } else { STAGE_PAD };

        // 非同步模式下首次穿扩展服装时，触发后台编译并用当前管线继续画出角色（绝不卡住或变空白）
        let eff = self.effective_outfit();
        if !gpu.renderer().sync_extras() && !gpu.renderer().extras_ready() {
            let needs_extras = cat_core::Slot::ALL
                .into_iter()
                .filter_map(|s| eff.get(s))
                .any(|w| wardrobe.get(&w.item).is_some_and(cat_core::Garment::uses_extras));
            if needs_extras {
                gpu.renderer().warm_extras();
                self.needs_extras_retry = true;
            }
        }

        let drawing = self.puppet.draw(&self.follower.state);
        // 用本帧实时 Drawing 做一次精确像素不越界校验（含披风、长尾、跳跃）
        let live_ext = drawing_extents(&drawing);
        let pet_scale = layout.pet_scale;
        let (mut px, mut py) = core_to_stage(self.follower.pos);
        let min_x = f64::from(stage[0] + pad + live_ext.left * pet_scale);
        let max_x = f64::from(stage[0] + stage[2] - pad - live_ext.right * pet_scale);
        if min_x <= max_x {
            px = px.clamp(min_x, max_x);
        } else {
            px = f64::from(stage[0] + stage[2] * 0.5);
        }
        let min_y = f64::from(stage[1] + pad + live_ext.top * pet_scale);
        let max_y = f64::from(stage[1] + stage[3] - pad - live_ext.bottom * pet_scale);
        if min_y <= max_y {
            py = py.clamp(min_y, max_y);
        } else {
            py = f64::from(stage[1] + stage[3] - pad - live_ext.bottom * pet_scale);
        }

        // 局部裁剪蒙版：严格限制在舞台矩形内
        let mut mask = Mask::new(stage_buf.width(), stage_buf.height());
        if let Some(m) = mask.as_mut() {
            let path = rounded_path([stage[0], stage[1], stage[2], stage[3]], 0.0, 0.0);
            let ts = Transform::from_row(scale, 0.0, 0.0, scale, -ox as f32, -oy as f32);
            m.fill_path(&path, FillRule::Winding, true, ts);
        }

        // 旋转中或放大且偏离正面时显示 360° 角度指示弧
        let angle_off = wrap_angle(self.follower.state.heading - FRONT_HEADING).abs() > 0.35;
        if self.orbit_dragging || (self.zoomed && angle_off) {
            let r_mul = if self.zoomed { (pet_scale / 1.15).clamp(1.0, 1.8) } else { 1.0 };
            let rx = (62.0 * r_mul).min((stage[2] * 0.42).max(20.0));
            let ry = 13.0 * r_mul;
            draw_orbit_arc_local(
                stage_buf,
                ox,
                oy,
                scale,
                px as f32,
                (py + 3.0) as f32,
                rx,
                ry,
                self.follower.state.heading,
                mask.as_ref(),
            );
        }

        let render_scale = pet_scale * scale;
        let paint_opt = PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };

        let draw_food_fn = |dst: &mut Pixmap| {
            if let Some(food) = self.follower.food() {
                let (fx, fy) = core_to_stage(food.pos);
                let eating = (self.follower.state.act == Act::Eat).then_some(self.follower.state.t);
                let img = render_food(food.age as f32, eating, RenderTarget::new(render_scale));
                if let Some(pm) = effects_rgba_to_pixmap(img) {
                    let dx = ((fx as f32 - 120.0 * pet_scale) * scale).round() as i32 - ox;
                    let dy = ((fy as f32 - 162.0 * pet_scale) * scale).round() as i32 - oy;
                    dst.draw_pixmap(dx, dy, pm.as_ref(), &paint_opt, Transform::identity(), mask.as_ref());
                }
            }
        };

        let draw_yarn_fn = |dst: &mut Pixmap| {
            if self.yarn.is_present() {
                let (yx, yy) = self.yarn.position();
                let yscale = self.yarn_scale() as f32 * scale;
                let img = self.yarn.render(yscale, YarnStyle::GOLD);
                if let Some(pm) = effects_rgba_to_pixmap(img) {
                    let half = (YARN_CANVAS_SIZE * yscale * 0.5).round() as i32;
                    let dx = (yx as f32 * scale).round() as i32 - half - ox;
                    let dy = (yy as f32 * scale).round() as i32 - half - oy;
                    dst.draw_pixmap(dx, dy, pm.as_ref(), &paint_opt, Transform::identity(), mask.as_ref());
                }
            }
        };

        let draw_pet_fn = |dst: &mut Pixmap| {
            if let Ok(skin) = gpu.load(&self.character) {
                if let Ok(rgba) = gpu.image(&drawing, &skin, render_scale) {
                    if let Some(pm) = super::paint::pixmap(rgba) {
                        let dx = ((px as f32 - 120.0 * pet_scale) * scale).round() as i32 - ox;
                        let dy = ((py as f32 - 162.0 * pet_scale) * scale).round() as i32 - oy;
                        dst.draw_pixmap(dx, dy, pm.as_ref(), &paint_opt, Transform::identity(), mask.as_ref());

                        let State { act, t, heading, loudness, .. } = self.follower.state;
                        let kind = match act {
                            Act::LeftPaw => EffectKind::LeftPaw,
                            Act::RightPaw => EffectKind::RightPaw,
                            Act::BothPaws => EffectKind::BothPaws,
                            Act::Meow => EffectKind::Meow,
                            Act::Purr => EffectKind::Purr,
                            Act::Fall => EffectKind::Fall,
                            _ => EffectKind::None,
                        };
                        if kind != EffectKind::None {
                            let anchors = match &drawing {
                                Drawing::Rig(r) => Anchors {
                                    head: Vec2::new(r.head.x, r.head.y),
                                    ear_top: Vec2::new(r.ear_top.x, r.ear_top.y),
                                    paw: Vec2::new(r.paw.x, r.paw.y),
                                },
                                Drawing::Picture(_) => Anchors {
                                    head: Vec2::new(120.0, 120.0),
                                    ear_top: Vec2::new(120.0, 150.0),
                                    paw: Vec2::new(120.0, 70.0),
                                },
                            };
                            let [r, g, b] = self.character.accent.map(|v| (255.0 * v).round() as u8);
                            let eff_in = EffectInput {
                                kind,
                                elapsed: t,
                                heading,
                                loudness,
                                anchors,
                                text: &self.character.word,
                                accent: Rgb::new(r, g, b),
                            };
                            let eff = render_effect(&eff_in, bold, RenderTarget::new(render_scale));
                            if let Some(epm) = effects_rgba_to_pixmap(eff) {
                                dst.draw_pixmap(dx, dy, epm.as_ref(), &paint_opt, Transform::identity(), mask.as_ref());
                            }
                        }
                    }
                }
            }
        };

        let food_behind = self.follower.food().is_some_and(|f| core_to_stage(f.pos).1 < py);
        let yarn_behind = self.yarn.is_present() && self.yarn.position().1 < py;
        if food_behind {
            draw_food_fn(stage_buf);
        }
        if yarn_behind {
            draw_yarn_fn(stage_buf);
        }
        draw_pet_fn(stage_buf);
        if !food_behind {
            draw_food_fn(stage_buf);
        }
        if !yarn_behind {
            draw_yarn_fn(stage_buf);
        }
    }
}

/// 用核心 `Drawing` 在纯 CPU 上精确测量任意角色+穿搭在 8 个朝向及跳跃最高点的可视包络（< 0.05 ms）。
pub fn measure_extents(c: &Character, outfit: &Outfit, wardrobe: &Wardrobe, outline_width: f32) -> Extents {
    let mut puppet = Puppet::with_wardrobe(c, wardrobe);
    puppet.wear(outfit, wardrobe);
    puppet.set_outline(outline_width, None);

    let mut left = 36.0f32;
    let mut right = 36.0f32;
    let mut top = 80.0f32;
    let mut bottom = 14.0f32;

    for i in 0..8 {
        let h = -PI + (i as f32 / 8.0) * (2.0 * PI);
        let st = State::still(Act::Idle, 0.6, h, 1.6);
        puppet.snap(&st);
        let e = drawing_extents(&puppet.draw(&st));
        left = left.max(e.left);
        right = right.max(e.right);
        top = top.max(e.top);
        bottom = bottom.max(e.bottom);
    }
    // 也测跑动和开心蹦跳最高点，确保奔跑甩尾/大披风和跳起都不裁切
    for h in [0.0f32, PI, -PI * 0.5] {
        let run = State::still(Act::Run, 0.35, h, 2.6);
        puppet.snap(&run);
        let e = drawing_extents(&puppet.draw(&run));
        left = left.max(e.left);
        right = right.max(e.right);
        top = top.max(e.top);
        bottom = bottom.max(e.bottom);
    }
    let mut jump_top = top;
    if let Some(hop_mv) = MoveLibrary::builtin().get("hop") {
        let hop = State::still_idle_move(hop_mv.clone(), hop_mv.preview_at(), -0.85);
        puppet.snap(&hop);
        let hop_e = drawing_extents(&puppet.draw(&hop));
        jump_top = top.max(hop_e.top);
        left = left.max(hop_e.left);
        right = right.max(hop_e.right);
        bottom = bottom.max(hop_e.bottom);
    }

    Extents { left, right, top, bottom, jump_top }
}

/// 从单帧 `Drawing` 算出相对脚底原点 `(120, 58)` 的可视包络（左、右、上、下，单位为画布点）。
pub fn drawing_extents(drawing: &Drawing) -> Extents {
    const OX: f32 = cat_core::ORIGIN.0;
    const OY: f32 = cat_core::ORIGIN.1;
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (OX, OX, OY, OY);
    let mut add = |x: f32, y: f32, rx: f32, ry: f32| {
        min_x = min_x.min(x - rx);
        max_x = max_x.max(x + rx);
        min_y = min_y.min(y - ry);
        max_y = max_y.max(y + ry);
    };
    match drawing {
        Drawing::Rig(f) => {
            // 描边 + 外圈白色贴纸光晕（与 `cat_render::clip::bounds` 保持一致，阴影半径收紧到可见范围）
            let outline = f.uniforms.p1[1] + 4.0;
            for p in &f.prims {
                let r = p.a[3].max(p.b[3]) + outline + p.up[3] * 0.25;
                add(p.a[0], p.a[1], r, r);
                add(p.b[0], p.b[1], r, r);
                let sr = p.a[3].max(p.b[3]) * 0.85 + 6.0;
                add(p.sh[0], p.sh[1], sr, sr / 2.1);
                add(p.sh[2], p.sh[3], sr, sr / 2.1);
            }
            for d in &f.uniforms.drapes {
                if d.top[3] <= 0.0 {
                    continue;
                }
                let aspect = d.fwd[3].max(0.5);
                let de = outline + 2.0;
                for (c, r) in [(d.top, d.top[3]), (d.bot, d.bot[3])] {
                    let rx = (r * aspect * d.fwd[0]).hypot(r * d.left[0]) + de;
                    let ry = (r * aspect * d.fwd[1]).hypot(r * d.left[1]) + de;
                    add(c[0], c[1], rx, ry);
                }
            }
        }
        Drawing::Picture(f) => {
            let (sin, cos) = f.rotation.sin_cos();
            let [w, h] = [f.side * f.scale[0], f.side * f.scale[1]];
            let [sl, sb, sw, sh] = f.shadow;
            add(sl + sw * 0.5, sb + sh * 0.5, sw * 0.5, sh * 0.5);
            for (x, y) in [(-0.5, -f.foot), (0.5, -f.foot), (-0.5, 1.0 - f.foot), (0.5, 1.0 - f.foot)] {
                let (x, y) = (x * w, y * h);
                add(f.at[0] + x * cos - y * sin, f.at[1] + x * sin + y * cos, 3.0, 3.0);
            }
        }
    }
    let left = (OX - min_x).max(16.0);
    let right = (max_x - OX).max(16.0);
    let top = (max_y - OY).max(40.0);
    let bottom = (OY - min_y).max(10.0);
    Extents { left, right, top, bottom, jump_top: top }
}

/// 在悬停试穿的服饰卡片上画出暖橙高亮边框与「试穿」角标。
pub fn draw_wardrobe_hover_badge(p: &mut Canvas, r: Rect) {
    let scale = p.scale();
    let bold = p.bold().clone();
    let dst = p.base_mut();
    let [x, y, w, h] = [r.x as f32, r.y as f32, r.w as f32, r.h as f32];
    stroke_rrect(dst, scale, [x - 1.5, y - 1.5, w + 3.0, h + 3.0], 13.5, 2.5, 0xe8764a, 255);
    fill_rrect(dst, scale, [x + w - 42.0, y + 6.0, 36.0, 20.0], 10.0, RED, 255);
    draw_text(dst, scale, &bold, x + w - 24.0, y + 16.0, "试穿", 11.0, WHITE, true);
}

fn stage_to_core(x: f64, y: f64) -> P2 {
    p2(x, -y)
}

fn core_to_stage(p: P2) -> (f64, f64) {
    (p.x, -p.y)
}

fn heading_label(heading: f32) -> (&'static str, i32) {
    let rel = wrap_angle(heading + std::f32::consts::FRAC_PI_2);
    let deg = (rel.to_degrees().round() as i32).rem_euclid(360);
    let dir = match deg {
        0..=35 | 325..=360 => "正面",
        36..=135 => "右侧面",
        136..=225 => "背面",
        _ => "左侧面",
    };
    (dir, deg)
}

#[derive(Clone, Copy)]
enum QuickIcon {
    Feed,
    Yarn,
    Random,
    Reset,
}

fn c32(hex: u32, a: u8) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, a)
}

fn solid(hex: u32, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c32(hex, a));
    p.anti_alias = true;
    p
}

fn rounded_path([l, t, w, h]: [f32; 4], top: f32, bottom: f32) -> Path {
    let (r, b, m) = (l + w, t + h, (w.min(h) / 2.0).max(0.0));
    let (u, d) = (top.min(m), bottom.min(m));
    let mut pb = PathBuilder::new();
    pb.move_to(l + u, t);
    pb.line_to(r - u, t);
    pb.quad_to(r, t, r, t + u);
    pb.line_to(r, b - d);
    pb.quad_to(r, b, r - d, b);
    pb.line_to(l + d, b);
    pb.quad_to(l, b, l, b - d);
    pb.line_to(l, t + u);
    pb.quad_to(l, t, l + u, t);
    pb.close();
    pb.finish().unwrap()
}

fn fill_rrect(dst: &mut Pixmap, scale: f32, rect: [f32; 4], r: f32, hex: u32, alpha: u8) {
    if rect[2] <= 0.0 || rect[3] <= 0.0 {
        return;
    }
    let path = rounded_path(rect, r, r);
    dst.fill_path(&path, &solid(hex, alpha), FillRule::Winding, Transform::from_scale(scale, scale), None);
}

fn fill_rrect_tb(dst: &mut Pixmap, scale: f32, rect: [f32; 4], top: f32, bot: f32, hex: u32, alpha: u8) {
    if rect[2] <= 0.0 || rect[3] <= 0.0 {
        return;
    }
    let path = rounded_path(rect, top, bot);
    dst.fill_path(&path, &solid(hex, alpha), FillRule::Winding, Transform::from_scale(scale, scale), None);
}

fn stroke_rrect(dst: &mut Pixmap, scale: f32, rect: [f32; 4], r: f32, width: f32, hex: u32, alpha: u8) {
    let path = rounded_path(rect, r, r);
    let st = Stroke { width, ..Default::default() };
    dst.stroke_path(&path, &solid(hex, alpha), &st, Transform::from_scale(scale, scale), None);
}

fn fill_circle(dst: &mut Pixmap, scale: f32, x: f32, y: f32, r: f32, hex: u32, alpha: u8) {
    if let Some(p) = PathBuilder::from_circle(x, y, r) {
        dst.fill_path(&p, &solid(hex, alpha), FillRule::Winding, Transform::from_scale(scale, scale), None);
    }
}

fn stroke_poly(dst: &mut Pixmap, scale: f32, pts: &[(f32, f32)], width: f32, hex: u32, alpha: u8) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        pb.line_to(x, y);
    }
    if let Some(path) = pb.finish() {
        let st = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        dst.stroke_path(&path, &solid(hex, alpha), &st, Transform::from_scale(scale, scale), None);
    }
}

fn fill_poly(dst: &mut Pixmap, scale: f32, pts: impl Iterator<Item = (f32, f32)>, hex: u32, alpha: u8) {
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in pts.enumerate() {
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        dst.fill_path(&path, &solid(hex, alpha), FillRule::Winding, Transform::from_scale(scale, scale), None);
    }
}

fn draw_text(
    dst: &mut Pixmap,
    scale: f32,
    font: &FontSet,
    x: f32,
    y: f32,
    text: &str,
    size: f32,
    hex: u32,
    centered: bool,
) {
    if let Some(t) = font.build_centered_text_path(text, size) {
        let cx = if centered { x } else { x + t.width / 2.0 };
        dst.fill_path(
            &t.path,
            &solid(hex, 255),
            FillRule::Winding,
            Transform::from_row(scale, 0.0, 0.0, -scale, cx * scale, y * scale),
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text_fit(
    dst: &mut Pixmap,
    scale: f32,
    font: &FontSet,
    x: f32,
    y: f32,
    max_w: f32,
    text: &str,
    size: f32,
    hex: u32,
    centered: bool,
) {
    let w = font.measure_text_width(text, size);
    let sz = if w > max_w && w > 0.1 { (size * max_w / w).max(9.5) } else { size };
    draw_text(dst, scale, font, x, y, text, sz, hex, centered);
}

fn draw_stage_backdrop(dst: &mut Pixmap, scale: f32, [x, y, w, h]: [f32; 4], radius: f32, split_y: f32) {
    fill_rrect(dst, scale, [x, y, w, h], radius, 0xffe9d7, 255);
    let Some(mut mask) = Mask::new(dst.width(), dst.height()) else { return };
    let clip_path = rounded_path([x, y, w, h], radius, radius);
    mask.fill_path(&clip_path, FillRule::Winding, true, Transform::from_scale(scale, scale));

    let sx = w / 288.0;
    for (cx, cy, r0) in [
        (x + 42.0 * sx, y + 72.0, 11.0),
        (x + 210.0 * sx, y + 60.0, 10.0),
        (x + 236.0 * sx, y + 114.0, 9.0),
    ] {
        for (a, b, r) in [(0.0, 0.0, r0), (13.0, -5.0, r0 * 1.18), (26.0, 1.0, r0 * 0.85)] {
            if let Some(p) = PathBuilder::from_circle(cx + a, cy + b, r) {
                dst.fill_path(
                    &p,
                    &solid(0xfff8ed, 255),
                    FillRule::Winding,
                    Transform::from_scale(scale, scale),
                    Some(&mask),
                );
            }
        }
        let pill = rounded_path([cx - 5.0, cy, 36.0, 10.0], 5.0, 5.0);
        dst.fill_path(
            &pill,
            &solid(0xfff8ed, 255),
            FillRule::Winding,
            Transform::from_scale(scale, scale),
            Some(&mask),
        );
    }

    for (px, py, r) in [
        (x + 52.0 * sx, y + 132.0, 7.0),
        (x + 228.0 * sx, y + 150.0, 6.0),
        (x + 104.0 * sx, y + 64.0, 5.0),
        (x + 178.0 * sx, y + 92.0, 6.5),
    ] {
        let mut pb = PathBuilder::new();
        for i in 0..8 {
            let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            let rr = if i % 2 == 0 { r } else { r * 0.3 };
            let (qx, qy) = (px + rr * c, py + rr * s);
            if i == 0 {
                pb.move_to(qx, qy);
            } else {
                pb.line_to(qx, qy);
            }
        }
        pb.close();
        if let Some(path) = pb.finish() {
            dst.fill_path(
                &path,
                &solid(0xe99452, 210),
                FillRule::Winding,
                Transform::from_scale(scale, scale),
                Some(&mask),
            );
        }
    }

    let x0 = x as i32;
    let x1 = (x + w) as i32;
    let back_top = split_y - 102.0;
    let front_top = split_y - 84.0;
    for (top, mid, flat, col) in [
        (back_top, x + w * 0.38, 760.0 * sx * sx, 0xfad5b7),
        (front_top, x + w * 0.58, 980.0 * sx * sx, 0xfff3df),
    ] {
        let mut pb = PathBuilder::new();
        for (i, xi) in (x0..=x1).step_by(2).enumerate() {
            let xf = xi as f32;
            let yf = top + (xf - mid) * (xf - mid) / flat;
            if i == 0 {
                pb.move_to(xf, yf);
            } else {
                pb.line_to(xf, yf);
            }
        }
        pb.line_to(x + w, y + h);
        pb.line_to(x, y + h);
        pb.close();
        if let Some(path) = pb.finish() {
            dst.fill_path(&path, &solid(col, 255), FillRule::Winding, Transform::from_scale(scale, scale), Some(&mask));
        }
    }

    for (dx, dy) in [
        (x + 22.0, split_y - 42.0),
        (x + w - 28.0, split_y - 48.0),
        (x + w - 18.0, split_y - 20.0),
        (x + 34.0, split_y - 14.0),
    ] {
        for (a, b) in [(0.0, 3.6), (0.0, -3.6), (-3.6, 0.0), (3.6, 0.0)] {
            if let Some(p) = PathBuilder::from_circle(dx + a, dy + b, 2.7) {
                dst.fill_path(
                    &p,
                    &solid(WHITE, 235),
                    FillRule::Winding,
                    Transform::from_scale(scale, scale),
                    Some(&mask),
                );
            }
        }
        if let Some(p) = PathBuilder::from_circle(dx, dy, 1.8) {
            dst.fill_path(
                &p,
                &solid(0xedac48, 255),
                FillRule::Winding,
                Transform::from_scale(scale, scale),
                Some(&mask),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_orbit_arc_local(
    dst: &mut Pixmap,
    ox: i32,
    oy: i32,
    scale: f32,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    heading: f32,
    mask: Option<&Mask>,
) {
    let ts = Transform::from_row(scale, 0.0, 0.0, scale, -ox as f32, -oy as f32);
    let mut pb = PathBuilder::new();
    let steps = 48;
    for i in 0..=steps {
        let a = -0.15 * PI + (i as f32 / steps as f32) * (1.30 * PI);
        let px = cx + rx * a.cos();
        let py = cy + ry * a.sin();
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    if let Some(path) = pb.finish() {
        let st = Stroke {
            width: 1.8,
            dash: StrokeDash::new(vec![4.0, 4.0], 0.0),
            line_cap: LineCap::Round,
            ..Default::default()
        };
        dst.stroke_path(&path, &solid(0xd96f3a, 185), &st, ts, mask);
    }
    let mx = cx + rx * heading.cos();
    let my = cy - ry * heading.sin();
    if let Some(p) = PathBuilder::from_circle(mx, my, 4.2) {
        dst.fill_path(&p, &solid(WHITE, 255), FillRule::Winding, ts, mask);
    }
    if let Some(p) = PathBuilder::from_circle(mx, my, 3.0) {
        dst.fill_path(&p, &solid(RED, 255), FillRule::Winding, ts, mask);
    }
}

fn draw_status_pill(dst: &mut Pixmap, scale: f32, bold: &FontSet, x: f32, y: f32, max_w: f32, badge: &StatusBadge) {
    let (bg, border, dot, fg, label): (u32, u32, u32, u32, String) = match badge {
        StatusBadge::Live => (0xfffaf3, 0xead8c7, 0x488b70, MUTED, "实时预览".into()),
        StatusBadge::HoverTryOn(name) => (PALE, RED, RED, RED, format!("试穿：{name}")),
        StatusBadge::ActionSync(name) => (0xeaf6f0, 0x7cb89e, 0x488b70, 0x2f6e56, format!("动作：{name}")),
        StatusBadge::Orbiting(label) => (0xfff4e6, 0xe0965d, 0xd96f3a, 0x994c2c, label.clone()),
        StatusBadge::Feeding => (0xfff4e6, 0xe0965d, 0xd96f3a, 0x994c2c, "喂食互动中".into()),
        StatusBadge::PlayingYarn => (0xfff4e6, 0xe0965d, 0xd96f3a, 0x994c2c, "追毛线球中".into()),
    };
    let text_w = bold.measure_text_width(&label, 12.0).ceil();
    let pw = (text_w + 34.0).clamp(84.0, max_w);
    fill_rrect(dst, scale, [x, y, pw, 28.0], 14.0, border, 255);
    fill_rrect(dst, scale, [x + 1.0, y + 1.0, pw - 2.0, 26.0], 13.0, bg, 255);
    fill_circle(dst, scale, x + 14.0, y + 14.0, 3.8, dot, 255);
    draw_text_fit(dst, scale, bold, x + 23.0, y + 14.0, pw - 31.0, &label, 12.0, fg, false);
}

#[allow(clippy::too_many_arguments)]
fn draw_quick_btn(
    dst: &mut Pixmap,
    scale: f32,
    bold: &FontSet,
    [x, y, w, h]: [f32; 4],
    kind: QuickIcon,
    label: &str,
    active: bool,
    hovered: bool,
    disabled: bool,
) {
    let (border, bg, fg, icon_col) = if disabled {
        (0xeee3d7, 0xf9f1e6, 0xb6aca5, 0xb6aca5)
    } else if active {
        (RED, PALE, RED, RED)
    } else if hovered {
        (0xe3a88e, WHITE, RED, RED)
    } else {
        (0xe8d7c6, 0xfffaf3, INK, 0x994c2c)
    };
    let bw = if active { 1.5 } else { 1.0 };
    fill_rrect(dst, scale, [x, y, w, h], 11.0, border, 255);
    fill_rrect(dst, scale, [x + bw, y + bw, w - bw * 2.0, h - bw * 2.0], 11.0 - bw, bg, 255);

    let max_text = (w - 34.0).max(20.0);
    let raw_w = bold.measure_text_width(label, 13.0);
    let sz = if raw_w > max_text && raw_w > 0.1 { (13.0 * max_text / raw_w).max(10.0) } else { 13.0 };
    let text_w = bold.measure_text_width(label, sz);
    let icon_w = 15.0;
    let gap = 6.0;
    let total_w = icon_w + gap + text_w;
    let start_x = x + (w - total_w) * 0.5;
    let icx = start_x + icon_w * 0.5;
    let icy = y + h * 0.5;

    match kind {
        QuickIcon::Feed => {
            fill_poly(
                dst,
                scale,
                [(icx - 5.0, icy), (icx - 8.0, icy - 3.6), (icx - 8.0, icy + 3.6)].into_iter(),
                icon_col,
                255,
            );
            if let Some(rect) = SkRect::from_xywh(icx - 5.2, icy - 4.0, 11.6, 8.0) {
                if let Some(oval) = PathBuilder::from_oval(rect) {
                    dst.fill_path(&oval, &solid(icon_col, 255), FillRule::Winding, Transform::from_scale(scale, scale), None);
                }
            }
            fill_circle(dst, scale, icx + 3.2, icy - 0.8, 1.1, bg, 255);
        }
        QuickIcon::Yarn => {
            if let Some(c) = PathBuilder::from_circle(icx, icy, 5.8) {
                dst.stroke_path(
                    &c,
                    &solid(icon_col, 255),
                    &Stroke { width: 1.5, ..Default::default() },
                    Transform::from_scale(scale, scale),
                    None,
                );
            }
            stroke_poly(
                dst,
                scale,
                &[(icx - 4.5, icy - 2.2), (icx + 0.5, icy - 0.5), (icx + 4.8, icy - 2.4)],
                1.3,
                icon_col,
                255,
            );
            stroke_poly(
                dst,
                scale,
                &[(icx - 4.2, icy + 2.4), (icx + 0.5, icy + 1.0), (icx + 4.5, icy + 3.0)],
                1.3,
                icon_col,
                255,
            );
            stroke_poly(dst, scale, &[(icx + 4.8, icy + 3.6), (icx + 7.4, icy + 5.2)], 1.3, icon_col, 255);
        }
        QuickIcon::Random => {
            let star = (0..8).map(|i| {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                let r = if i % 2 == 0 { 6.2 } else { 2.1 };
                (icx - 1.0 + r * c, icy + r * s)
            });
            fill_poly(dst, scale, star, icon_col, 255);
            fill_circle(dst, scale, icx + 5.2, icy - 4.2, 1.5, icon_col, 255);
        }
        QuickIcon::Reset => {
            let mut pts = Vec::new();
            for i in 0..=14 {
                let a = -0.35 * PI + (i as f32 / 14.0) * (1.45 * PI);
                pts.push((icx + 5.2 * a.cos(), icy + 5.2 * a.sin()));
            }
            stroke_poly(dst, scale, &pts, 1.6, icon_col, 255);
            stroke_poly(
                dst,
                scale,
                &[(icx + 1.5, icy - 6.6), (icx + 5.2, icy - 4.8), (icx + 3.4, icy - 1.2)],
                1.6,
                icon_col,
                255,
            );
        }
    }

    draw_text(dst, scale, bold, start_x + icon_w + gap, y + h * 0.5, label, sz, fg, false);
}

fn effects_rgba_to_pixmap(img: cat_effects::RgbaImage) -> Option<Pixmap> {
    let size = IntSize::from_wh(img.width, img.height)?;
    Pixmap::from_vec(img.data, size)
}
