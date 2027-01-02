//! macOS 道具悬浮窗：喂食小鱼干（`Fish`）与可丢可追的毛线球（`Ball`），严格排在宠物下方且点击穿透。
use super::bitmap;
use super::desktop;
use super::overlay::SpritePanel;
use super::Result;
use crate::redraw::{yarn_look, LastDrawn};
use crate::scene::{FoodCache, Scene};
use cat_core::{math::P2, Act};
use cat_effects::{WorkArea, Yarn, YarnInput};
use objc2_app_kit::NSStatusWindowLevel;
use objc2_foundation::MainThreadMarker;

pub struct Fish {
    panel: Option<SpritePanel>,
    cache: FoodCache,
}

impl Fish {
    pub fn new() -> Self {
        Self { panel: None, cache: FoodCache::default() }
    }

    pub fn window_number(&self) -> Option<isize> {
        self.panel.as_ref().filter(|p| p.is_visible()).map(SpritePanel::window_number)
    }

    pub fn hide(&mut self) {
        if let Some(panel) = &self.panel {
            panel.hide();
        }
        self.cache = FoodCache::default();
    }

    pub fn show(&mut self, mtm: MainThreadMarker, scene: &Scene, below_window: isize) -> Result<()> {
        let Some(food) = scene.cat.food() else {
            if self.panel.as_ref().is_some_and(SpritePanel::is_visible) {
                self.hide();
            }
            return Ok(());
        };
        let backing = desktop::scale_at(mtm, food.pos);
        let cat_scale = scene.cat.scale();
        let px_scale = backing * cat_scale;
        let state = &scene.cat.state;
        let eating = (state.act == Act::Eat).then_some(state.t);
        let key_pos = ((food.pos.x * backing).round() as i32, (food.pos.y * backing).round() as i32);
        if !self.cache.needs_draw(key_pos, px_scale, food.age, eating.is_some()) {
            return Ok(());
        }

        let image = cat_effects::render_food(food.age as f32, eating, cat_effects::RenderTarget::new(px_scale as f32));
        let Some(cg) = bitmap::rgba_to_cgimage(&image.data, image.width, image.height) else {
            return Ok(());
        };
        let w_pt = f64::from(image.width) / backing;
        let h_pt = f64::from(image.height) / backing;
        let origin = cat_effects::ORIGIN;
        let snap = |v: f64| (v * backing).round() / backing;
        // `ORIGIN.1` 是食物锚点距图片底部的逻辑距离，在 Cocoa（Y 向上）下直接相减即窗口底边。
        let origin_x = snap(food.pos.x - f64::from(origin.0) * cat_scale);
        let origin_y = snap(food.pos.y - f64::from(origin.1) * cat_scale);

        let panel = self.panel.get_or_insert_with(|| SpritePanel::new(mtm, true, NSStatusWindowLevel));
        panel.set_image(&cg, backing);
        panel.place((origin_x, origin_y), (w_pt, h_pt));
        panel.show_below(below_window);
        Ok(())
    }
}

pub struct Ball {
    pub yarn: Yarn,
    /// 球所在屏幕的可用范围（Y 向下逻辑点，与 `Scene::see_ball` 一致）。
    pub area: WorkArea,
    panel: SpritePanel,
    drawn: LastDrawn<(i32, i32, u32, u64)>,
}

impl Ball {
    pub fn new(mtm: MainThreadMarker) -> Self {
        Self {
            yarn: Yarn::new(),
            area: WorkArea::new(0.0, 0.0, 0.0, 0.0),
            panel: SpritePanel::new(mtm, true, NSStatusWindowLevel),
            drawn: LastDrawn::new(),
        }
    }

    pub fn window_number(&self) -> Option<isize> {
        self.yarn.is_present().then(|| self.panel.window_number())
    }

    pub fn hide(&mut self) {
        self.yarn.remove();
        self.drawn.forget();
        self.panel.hide();
    }

    /// 以随机初速度从 Cocoa 全局点 `start` 扔出毛线球。
    pub fn toss(&mut self, start: P2, seed: u64) {
        let (x, y) = desktop::cocoa_to_ydown(start);
        self.yarn.toss_seeded(x, y, 1.0, seed);
    }

    pub fn position_cocoa(&self) -> P2 {
        let (x, y) = self.yarn.position();
        desktop::ydown_to_cocoa(x, y)
    }

    pub fn step(
        &mut self,
        mtm: MainThreadMarker,
        cursor: P2,
        held: bool,
        just_pressed: bool,
        dt: f64,
        below_window: isize,
    ) -> Result<()> {
        if !self.yarn.is_present() {
            return Ok(());
        }
        let center_cocoa = if self.yarn.is_grabbed() { cursor } else { self.position_cocoa() };
        let Some(monitor) = desktop::monitor_at(mtm, center_cocoa) else {
            return Ok(());
        };
        let backing = monitor.backing.max(1.0);
        let work_area = desktop::visible_to_work_area(monitor.visible);
        self.area = work_area;
        let (cx, cy) = desktop::cocoa_to_ydown(cursor);
        self.yarn.step(&YarnInput {
            cursor_x: cx,
            cursor_y: cy,
            held,
            just_pressed,
            dt,
            scale: 1.0,
            work_area,
        });

        let look = yarn_look(&self.yarn, backing);
        if !self.drawn.changed(look) {
            return Ok(());
        }
        let image = self.yarn.render(backing as f32, Default::default());
        let Some(cg) = bitmap::rgba_to_cgimage(&image.data, image.width, image.height) else {
            return Ok(());
        };
        let w_pt = f64::from(image.width) / backing;
        let h_pt = f64::from(image.height) / backing;
        let pos = self.position_cocoa();
        let snap = |v: f64| (v * backing).round() / backing;
        let origin_x = snap(pos.x - w_pt * 0.5);
        let origin_y = snap(pos.y - h_pt * 0.5);

        self.panel.set_image(&cg, backing);
        self.panel.place((origin_x, origin_y), (w_pt, h_pt));
        self.panel.show_below(below_window);
        Ok(())
    }
}
