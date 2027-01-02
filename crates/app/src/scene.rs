//! 角色动作、声音事件及特效使用同一帧状态。
use crate::options::Options;
use cat_audio::SoundBank;
use cat_core::{
    math::{p2, P2},
    Act, Ball, Character, Drawing, Follower, MouseSample, Outfit, Plaything, Puppet, Screen, State, Toy, Wardrobe,
};
use cat_effects::{Anchors, EffectInput, EffectKind, KeyboardInput, ToyInput, ToyKind, Vec2, WorkArea, Yarn};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

const FADE_OUT: f64 = 0.14;
const FADE_IN: f64 = 0.16;

fn next_skin_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

struct Transition {
    phase: FadePhase,
    progress: f64,
}

enum FadePhase {
    Out {
        catalog: Arc<cat_update::content::Catalog>,
        character: Character,
        outfit: Outfit,
        coat: Vec<(String, [f32; 3])>,
        outline_width: f32,
        outline_color: Option<[f32; 3]>,
    },
    In,
}

/// 用户的当前存档是否引用了内置列表里没有的角色、服装、玩具或脚印地面。
/// 只用内置内容时返回 `false`，启动首帧不等待后台内容包加载。
pub fn needs_content_pack(settings: &cat_settings::Settings, builtins: &[Character]) -> bool {
    let Some(ch) = builtins.iter().find(|c| c.id == settings.selected) else {
        return true;
    };
    if matches!(settings.toy, cat_settings::Plaything::Custom(_))
        || matches!(settings.track, cat_settings::Track::Custom(_))
    {
        return true;
    }
    let outfit = crate::studio::outfit_raw(settings, ch);
    let wardrobe = Wardrobe::builtin();
    cat_core::Slot::ALL.into_iter().any(|slot| {
        outfit.get(slot).is_some_and(|worn| wardrobe.get(&worn.item).is_none_or(|g| g.slot != slot))
    })
}

/// 静止的小鱼干只提交一次。进食、出现和消失期间逐帧画。
#[derive(Default)]
pub struct FoodCache {
    still: Option<((i32, i32), f64)>,
}

impl FoodCache {
    pub fn needs_draw(&mut self, at: (i32, i32), scale: f64, age: f64, eating: bool) -> bool {
        let next = (!eating && (0.24..=59.75).contains(&age)).then_some((at, scale));
        let changed = next.is_none() || self.still != next;
        self.still = next;
        changed
    }
}

pub struct Scene {
    pub character: Character,
    catalog: Option<Arc<cat_update::content::Catalog>>,
    pub cat: Follower,
    pub(crate) body: Puppet,
    pub alpha: u8,
    base_alpha: u8,
    dpi: f64,
    pub(crate) skin_id: u64,
    transition: Option<Transition>,
}

impl Scene {
    pub fn new(character: &Character, seed: u64, settings: &cat_settings::Settings) -> Self {
        Self::with_catalog(character, None, seed, settings)
    }

    pub fn with_catalog(
        character: &Character,
        catalog: Option<Arc<cat_update::content::Catalog>>,
        seed: u64,
        settings: &cat_settings::Settings,
    ) -> Self {
        let mut cat = Follower::new(character.anchor, seed);
        cat.set_moves(catalog.as_deref().map_or_else(|| cat_core::MoveLibrary::builtin().clone(), |c| c.moves.clone()));
        cat.set_toys(catalog.as_deref().map_or_else(|| cat_core::ToyLibrary::builtin().clone(), |c| c.toys.clone()));
        Self::configure(&mut cat, settings);
        Self::from_state(character.clone(), catalog, cat, 1., settings)
    }

    fn from_state(
        character: Character,
        catalog: Option<Arc<cat_update::content::Catalog>>,
        cat: Follower,
        dpi: f64,
        settings: &cat_settings::Settings,
    ) -> Self {
        let wardrobe = match &catalog {
            Some(c) => &c.wardrobe,
            None => Wardrobe::builtin(),
        };
        let mut body = Puppet::with_wardrobe(&character, wardrobe);
        if settings.outfits.contains_key(&character.id) {
            body.wear(&crate::studio::outfit_with(settings, &character, wardrobe), wardrobe);
        }
        body.set_coat(settings.coat_colors(&character.id));
        body.set_outline(settings.outline_width as f32, settings.outline_rgb());
        body.snap(&cat.state);
        let base_alpha = (settings.opacity * 255.).round() as u8;
        Self {
            character,
            catalog,
            cat,
            body,
            alpha: base_alpha,
            base_alpha,
            dpi,
            skin_id: next_skin_id(),
            transition: None,
        }
    }

    /// 在窗口首次显示之前直接应用后台加载好的内容包，避免先闪出内置黑猫再淡入。
    pub fn apply_initial_catalog(
        &mut self,
        catalog: Arc<cat_update::content::Catalog>,
        settings: &cat_settings::Settings,
    ) {
        let next = catalog.selected(&settings.selected).clone();
        let outfit = crate::studio::outfit_with(settings, &next, &catalog.wardrobe);
        self.character = next;
        self.cat.set_moves(catalog.moves.clone());
        self.cat.set_toys(catalog.toys.clone());
        self.catalog = Some(catalog);
        self.cat.anchor = self.character.anchor;
        self.skin_id = next_skin_id();
        self.transition = None;
        let wardrobe = match &self.catalog {
            Some(c) => &c.wardrobe,
            None => Wardrobe::builtin(),
        };
        let mut body = Puppet::with_wardrobe(&self.character, wardrobe);
        if settings.outfits.contains_key(&self.character.id) {
            body.wear(&outfit, wardrobe);
        }
        body.set_coat(settings.coat_colors(&self.character.id));
        body.set_outline(settings.outline_width as f32, settings.outline_rgb());
        body.snap(&self.cat.state);
        self.body = body;
        self.base_alpha = (settings.opacity * 255.).round() as u8;
        self.sync_alpha();
    }

    /// 按当前目录解析出实际应显示的角色（找不到时回退到第一个内置角色）。
    /// 若与当前正在显示的角色相同，仅原地 `apply` 而不重建场景，防止扩展角色缺失时每次改设置都跳位或重置动作。
    /// 返回 `true` 表示确实切换到了另一个角色。
    pub fn sync_settings(
        &mut self,
        chars: &[Character],
        catalog: Option<Arc<cat_update::content::Catalog>>,
        seed: u64,
        settings: &cat_settings::Settings,
        clothes: bool,
    ) -> bool {
        let resolved = chars.iter().find(|c| c.id == settings.selected).unwrap_or(&chars[0]);
        if self.character.id != resolved.id {
            *self = Scene::with_catalog(resolved, catalog, seed, settings);
            true
        } else {
            self.apply(settings, clothes);
            false
        }
    }

    /// 在帧边界切换完整目录，保留跟随、拖动、动作进度及缩放。
    /// 当前角色外观发生变化时，经短暂淡出淡入再替换外形并保留姿势连续性，不跳回目标姿势。
    pub fn reload(&mut self, catalog: Arc<cat_update::content::Catalog>, settings: &cat_settings::Settings) {
        self.cat.set_moves(catalog.moves.clone());
        self.cat.set_toys(catalog.toys.clone());
        let next = catalog.selected(&settings.selected);
        let next_outfit = crate::studio::outfit_with(settings, next, &catalog.wardrobe);
        if !matches!(self.transition, Some(Transition { phase: FadePhase::Out { .. }, .. }))
            && next.look == self.character.look
        {
            self.character = next.clone();
            self.catalog = Some(catalog);
            self.cat.anchor = self.character.anchor;
            let wardrobe = match &self.catalog {
                Some(c) => &c.wardrobe,
                None => Wardrobe::builtin(),
            };
            self.body.wear(&next_outfit, wardrobe);
            self.body.set_coat(settings.coat_colors(&self.character.id));
            return;
        }
        let start_progress = match &self.transition {
            Some(Transition { phase: FadePhase::Out { .. }, progress }) => *progress,
            Some(Transition { phase: FadePhase::In, progress }) => (1.0 - *progress).clamp(0.0, 1.0),
            None => 0.0,
        };
        let coat = settings.coat_colors(&next.id).into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        self.transition = Some(Transition {
            phase: FadePhase::Out {
                character: next.clone(),
                catalog,
                outfit: next_outfit,
                coat,
                outline_width: settings.outline_width as f32,
                outline_color: settings.outline_rgb(),
            },
            progress: start_progress,
        });
        self.sync_alpha();
    }

    fn sync_alpha(&mut self) {
        let factor = match &self.transition {
            None => 1.0,
            Some(Transition { phase: FadePhase::Out { .. }, progress }) => (1.0 - *progress).clamp(0.0, 1.0),
            Some(Transition { phase: FadePhase::In, progress }) => progress.clamp(0.0, 1.0),
        };
        self.alpha = (f64::from(self.base_alpha) * factor).round() as u8;
    }

    fn advance_transition(&mut self, dt: f64) {
        let Some(mut tr) = self.transition.take() else { return };
        match tr.phase {
            FadePhase::Out { catalog, character, outfit, coat, outline_width, outline_color } => {
                tr.progress += dt / FADE_OUT;
                if tr.progress >= 1.0 {
                    self.character = character;
                    self.catalog = Some(catalog);
                    self.cat.anchor = self.character.anchor;
                    self.skin_id = next_skin_id();
                    let wardrobe = match &self.catalog {
                        Some(c) => &c.wardrobe,
                        None => Wardrobe::builtin(),
                    };
                    self.body.replace_look(
                        &self.character,
                        wardrobe,
                        outline_width,
                        outline_color,
                        &outfit,
                        &self.cat.state,
                    );
                    self.body.set_coat(coat.iter().map(|(k, v)| (k.as_str(), *v)));
                    self.transition = Some(Transition { phase: FadePhase::In, progress: 0.0 });
                } else {
                    self.transition = Some(Transition {
                        phase: FadePhase::Out { catalog, character, outfit, coat, outline_width, outline_color },
                        progress: tr.progress,
                    });
                }
            }
            FadePhase::In => {
                tr.progress += dt / FADE_IN;
                if tr.progress < 1.0 {
                    self.transition = Some(tr);
                }
            }
        }
        self.sync_alpha();
    }

    fn configure(cat: &mut Follower, settings: &cat_settings::Settings) {
        cat.size = settings.size / 100.;
        cat.allow_sleep = settings.naps;
        cat.keyboard_interact = settings.keyboard_interact;
        use cat_settings::Plaything as Setting;
        cat.toy = match &settings.toy {
            Setting::None => Plaything::None,
            Setting::Any => Plaything::Any,
            Setting::Yarn => Plaything::Yarn,
            Setting::Mouse => Plaything::Mouse,
            Setting::Feather => Plaything::Feather,
            Setting::Fish => Plaything::Fish,
            Setting::Custom(id) => Plaything::Custom(id.clone()),
        };
        cat.sleep_wait = settings.sleep_wait;
        cat.fall_wait = settings.fall_wait;
        cat.chase_limit = settings.chase_limit;
        cat.bat_cursor = settings.bat_cursor;
        cat.idle_moves = settings.idle_moves;
        cat.enabled_idle_moves =
            cat_core::IdleMoveSet::from_disabled(settings.disabled_idle_moves.iter().map(String::as_str));
    }
    pub fn apply(&mut self, settings: &cat_settings::Settings, clothes: bool) {
        Self::configure(&mut self.cat, settings);
        self.base_alpha = (settings.opacity * 255.).round() as u8;
        self.sync_alpha();
        self.body.set_coat(settings.coat_colors(&self.character.id));
        self.body.set_outline(settings.outline_width as f32, settings.outline_rgb());
        if clothes {
            let wardrobe = match &self.catalog {
                Some(c) => &c.wardrobe,
                None => Wardrobe::builtin(),
            };
            let outfit = crate::studio::outfit_with(settings, &self.character, wardrobe);
            self.body.wear(&outfit, wardrobe);
        }
        if let Some(Transition {
            phase: FadePhase::Out { catalog, character, outfit, coat, outline_width, outline_color, .. },
            ..
        }) = &mut self.transition
        {
            *outline_width = settings.outline_width as f32;
            *outline_color = settings.outline_rgb();
            *coat = settings.coat_colors(&character.id).into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            if clothes {
                *outfit = crate::studio::outfit_with(settings, character, &catalog.wardrobe);
            }
        }
    }
    pub fn dress(&mut self, settings: &mut cat_settings::Settings, seed: Option<u64>) {
        if matches!(self.body, Puppet::Picture(..)) {
            return;
        }
        let wardrobe = match &self.catalog {
            Some(c) => &c.wardrobe,
            None => Wardrobe::builtin(),
        };
        let id = &self.character.id;
        if let Some(seed) = seed {
            let mut outfit = Outfit::random(wardrobe, seed);
            if settings.outfits.get(id) == Some(&outfit.to_json()) {
                outfit = Outfit::random(wardrobe, seed.wrapping_add(1));
            }
            settings.outfits.insert(id.clone(), outfit.to_json());
            self.body.wear(&outfit, wardrobe);
        } else {
            settings.outfits.remove(id);
            self.body.wear(&self.character.outfit, wardrobe);
        }
    }

    pub fn offer(&mut self, at: P2, area: cat_core::Screen) {
        let k = self.cat.scale();
        let direction = if at.x > (area.min.x + area.max.x) * 0.5 { -1. } else { 1. };
        let distance = if self.cat.home().is_some() { 150. } else { 30. };
        let clamp = |x: f64, lo: f64, hi: f64| if lo <= hi { x.clamp(lo, hi) } else { (lo + hi) * 0.5 };
        self.cat.feed(p2(
            clamp(at.x + direction * distance * k, area.min.x + 60. * k, area.max.x - 60. * k),
            clamp(at.y, area.min.y + 20. * k, area.max.y - 110. * k),
        ));
    }

    pub fn saved_feet(settings: &cat_settings::Settings) -> Option<P2> {
        let [x, y] = settings.pet_position?;
        let dpi = settings.pet_dpi;
        (dpi > 0.).then(|| p2(x * dpi, -y * dpi))
    }

    pub fn save_home(&self, settings: &mut cat_settings::Settings) {
        if let Some(p) = self.cat.home() {
            settings.pet_position = Some([p.x, p.y]);
            settings.pet_dpi = self.dpi;
        }
    }

    pub fn physical(&self, p: P2) -> P2 {
        p2(p.x * self.dpi, -p.y * self.dpi)
    }

    pub fn logical(&self, x: i32, y: i32) -> P2 {
        p2(f64::from(x) / self.dpi, -f64::from(y) / self.dpi)
    }

    /// 告诉角色毛线球在哪里。够不到时 `area` 为 `None`。
    pub fn see_ball(&mut self, yarn: &Yarn, area: Option<WorkArea>) {
        let logical = |(x, y): (f64, f64)| p2(x / self.dpi, -y / self.dpi);
        self.cat.ball = yarn.is_present().then(|| Ball {
            pos: logical(yarn.position()),
            vel: logical(yarn.velocity()),
            grabbed: yarn.is_grabbed(),
            area: area.map(|a| Screen { min: logical((a.left, a.bottom)), max: logical((a.right, a.top)) }),
        });
    }

    /// 这一帧角色拨到了球：球应有的速度，物理像素，y 向下。
    pub fn ball_hit(&self) -> Option<(f64, f64)> {
        self.cat.ball_hit.map(|v| (v.x * self.dpi, -v.y * self.dpi))
    }

    pub fn wear(&mut self, outfit: &Outfit) -> Vec<String> {
        let wardrobe = match &self.catalog {
            Some(c) => &c.wardrobe,
            None => Wardrobe::builtin(),
        };
        self.body.wear(outfit, wardrobe)
    }

    /// Windows 桌面使用物理像素，跟随、拖动与摇晃阈值使用逻辑坐标。
    pub fn cursor(&mut self, x: i32, y: i32, dpi: f64) -> P2 {
        if dpi != self.dpi {
            self.cat.rescale_desktop(self.dpi / dpi);
            self.dpi = dpi;
        }
        self.logical(x, y)
    }
    pub fn feet(&self) -> P2 {
        self.physical(self.cat.pos)
    }
    pub fn scale(&self) -> f64 {
        self.cat.scale() * self.dpi
    }

    pub fn keyboard(&self) -> Option<KeyboardInput> {
        let state = &self.cat.state;
        if state.key_show <= cat_effects::KEYBOARD_SHOW_EPSILON {
            return None;
        }
        let [r, g, b] = self.character.accent.map(|v| (255. * v).round() as u8);
        Some(KeyboardInput {
            heading: state.heading,
            show: state.key_show,
            left_press: state.key_left_press,
            right_press: state.key_right_press,
            zones: state.key_zones,
            accent: cat_effects::Rgb::new(r, g, b),
        })
    }

    pub fn toy(&self) -> Option<ToyInput> {
        let state = &self.cat.state;
        if state.toy_show <= cat_effects::TOY_SHOW_EPSILON {
            return None;
        }
        let spot = state.toy_spot();
        Some(ToyInput {
            toy: match state.toy {
                Toy::Yarn => ToyKind::Yarn,
                Toy::Mouse => ToyKind::Mouse,
                Toy::Fish => ToyKind::Fish,
                Toy::Feather => ToyKind::Feather,
            },
            spec: Some(state.toy_spec.clone()),
            pos: [spot.p.x, spot.p.y, spot.p.z],
            turn: spot.turn,
            back: spot.back,
            elapsed: state.toy_time,
            heading: state.heading,
            show: state.toy_show,
            ..Default::default()
        })
    }

    pub fn step(&mut self, dt: f64, m: &MouseSample, options: Options) -> Option<String> {
        let old = self.cat.pos;
        self.cat.step(dt, m, &mut self.body);
        // 醒来后由核心限速，普通跟随才把 11/22 换算成用户设置的速率。
        if self.cat.home().is_none() && !self.cat.catching_up() {
            let (base, rate) = if m.left { (22., options.follow_dragging) } else { (11., options.follow) };
            let ratio = (-rate * dt).exp_m1() / (-base * dt).exp_m1();
            self.cat.pos.x = old.x + (self.cat.pos.x - old.x) * ratio;
            self.cat.pos.y = old.y + (self.cat.pos.y - old.y) * ratio;
        }
        self.advance_transition(dt);
        let sound = match self.cat.cue? {
            Act::LeftPaw | Act::BothPaws => cat_audio::CLICK.to_owned(),
            Act::RightPaw => cat_audio::RIGHT_CLICK.to_owned(),
            Act::Roll => cat_audio::SCROLL.to_owned(),
            Act::Fall => cat_audio::FALL.to_owned(),
            Act::Purr => self.character.purr.clone()?,
            Act::Meow => self.character.voice.clone()?,
            _ => return None,
        };
        Some(sound)
    }
    pub fn draw(&self) -> Drawing {
        self.body.draw(&self.cat.state)
    }
    pub fn effect(&self, drawing: &Drawing) -> EffectInput<'_> {
        let State { act, t, heading, loudness, .. } = self.cat.state;
        let kind = match act {
            Act::LeftPaw => EffectKind::LeftPaw,
            Act::RightPaw => EffectKind::RightPaw,
            Act::BothPaws => EffectKind::BothPaws,
            Act::Sleep => EffectKind::Sleep,
            Act::Meow => EffectKind::Meow,
            Act::Purr => EffectKind::Purr,
            Act::Fall => EffectKind::Fall,
            _ => EffectKind::None,
        };
        let anchors = match drawing {
            Drawing::Rig(r) => Anchors {
                head: Vec2::new(r.head.x, r.head.y),
                ear_top: Vec2::new(r.ear_top.x, r.ear_top.y),
                paw: Vec2::new(r.paw.x, r.paw.y),
            },
            Drawing::Picture(p) => {
                let point = |height: f32| {
                    let y = p.side * p.scale[1] * (height - p.foot);
                    Vec2::new(p.at[0] - p.rotation.sin() * y, p.at[1] + p.rotation.cos() * y)
                };
                Anchors { head: point(0.55), ear_top: point(0.9), paw: point(0.1) }
            }
        };
        let [r, g, b] = self.character.accent.map(|v| (255. * v).round() as u8);
        EffectInput {
            kind,
            elapsed: t,
            heading,
            loudness,
            anchors,
            text: &self.character.word,
            accent: cat_effects::Rgb::new(r, g, b),
        }
    }
}

/// 点击声要单独打开。
pub fn audible(s: &cat_settings::Settings, bank: &SoundBank, sound_id: &str) -> bool {
    s.sounds && (s.click_sound || !bank.is_click(sound_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reload_keeps_motion_and_resolves_saved_clothes() {
        use cat_core::{Slot, Worn};
        use cat_update::content::{Catalog, BUILTIN};
        let all = cat_core::builtins();
        let mut settings = cat_settings::Settings::default();
        let mut scene = Scene::new(&all[0], 1, &settings);
        scene.cat.size = 1.27;
        scene.dpi = 1.5;
        let mut catalog = Catalog {
            version: BUILTIN,
            characters: all.clone(),
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        };
        let mut hat = catalog.wardrobe.in_slot(Slot::Head).next().unwrap().clone();
        hat.id = "new-hat".into();
        catalog.wardrobe.overlay(hat, true);
        let mut outfit = Outfit::default();
        outfit.set(Slot::Head, Some(Worn::new("new-hat")));
        settings.outfits.insert(all[0].id.clone(), outfit.to_json());
        scene.reload(Arc::new(catalog), &settings);
        assert_eq!(scene.alpha, 255, "外观未变化时不应淡出");
        assert_eq!(scene.cat.size, 1.27);
        assert_eq!(scene.dpi, 1.5);
        assert!(scene.wear(&outfit).is_empty());
        let removed = Arc::new(Catalog {
            version: BUILTIN,
            characters: all.clone(),
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        });
        scene.reload(removed, &settings);
        assert_eq!(scene.wear(&outfit).len(), 1);
        assert_eq!(settings.outfits[&all[0].id], outfit.to_json());
    }

    #[test]
    fn reload_fades_smoothly_when_appearance_changes() {
        use cat_update::content::{Catalog, BUILTIN};
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let all = cat_core::builtins();
        let mut settings = cat_settings::Settings::default();
        settings.selected = all[0].id.clone();
        let mut scene = Scene::new(&all[0], 1, &settings);
        // 让角色处于运动过渡中，验证替换外观时不会直接跳回目标姿势。
        scene.cat.jump(p2(0., 0.));
        let moving = MouseSample { p: p2(600., 0.), ..Default::default() };
        for _ in 0..8 {
            scene.step(1. / 60., &moving, options);
        }
        let pose_before = match &scene.body {
            Puppet::Quadruped(q) => q.pose,
            _ => panic!(),
        };
        let mut updated_chars = all.clone();
        if let cat_core::Look::Quadruped(q) = &mut updated_chars[0].look {
            q.coat.fur = [0.2, 0.7, 0.6];
        }
        let next = Arc::new(Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: updated_chars,
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        });
        let skin_before = scene.skin_id;
        scene.reload(next, &settings);
        // 刚触发 reload 时仍在淡出前半段，先保持旧外观。
        assert_eq!(scene.skin_id, skin_before);
        let mut min_alpha = scene.alpha;
        let mut swapped_pose = None;
        for _ in 0..30 {
            let prev_skin = scene.skin_id;
            let prev_pose = match &scene.body {
                Puppet::Quadruped(q) => q.pose,
                _ => panic!(),
            };
            scene.step(1. / 60., &moving, options);
            min_alpha = min_alpha.min(scene.alpha);
            if scene.skin_id != prev_skin {
                swapped_pose = Some((prev_pose, match &scene.body {
                    Puppet::Quadruped(q) => q.pose,
                    _ => panic!(),
                }));
            }
        }
        assert!(min_alpha < 30, "应经历短暂淡出，最低透明度 {min_alpha}");
        assert_eq!(scene.alpha, 255, "淡入结束后应回到设定透明度");
        assert_ne!(scene.skin_id, skin_before, "外观替换后应刷新贴图标识");
        let (before_swap, after_swap) = swapped_pose.expect("应在淡出底部完成替换");
        // 同体型替换不调用 snap，替换帧本身头与躯干位移应与普通单帧一致（无突变）。
        assert!((after_swap.head.z - before_swap.head.z).abs() < 6.0, "替换瞬间不应跳姿：{before_swap:?} -> {after_swap:?}");
        assert_ne!(pose_before.hip, after_swap.hip);

        // 当前选中的扩展角色在下一版内容包中被移除时，淡入淡出切回首个内置角色，且保留原存档。
        settings.selected = "removed-pack-cat".into();
        let fallback = Arc::new(Catalog {
            version: BUILTIN,
            characters: all.clone(),
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        });
        scene.reload(fallback, &settings);
        for _ in 0..30 {
            scene.step(1. / 60., &MouseSample::default(), options);
        }
        assert_eq!(scene.character.id, all[0].id);
        assert_eq!(settings.selected, "removed-pack-cat", "原存档不应被改写");
    }

    #[test]
    fn reload_preserves_custom_coat_and_ignores_missing_slots() {
        use cat_core::{quadruped::Pattern, Look};
        use cat_update::content::{Catalog, BUILTIN};
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let all = cat_core::builtins();
        // 选带花纹、口鼻、鼻头与耳内色的狐狸，覆盖全部毛色部位。
        let fox = all.iter().find(|c| c.id == "fox").unwrap().clone();
        let mut settings = cat_settings::Settings::default();
        settings.selected = "fox".into();
        settings.set_coat_color("fox", "fur", Some(0x336699));
        settings.set_coat_color("fox", "fur2", Some(0xAA5522));
        settings.set_coat_color("fox", "muzzle", Some(0xFFEEDD));
        settings.set_coat_color("fox", "inner", Some(0xEE88AA));
        settings.set_coat_color("fox", "nose", Some(0x224466));
        settings.set_coat_color("fox", "socks", Some(0x112233));
        let saved_coats_before = settings.coats.clone();

        let mut scene = Scene::new(&fox, 1, &settings);
        // 1. 内容包更新该角色：改为纯色且去掉口鼻与鼻头，不再有 fur2/muzzle/nose 部位。
        let mut updated_chars = all.clone();
        let updated_fox = updated_chars.iter_mut().find(|c| c.id == "fox").unwrap();
        if let Look::Quadruped(spec) = &mut updated_fox.look {
            spec.coat.pattern = Pattern::Solid;
            spec.coat.fur = [0.5, 0.5, 0.5];
            spec.coat.socks = None;
            spec.muzzle = None;
            spec.nose = None;
        }
        let updated_catalog = Arc::new(Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: updated_chars,
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        });
        scene.reload(updated_catalog, &settings);
        for _ in 0..30 {
            scene.step(1. / 60., &MouseSample::default(), options);
        }
        let Drawing::Rig(rig) = scene.draw() else { panic!() };
        // 仍然存在的 fur 和 inner 保留用户自定义毛色；已不存在的部位被忽略且不崩溃。
        assert!((rig.uniforms.fur[0] - 0x33 as f32 / 255.0).abs() < 1e-3);
        assert!((rig.uniforms.fur[1] - 0x66 as f32 / 255.0).abs() < 1e-3);
        assert!((rig.uniforms.fur[2] - 0x99 as f32 / 255.0).abs() < 1e-3);
        assert!((rig.uniforms.inner[0] - 0xEE as f32 / 255.0).abs() < 1e-3);
        assert_eq!(rig.uniforms.muzzle[3], 0.0);
        assert_eq!(rig.uniforms.nose[3], 0.0);
        assert_eq!(settings.coats, saved_coats_before, "内容包更新角色时不应改写用户存下的毛色");

        // 2. 扩展角色被内容包移除后回退到首个内置角色，用户为扩展角色存下的毛色保留且不崩溃。
        let mut pack_cat = fox.clone();
        pack_cat.id = "pack-fox".into();
        settings.selected = "pack-fox".into();
        settings.set_coat_color("pack-fox", "fur", Some(0x22AA88));
        settings.set_coat_color("midnight", "fur", Some(0x445566));
        let coats_with_pack = settings.coats.clone();
        let mut with_pack = all.clone();
        with_pack.push(pack_cat.clone());
        let with_pack_cat = Arc::new(Catalog {
            version: cat_update::Version(1, 1, 0),
            characters: with_pack,
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        });
        scene.reload(with_pack_cat, &settings);
        for _ in 0..30 {
            scene.step(1. / 60., &MouseSample::default(), options);
        }
        assert_eq!(scene.character.id, "pack-fox");

        // 下一版内容包移除 pack-fox，回退到首个内置角色（midnight）并应用 midnight 自己的自定义毛色。
        let removed_cat = Arc::new(Catalog {
            version: BUILTIN,
            characters: all.clone(),
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        });
        scene.reload(removed_cat, &settings);
        for _ in 0..30 {
            scene.step(1. / 60., &MouseSample::default(), options);
        }
        assert_eq!(scene.character.id, all[0].id);
        let Drawing::Rig(fallback_rig) = scene.draw() else { panic!() };
        assert!((fallback_rig.uniforms.fur[0] - 0x44 as f32 / 255.0).abs() < 1e-3);
        assert_eq!(settings.coats, coats_with_pack, "移除或回退角色后原毛色存档应保留");
    }

    #[test]
    fn sync_settings_keeps_pose_position_and_skin_when_saved_character_missing() {
        use cat_core::{Slot, Worn};
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let builtins = cat_core::builtins();
        let mut settings = cat_settings::Settings::default();
        // 存档里仍是已移除（或尚未加载）的扩展角色，当前实际显示第一个内置角色。
        settings.selected = "missing-pack-cat".into();
        let mut scene = Scene::new(&builtins[0], 1, &settings);
        scene.cat.jump(p2(120., -80.));
        let moving = MouseSample { p: p2(500., -80.), ..Default::default() };
        for _ in 0..8 {
            scene.step(1. / 60., &moving, options);
        }
        let pose_before = match &scene.body {
            Puppet::Quadruped(q) => q.pose,
            _ => panic!(),
        };
        let pos_before = scene.cat.pos;
        let skin_before = scene.skin_id;

        // 连续修改大小、透明度、衣服时，解析结果仍是 builtins[0]，不能重建场景或跳位。
        settings.size = 112.;
        assert!(!scene.sync_settings(&builtins, None, 1, &settings, false));
        settings.opacity = 0.72;
        assert!(!scene.sync_settings(&builtins, None, 1, &settings, false));
        let mut outfit = Outfit::default();
        outfit.set(Slot::Head, Some(Worn::new("beanie")));
        settings.outfits.insert(builtins[0].id.clone(), outfit.to_json());
        assert!(!scene.sync_settings(&builtins, None, 1, &settings, true));

        let pose_after = match &scene.body {
            Puppet::Quadruped(q) => q.pose,
            _ => panic!(),
        };
        assert_eq!(pose_after, pose_before, "连续改设置不应重置角色姿势");
        assert_eq!(scene.cat.pos, pos_before, "连续改设置不应跳动位置");
        assert_eq!(scene.skin_id, skin_before, "连续改设置不应重建皮肤标识");
        assert!((scene.cat.size - 1.12).abs() < 1e-6);
        assert_eq!(scene.alpha, (0.72 * 255.0f64).round() as u8);
        assert_eq!(settings.selected, "missing-pack-cat", "原存档选择应继续保留");

        // 真正切换到另一个存在的角色时才重建。
        settings.selected = builtins[1].id.clone();
        assert!(scene.sync_settings(&builtins, None, 1, &settings, false));
        assert_eq!(scene.character.id, builtins[1].id);
        assert_ne!(scene.skin_id, skin_before);
    }

    #[test]
    fn needs_content_pack_and_initial_catalog_cover_extension_characters_and_garments() {
        use cat_core::{Slot, Worn};
        use cat_update::content::Catalog;
        let builtins = cat_core::builtins();
        let mut settings = cat_settings::Settings::default();
        assert!(!needs_content_pack(&settings, &builtins), "纯内置角色和服装不需要等待内容包");

        // 穿内置服装仍不需要等待
        let mut builtin_outfit = Outfit::default();
        builtin_outfit.set(Slot::Head, Some(Worn::new("beanie")));
        settings.outfits.insert(builtins[0].id.clone(), builtin_outfit.to_json());
        assert!(!needs_content_pack(&settings, &builtins));

        // 内置角色穿着扩展服装：需要等待首帧前内容包加载
        let mut ext_outfit = Outfit::default();
        ext_outfit.set(Slot::Head, Some(Worn::new("pack-hat")));
        settings.outfits.insert(builtins[0].id.clone(), ext_outfit.to_json());
        assert!(needs_content_pack(&settings, &builtins));

        // 选中扩展角色：需要等待首帧前内容包加载
        settings.outfits.clear();
        settings.selected = "pack-cat".into();
        assert!(needs_content_pack(&settings, &builtins));

        // 构造内容包，验证首帧前 apply_initial_catalog 直接以满透明度切到扩展角色与服装（无淡入淡出）
        let mut pack_cat = builtins[0].clone();
        pack_cat.id = "pack-cat".into();
        let mut pack_hat = Wardrobe::builtin().in_slot(Slot::Head).next().unwrap().clone();
        pack_hat.id = "pack-hat".into();
        let mut chars = builtins.clone();
        chars.push(pack_cat);
        let mut wardrobe = Wardrobe::builtin().clone();
        wardrobe.overlay(pack_hat, true);
        let catalog = Arc::new(Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: chars,
            wardrobe,
            ..Catalog::builtin()
        });
        settings.outfits.insert("pack-cat".into(), ext_outfit.to_json());
        let mut scene = Scene::new(&builtins[0], 1, &settings);
        scene.apply_initial_catalog(catalog, &settings);
        assert_eq!(scene.character.id, "pack-cat");
        assert_eq!(scene.alpha, 255, "首帧直接显示正确外观，不经淡出淡入");
        assert!(scene.wear(&ext_outfit).is_empty());
    }

    #[test]
    fn reloading_catalog_while_wearing_batch2_outfit_keeps_outfit_without_flicker() {
        use cat_core::Drawing;
        use cat_update::content::Catalog;
        let builtins = cat_core::builtins();
        let marmalade = builtins.iter().find(|c| c.id == "marmalade").unwrap();
        let maid = cat_core::builtin_sets().iter().find(|s| s.id == "maid").unwrap();
        assert_ne!(maid.outfit, marmalade.outfit, "应区别于角色默认搭配");

        let mut settings = cat_settings::Settings::default();
        settings.selected = marmalade.id.clone();
        settings.outfits.insert(marmalade.id.clone(), maid.outfit.to_json());
        // 仅穿内置第二批服装时，首帧不需要等待内容包
        assert!(!needs_content_pack(&settings, &builtins));

        let mut scene = Scene::new(marmalade, 1, &settings);
        let skin_before = scene.skin_id;
        let Drawing::Rig(before) = scene.draw() else { panic!() };
        assert!(before.uniforms.coat[0].range[2] > 0.0 || before.uniforms.drapes[0].top[3] > 0.0);

        // 安装含新角色与新服装（含第二批新形状）的内容包
        let mut pack_cat = builtins[0].clone();
        pack_cat.id = "pack-cat".into();
        let mut pack_hood = Wardrobe::builtin().get("bear-hood").unwrap().clone();
        pack_hood.id = "pack-hood".into();
        let mut chars = builtins.clone();
        chars.push(pack_cat);
        let mut wardrobe = Wardrobe::builtin().clone();
        wardrobe.overlay(pack_hood, true);
        let catalog = Arc::new(Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: chars,
            wardrobe,
            ..Catalog::builtin()
        });

        scene.reload(catalog, &settings);
        assert!(scene.transition.is_none(), "穿着第二批服装安装内容包不应触发淡出淡入闪烁");
        assert_eq!(scene.alpha, 255, "透明度应保持满值不闪烁");
        assert_eq!(scene.skin_id, skin_before, "不应重建皮肤");
        let Drawing::Rig(after) = scene.draw() else { panic!() };
        assert_eq!(after.prims, before.prims, "安装内容包后图元不应变回默认搭配");
        assert_eq!(after.uniforms, before.uniforms, "安装内容包后扩展服装着色器参数应完全保留");
    }

    #[test]
    fn removing_required_pack_garment_keeps_scene_and_studio_safe() {
        use cat_core::{Slot, Worn};
        use cat_update::content::Catalog;
        let builtins = cat_core::builtins();
        let ch = &builtins[0];

        // v1 内容包含扩展连衣裙 pack-dress
        let mut pack_dress = Wardrobe::builtin().get("maid-dress").unwrap().clone();
        pack_dress.id = "pack-dress".into();
        let mut w_v1 = Wardrobe::builtin().clone();
        w_v1.overlay(pack_dress, true);
        let v1 = Arc::new(Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: builtins.clone(),
            wardrobe: w_v1,
            ..Catalog::builtin()
        });

        // 存档里穿着 pack-dress（body）+ 内置 maid-apron（back，requires body）
        let mut o = Outfit::default();
        o.wear_slot(Slot::Body, Some(Worn::new("pack-dress")), &v1.wardrobe);
        o.wear_slot(Slot::Back, Some(Worn::new("maid-apron")), &v1.wardrobe);
        let mut settings = cat_settings::Settings::default();
        settings.selected = ch.id.clone();
        settings.outfits.insert(ch.id.clone(), o.to_json());

        assert!(needs_content_pack(&settings, &builtins), "依赖扩展服装时启动前应等待内容包");
        let resolved_v1 = crate::studio::outfit_with(&settings, ch, &v1.wardrobe);
        assert_eq!(resolved_v1.get(Slot::Body).map(|w| w.item.as_str()), Some("pack-dress"));
        assert_eq!(resolved_v1.get(Slot::Back).map(|w| w.item.as_str()), Some("maid-apron"));

        let mut scene = Scene::with_catalog(ch, Some(v1), 1, &settings);
        let _ = scene.draw();

        // v2 内容包去掉 pack-dress：reload、draw、outfit_with 都不能崩溃，且悬空围裙被清理
        let v2 = Arc::new(Catalog {
            version: cat_update::Version(2, 0, 0),
            characters: builtins.clone(),
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        });
        scene.reload(v2.clone(), &settings);
        let _ = scene.draw();
        let resolved_v2 = crate::studio::outfit_with(&settings, ch, &v2.wardrobe);
        assert!(resolved_v2.get(Slot::Back).is_none(), "被依赖的扩展衣服移除后，依赖它的围裙应被清理");
    }

    #[test]
    fn clicks_are_silent_by_default() {
        let mut s = cat_settings::Settings::default();
        let bank = SoundBank::builtin();
        let heard = |s: &_| bank.groups().iter().filter(|g| audible(s, bank, &g.id)).count();
        assert!(!audible(&s, bank, cat_audio::CLICK) && !audible(&s, bank, cat_audio::RIGHT_CLICK));
        assert_eq!(heard(&s), 0);
        s.sounds = true;
        assert_eq!(heard(&s), bank.groups().len() - 2);
        s.click_sound = true;
        assert_eq!(heard(&s), bank.groups().len());
        s.sounds = false;
        assert_eq!(heard(&s), 0);
    }
    /// 追近后切回普通跟随时，用户设置的跟随倍率不能带来突然的一跳。
    #[test]
    fn chase_hands_over_without_a_jump() {
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let all = cat_core::builtins();
        for speed in [0., 60., 300., 900.] {
            let mut s = Scene::new(&all[0], 7, &Default::default());
            s.cat.jump(p2(0., 0.));
            s.cat.fall_wait = 0.;
            s.cat.state.play(Act::Fall, true);
            s.cat.state.t = 4.;
            for n in 0..240 {
                let old = s.cat.pos;
                let m = MouseSample { p: p2(1900. + speed * n as f64 / 60., 0.), ..Default::default() };
                s.step(1. / 60., &m, options);
                let moved = (s.cat.pos.x - old.x).hypot(s.cat.pos.y - old.y);
                assert!(moved <= 1600. / 60. + 1e-6, "{speed} #{n} {moved}");
            }
            assert!(s.cat.gap < 160.);
        }
    }
    #[test]
    fn bat_has_no_click_effect_or_sound() {
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        for c in cat_core::builtins() {
            let mut s = Scene::new(&c, 7, &Default::default());
            let m = MouseSample { p: s.cat.pos, ..Default::default() };
            let mut seen = false;
            for _ in 0..660 {
                assert!(s.step(1. / 60., &m, options).is_none());
                if s.cat.state.bat.is_some() {
                    seen = true;
                    assert_eq!(s.effect(&s.draw()).kind, EffectKind::None);
                }
            }
            assert!(seen);
        }
    }
    #[test]
    fn cues_are_edges_for_every_character() {
        let all = cat_core::builtins();
        assert_eq!(all.len(), 21);
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        for c in &all {
            for input in [
                MouseSample { left_clicks: 1, ..Default::default() },
                MouseSample { scroll: 1., ..Default::default() },
                MouseSample { volume: Some(0.4), ..Default::default() },
            ] {
                let mut s = Scene::new(c, 1, &Default::default());
                s.cat.jump(input.p);
                let cue = s.step(0.016, &input, options);
                assert!(cue.is_some(), "{}", c.id);
                if input.volume.is_some() {
                    if matches!(c.id.as_str(), "golden" | "husky" | "border-collie" | "samoyed") {
                        assert_eq!(cue.as_deref(), Some("dog-large"), "{} 应使用大狗叫声", c.id);
                    } else if matches!(c.id.as_str(), "puppy" | "shiba" | "corgi" | "frenchie" | "poodle") {
                        assert_eq!(cue.as_deref(), Some("dog-small"), "{} 应使用小狗叫声", c.id);
                    } else if matches!(c.id.as_str(), "duck" | "sleepy-duck") {
                        assert_eq!(cue.as_deref(), Some("duck"), "{} 应使用鸭子叫声", c.id);
                    }
                }
                for _ in 0..10 {
                    assert_eq!(s.step(0.016, &MouseSample::default(), options), None);
                }
                if input.left_clicks > 0 {
                    let fx = s.effect(&s.draw());
                    assert_eq!(fx.kind, EffectKind::LeftPaw);
                    assert!(
                        cat_effects::render_effect(&fx, &Default::default(), cat_effects::RenderTarget::new(1.5))
                            .non_empty_pixel_count()
                            > 0
                    );
                }
            }
        }
    }

    #[test]
    fn idle_sleep_and_busy_follow_the_system_sample() {
        let all = cat_core::builtins();
        let mut scene = Scene::new(&all[0], 1, &Default::default());
        let sample = MouseSample::default();
        scene.cat.jump(sample.p);
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        for _ in 0..300 {
            scene.step(0.05, &sample, options);
        }
        let toy = scene.toy().unwrap();
        assert_eq!(toy.toy, ToyKind::Yarn);
        assert!(cat_effects::render_toy(&toy, cat_effects::RenderTarget::new(0.72)).non_empty_pixel_count() > 0);
        for _ in 0..1500 {
            scene.step(0.05, &sample, options);
        }
        let fx = scene.effect(&scene.draw());
        assert_eq!(fx.kind, EffectKind::Sleep);
        assert!(cat_effects::is_effect_visible(&fx));
        scene.step(0.016, &MouseSample { busy: true, ..sample }, options);
        assert_eq!(scene.cat.state.act, Act::Loading);
    }

    #[test]
    fn gesture_thresholds_use_logical_coordinates() {
        let all = cat_core::builtins();
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let trace = |dpi: f64, span: i32| {
            let mut scene = Scene::new(&all[0], 1, &Default::default());
            assert_eq!(scene.cat.size, 0.72);
            let start = scene.cursor(0, 0, dpi);
            scene.cat.jump(start);
            [span, 0, span, 0, span, 0].map(|x| {
                let p = scene.cursor((f64::from(x) * dpi) as i32, 0, dpi);
                scene.step(0.02, &MouseSample { p, ..Default::default() }, options);
                scene.cat.state.act
            })
        };
        for (span, expected) in [(36, Act::Purr), (60, Act::Fall)] {
            let normal = trace(1., span);
            assert_eq!(normal[5], expected);
            assert_eq!(normal, trace(1.5, span));
        }
    }

    #[test]
    fn wake_chase_ignores_follow_multiplier() {
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let all = cat_core::builtins();
        let mut scene = Scene::new(&all[0], 1, &Default::default());
        scene.cat.jump(p2(0., 0.));
        scene.cat.state.play(Act::Fall, true);
        let input = MouseSample { p: p2(4000., 0.), ..Default::default() };
        while !scene.cat.state.finished() {
            scene.step(1. / 60., &input, options);
            assert_eq!(scene.cat.pos, p2(0., 0.));
        }
        for _ in 0..300 {
            let last = scene.cat.pos;
            scene.step(1. / 60., &input, options);
            assert!((scene.cat.pos.x - last.x).abs() <= 1600. / 60. + 1e-6);
        }
        assert!(scene.cat.gap < 40.);
    }
    #[test]
    fn crossing_displays_preserves_physical_feet() {
        let all = cat_core::builtins();
        let mut scene = Scene::new(&all[0], 1, &Default::default());
        scene.cat.jump(p2(-900., -600.));
        let p = scene.cursor(-930, 630, 1.5);
        assert_eq!(p, p2(-620., -420.));
        assert_eq!(scene.feet(), p2(-900., 600.));
        assert_eq!(scene.scale(), 1.08);
        scene.cursor(0, 0, 1.);
        assert_eq!(scene.feet(), p2(-900., 600.));
    }

    #[test]
    fn toy_setting_survives_character_changes() {
        let mut settings = cat_settings::Settings::default();
        settings.toy = cat_settings::Plaything::Fish;
        for c in cat_core::builtins() {
            let scene = Scene::new(&c, 1, &settings);
            assert_eq!(scene.cat.toy, Plaything::Fish);
        }
    }

    #[test]
    fn idle_moves_default_on_and_respect_toggle() {
        let all = cat_core::builtins();
        let mut settings = cat_settings::Settings::default();
        assert!(settings.idle_moves);
        let mut scene = Scene::new(&all[0], 1, &settings);
        assert!(scene.cat.idle_moves);
        settings.idle_moves = false;
        scene.apply(&settings, false);
        assert!(!scene.cat.idle_moves);
    }
    #[test]
    fn keyboard_setting_defaults_off_and_drives_rendering() {
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let all = cat_core::builtins();
        let default_settings = cat_settings::Settings::default();
        assert!(!default_settings.keyboard_interact);
        let mut off = Scene::new(&all[0], 1, &default_settings);
        off.cat.jump(p2(500., 500.));
        for i in 0..30 {
            off.step(1. / 60., &MouseSample { p: p2(500., 500.), typed: i % 5 == 0, ..Default::default() }, options);
        }
        assert!(off.keyboard().is_none());

        let mut on_settings = default_settings;
        on_settings.keyboard_interact = true;
        for c in &all {
            let scene = Scene::new(c, 1, &on_settings);
            assert!(scene.cat.keyboard_interact);
            assert!(scene.keyboard().is_none());
        }
        let mut on = Scene::new(&all[0], 1, &on_settings);
        on.cat.jump(p2(500., 500.));
        for i in 0..40 {
            on.step(1. / 60., &MouseSample { p: p2(500., 500.), typed: i % 6 == 0, ..Default::default() }, options);
        }
        assert_eq!(on.cat.state.act, Act::Type);
        let kb = on.keyboard().expect("打字时应输出小键盘渲染输入");
        assert!(cat_effects::render_keyboard(&kb, cat_effects::RenderTarget::new(1.0)).non_empty_pixel_count() > 0);
    }

    #[test]
    fn resting_food_skips_3600_window_updates() {
        let mut cache = FoodCache::default();
        assert!(cache.needs_draw((100, 200), 1., 1., false));
        let redraws = (1..=3600).filter(|i| cache.needs_draw((100, 200), 1., 1. + *i as f64 / 120., false)).count();
        assert_eq!(redraws, 0);
        assert!(cache.needs_draw((100, 200), 1.5, 32., false));
        assert!(cache.needs_draw((100, 200), 1.5, 33., true));
        assert!(cache.needs_draw((100, 200), 1.5, 33.1, true));
        assert!(cache.needs_draw((100, 200), 1.5, 59.9, false));
    }

    fn rig(scene: &Scene) -> Box<cat_core::quadruped::RigFrame> {
        let Drawing::Rig(rig) = scene.draw() else { panic!() };
        rig
    }

    #[test]
    fn studio_edits_match_reloaded_outfit_immediately() {
        use crate::studio::{edit, Action::*};
        use cat_core::Slot;
        let all = cat_core::builtins();
        let cat = &all[0];
        let mut settings = cat_settings::Settings::default();
        settings.selected = cat.id.clone();
        let mut scene = Scene::new(cat, 7, &settings);
        let hat = Wardrobe::builtin().items().iter().position(|g| g.id == "beanie").unwrap();
        let sets = cat_core::builtin_sets();
        for action in (0..sets.len()).map(LoadSet).chain([
            Wear(Slot::Head, Some(hat)),
            Color(Slot::Head, 0, 0x123456),
            ConfirmSave(Default::default()),
            LoadSet(1),
            Wear(Slot::Head, None),
            Random,
            Clear,
            Load(0),
        ]) {
            edit(&mut settings, crate::studio::CatalogView::builtin(&all), action, 0., 42);
            scene.apply(&settings, action.changes_outfit());
            let actual = rig(&scene);
            let saved = rig(&Scene::new(cat, 7, &settings));
            assert!(actual.prims == saved.prims && actual.uniforms == saved.uniforms, "{action:?}");
        }
    }

    #[test]
    fn studio_edits_with_content_pack_update_desktop_scene_immediately() {
        use crate::studio::{edit, Action::*};
        use cat_core::Slot;
        use cat_update::content::Catalog;
        let builtins = cat_core::builtins();
        let mut pack_cat = builtins[0].clone();
        pack_cat.id = "pack-cat".into();
        let mut chars = builtins.clone();
        chars.push(pack_cat);

        let mut pack_hat = Wardrobe::builtin().get("santa-hat").unwrap().clone();
        pack_hat.id = "pack-hat".into();
        let mut pack_dress = Wardrobe::builtin().get("maid-dress").unwrap().clone();
        pack_dress.id = "pack-dress".into();
        let mut pack_apron = Wardrobe::builtin().get("maid-apron").unwrap().clone();
        pack_apron.id = "pack-apron".into();
        pack_apron.requires = Some(cat_core::Requires { slot: Slot::Body, default: Some("pack-dress".into()) });

        let mut wardrobe = Wardrobe::builtin().clone();
        wardrobe.overlay(pack_hat, true);
        wardrobe.overlay(pack_dress, true);
        wardrobe.overlay(pack_apron, true);
        let catalog = Arc::new(Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: chars,
            wardrobe,
            ..Catalog::builtin()
        });

        let pack_hat_idx = catalog.wardrobe.items().iter().position(|g| g.id == "pack-hat").unwrap();
        let pack_apron_idx = catalog.wardrobe.items().iter().position(|g| g.id == "pack-apron").unwrap();
        let sets = cat_core::builtin_sets();

        for selected_id in [builtins[0].id.as_str(), "pack-cat"] {
            let active = catalog.selected(selected_id);
            let mut settings = cat_settings::Settings::default();
            settings.selected = selected_id.into();
            let mut scene = Scene::with_catalog(active, Some(catalog.clone()), 7, &settings);

            for action in (0..sets.len()).map(LoadSet).chain([
                Wear(Slot::Head, Some(pack_hat_idx)),
                Color(Slot::Head, 0, 0x3e8ede),
                Clear,
                Wear(Slot::Back, Some(pack_apron_idx)),
                ConfirmSave(Default::default()),
                LoadSet(1),
                Wear(Slot::Head, Some(pack_hat_idx)),
                Clear,
                Load(0),
            ]) {
                edit(&mut settings, crate::studio::CatalogView::from_catalog(&catalog), action, 0., 42);
                let rebuilt = scene.sync_settings(
                    &catalog.characters,
                    Some(catalog.clone()),
                    7,
                    &settings,
                    action.changes_outfit(),
                );
                assert!(!rebuilt, "{selected_id} {action:?} 不应重建场景");
                let actual = rig(&scene);
                let saved = rig(&Scene::with_catalog(active, Some(catalog.clone()), 7, &settings));
                assert!(
                    actual.prims == saved.prims && actual.uniforms == saved.uniforms,
                    "{selected_id} {action:?} 桌面宠物外观与存档不一致"
                );
            }
        }
    }

    #[test]
    fn wardrobe_and_home_survive_restart() {
        let dir = std::env::temp_dir().join(format!("cat-cursor-restart-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let all = cat_core::builtins();
        let mut store = cat_settings::Store::open(&dir).unwrap();
        let c = &all[0];
        let mut scene = Scene::new(c, 1, store.settings());
        let before = rig(&scene);
        let home = scene.cursor(-930, 630, 1.5);
        scene.cat.set_home(Some(home));
        store
            .update(|s| {
                s.follow_cursor = false;
                scene.save_home(s);
                scene.dress(s, Some(77));
            })
            .unwrap();
        let dressed = rig(&scene);
        assert_eq!(before.uniforms.fur, dressed.uniforms.fur);
        assert_eq!(before.uniforms.fur2, dressed.uniforms.fur2);
        assert_ne!(before.prims, dressed.prims);
        let mut other = Scene::new(&all[1], 1, store.settings());
        store.update(|s| other.dress(s, Some(91))).unwrap();
        store.flush().unwrap();
        drop(store);
        let store = cat_settings::Store::open(&dir).unwrap();
        let mut saved = store.settings().clone();
        assert!(!saved.follow_cursor);
        assert_eq!(Scene::saved_feet(&saved), Some(p2(-930., 630.)));
        let mut restored = Scene::new(c, 1, &saved);
        assert_eq!(rig(&restored).prims, dressed.prims);
        restored.dress(&mut saved, None);
        assert_eq!(rig(&restored).prims, before.prims);
        assert_eq!(saved.outfits.len(), 1);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn coat_color_updates_in_place_and_random_outfit_preserves_coat() {
        let all = cat_core::builtins();
        let cat = all.iter().find(|c| c.id == "marmalade").unwrap();
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let mut settings = cat_settings::Settings::default();
        let mut scene = Scene::new(cat, 7, &settings);
        let baseline = rig(&scene);
        // 让角色走动到中途，验证改毛色不重建身体、不造成位置或姿势跳动
        scene.cat.jump(p2(0., 0.));
        for _ in 0..25 {
            scene.step(1. / 60., &MouseSample { p: p2(600., 0.), ..Default::default() }, options);
        }
        let pos_before = scene.cat.pos;
        let state_before = (scene.cat.state.act, scene.cat.state.t, scene.cat.state.phase, scene.cat.state.heading);
        let mid_before = rig(&scene);

        settings.set_coat_color("marmalade", "fur", Some(0x3e8ede));
        settings.set_coat_color("marmalade", "removed_future_slot", Some(0xff00ff));
        scene.apply(&settings, false);
        let mid_after = rig(&scene);
        assert_eq!(scene.cat.pos, pos_before, "改毛色不应移动位置");
        assert_eq!(
            (scene.cat.state.act, scene.cat.state.t, scene.cat.state.phase, scene.cat.state.heading),
            state_before,
            "改毛色不应重置动作状态"
        );
        assert_eq!(mid_after.prims, mid_before.prims, "改毛色不应重建身体或造成姿势跳动");
        assert_ne!(mid_after.uniforms.fur, mid_before.uniforms.fur, "桌面角色应立即变色");

        // 随机换装与脱下全部绝不改动毛色
        scene.dress(&mut settings, Some(123));
        assert_eq!(settings.coat_hex("marmalade", "fur"), Some(0x3e8ede));
        assert_eq!(rig(&scene).uniforms.fur, mid_after.uniforms.fur);
        scene.dress(&mut settings, None);
        assert_eq!(settings.coat_hex("marmalade", "fur"), Some(0x3e8ede));
        assert_eq!(rig(&scene).uniforms.fur, mid_after.uniforms.fur);

        // 恢复默认后与未改过的新建 Scene 逐比特一致
        settings.reset_coat("marmalade");
        let fresh = Scene::new(cat, 7, &settings);
        assert_eq!(rig(&fresh).uniforms, baseline.uniforms);
    }

    #[test]
    fn drag_across_dpi_preserves_grip_food_and_drop() {
        let all = cat_core::builtins();
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        for (start, end) in [(1., 1.), (1.5, 1.5), (1., 1.5), (1.5, 1.)] {
            let mut s = Scene::new(&all[0], 1, &Default::default());
            let home = s.cursor(300, 600, start);
            s.cat.set_home(Some(home));
            let hit = s.logical(300, 579);
            assert!(s.cat.hit_test(hit));
            assert!(!s.cat.hit_test(s.logical(400, 579)));
            s.cat.feed(s.logical(600, 600));
            s.step(0.016, &MouseSample { p: hit, left: true, left_clicks: 1, ..Default::default() }, options);
            assert!(s.cat.grabbed());
            let p = s.cursor(-300, 429, end);
            for left in [true, false] {
                s.step(0.016, &MouseSample { p, left, ..Default::default() }, options);
                assert_eq!(s.feet(), p2(-300., 450.));
            }
            assert_eq!(s.physical(s.cat.food().unwrap().pos), p2(600., 600.));
            assert_eq!(s.cat.home(), Some(s.cat.pos));
            let mut saved = cat_settings::Settings::default();
            s.save_home(&mut saved);
            assert_eq!(Scene::saved_feet(&saved), Some(s.feet()));
            s.cat.set_home(None);
            s.step(0.016, &MouseSample { p: p2(1500., 0.), ..Default::default() }, options);
            assert!(s.cat.catching_up());
            assert!(s.feet().x < 0.);
        }
    }

    #[test]
    fn pet_walks_to_one_fish_then_returns() {
        let all = cat_core::builtins();
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let mut scene = Scene::new(&all[0], 1, &Default::default());
        let area = cat_core::Screen { min: p2(-1200., -800.), max: p2(0., 0.) };
        let home = p2(-60., -600.);
        scene.cat.set_home(Some(home));
        scene.offer(home, area);
        assert!(scene.cat.food().unwrap().pos.x < home.x);
        assert!(!scene.cat.feed(home));
        let mut ate = false;
        for _ in 0..300 {
            scene.step(0.016, &Default::default(), options);
            ate |= scene.cat.state.act == Act::Eat;
        }
        assert!(ate && scene.cat.food().is_none());
        assert_eq!(scene.cat.pos, home);
    }

    /// 真实的球和角色一起跑：拨到球的那一刻，爪子在屏幕上贴着球，各种缩放都一样。
    #[test]
    fn paws_meet_the_ball_at_every_scale() {
        let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
        let mut cases: Vec<Character> = cat_core::builtins()
            .into_iter()
            .filter(|c| matches!(c.id.as_str(), "midnight" | "bunny" | "corgi" | "frenchie"))
            .collect();
        cases.push(Character {
            id: "custom-picture".into(),
            name: "Sticker".into(),
            category: cat_core::Category::Custom,
            word: "POP!".into(),
            voice: None,
            purr: None,
            accent: [0.9, 0.7, 0.2],
            anchor: cat_core::Anchor { reach: 33.0, scale: 1.0 },
            look: cat_core::Look::Picture(cat_core::PictureSpec {
                file: "sticker.png".into(),
                png: Vec::new(),
                placement: cat_core::Placement::Centered,
                outline: [1.0; 3],
                outline_width: 1.0,
            }),
            outfit: Outfit::default(),
        });
        for c in &cases {
            for (dpi, pet, size) in
                [(1., false, 72.), (1.25, true, 72.), (1.5, false, 72.), (2., true, 72.), (1.5, false, 110.)]
            {
                let mut settings = cat_settings::Settings::default();
                settings.size = size;
                let mut s = Scene::new(c, 3, &settings);
                let area = WorkArea::new(0., 0., 1920. * dpi, 1040. * dpi);
                let at = ((900. * dpi) as i32, (600. * dpi) as i32);
                let p = s.cursor(at.0, at.1, dpi);
                s.cat.jump(p);
                if pet {
                    s.cat.set_home(Some(p));
                }
                let mut yarn = Yarn::new();
                yarn.toss_seeded(at.0.into(), at.1.into(), dpi, 5);
                let (mut touches, mut hits) = (0, 0);
                for _ in 0..1200 {
                    let input = cat_effects::YarnInput {
                        cursor_x: at.0.into(),
                        cursor_y: at.1.into(),
                        held: false,
                        just_pressed: false,
                        dt: 1. / 60.,
                        scale: dpi,
                        work_area: area,
                    };
                    yarn.step(&input);
                    s.see_ball(&yarn, Some(area));
                    s.step(1. / 60., &MouseSample { p, ..Default::default() }, options);
                    let Some((vx, vy)) = s.ball_hit() else { continue };
                    let feet = s.feet();
                    let k = s.scale();
                    let (bx, by) = yarn.position();
                    let to_ball = |x: f32, y: f32| {
                        let x = feet.x + (x - cat_core::ORIGIN.0) as f64 * k - bx;
                        let y = feet.y - (y - cat_core::ORIGIN.1) as f64 * k - by;
                        x.hypot(y) / dpi
                    };
                    let gap = match s.draw() {
                        // 爪子本身有厚度，量到爪心
                        Drawing::Rig(r) => to_ball(r.paw.x, r.paw.y),
                        // 图片朝球的一边，与球同高处
                        Drawing::Picture(f) => {
                            let y = cat_core::ORIGIN.1 + ((feet.y - by) / k) as f32;
                            let side = if bx > feet.x { 0.5 } else { -0.5 };
                            to_ball(f.at[0] + side * f.side * f.scale[0], y)
                        }
                    };
                    assert!(gap < 26., "{} {dpi} {size} {:?} 差 {gap:.1}", c.id, s.cat.state.act);
                    touches += 1;
                    hits += (vx.hypot(vy) > 0.) as u32;
                    yarn.hit(vx, vy);
                }
                assert!(touches >= 4 && hits == touches, "{} {dpi} 只拨了 {touches} 次", c.id);
                if pet {
                    assert_eq!(s.cat.home(), Some(p));
                }
            }
        }
    }
}

#[test]
fn rapid_typing_frame_cost() {
    let all = cat_core::builtins();
    let mut settings = cat_settings::Settings::default();
    settings.keyboard_interact = true;
    let mut scene = Scene::new(&all[0], 1, &settings);
    let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
    let p = p2(500., 500.);
    scene.cat.jump(p);
    let mut canvas = cat_effects::Canvas::default();
    let mut times = Vec::new();
    for frame in 0..3720 {
        let start = std::time::Instant::now();
        let zone = (frame % 2 == 0).then_some(cat_core::KeyZone::ALL[(frame / 2) % 15]);
        scene.step(1. / 60., &MouseSample { p, typed: zone.is_some(), key_zone: zone, ..Default::default() }, options);
        std::hint::black_box(scene.draw());
        if let Some(keys) = scene.keyboard() {
            std::hint::black_box(canvas.keyboard(&keys, cat_effects::RenderTarget::new(1.)));
        }
        if frame >= 120 {
            times.push(start.elapsed().as_nanos());
            assert_eq!(scene.cat.state.act, Act::Type);
        }
    }
    times.sort_unstable();
    println!("30 Hz input, 3600 frames, CPU ns: median {} p95 {} p99 {}", times[1800], times[3420], times[3564]);
}

#[test]
fn reload_content_pack_while_using_call_duck_keeps_duck_without_flicker_and_displays_pack_biped() {
    use cat_core::{Look, Puppet, Slot, Worn};
    use cat_update::content::{Catalog, BUILTIN};

    let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
    let all = cat_core::builtins();
    let duck = all.iter().find(|c| c.id == "duck").expect("应内置柯尔鸭").clone();
    assert!(matches!(duck.look, Look::Biped(_)));

    let mut settings = cat_settings::Settings::default();
    settings.selected = "duck".into();
    let mut scene = Scene::new(&duck, 1, &settings);
    scene.cat.jump(p2(0., 0.));
    let moving = MouseSample { p: p2(600., 0.), ..Default::default() };
    for _ in 0..8 {
        scene.step(1. / 60., &moving, options);
    }
    let skin_before = scene.skin_id;
    let pose_before = match &scene.body {
        Puppet::Biped(b) => b.pose,
        _ => panic!("柯尔鸭应使用两足身体"),
    };

    // 1. 正在使用柯尔鸭时安装包含新两足角色与新服装的内容包：不切换角色、不淡出闪烁、不重置姿态。
    let mut pack_duck = duck.clone();
    pack_duck.id = "pack-duck".into();
    pack_duck.name = "Pack Duck".into();
    if let Look::Biped(s) = &mut pack_duck.look {
        s.coat.fur = [0.98, 0.92, 0.62];
    }
    let mut chars = all.clone();
    chars.push(pack_duck.clone());
    let mut wardrobe = Wardrobe::builtin().clone();
    let mut pack_hat = wardrobe.in_slot(Slot::Head).next().unwrap().clone();
    pack_hat.id = "pack-duck-hat".into();
    wardrobe.overlay(pack_hat, true);

    let catalog = Arc::new(Catalog {
        version: cat_update::Version(1, 0, 0),
        characters: chars,
        wardrobe,
        ..Catalog::builtin()
    });
    scene.reload(Arc::clone(&catalog), &settings);
    assert_eq!(scene.character.id, "duck", "安装内容包后不应切换当前正在使用的柯尔鸭");
    assert_eq!(scene.alpha, 255, "柯尔鸭外观未变化时不应淡出或闪烁");
    assert!(scene.transition.is_none(), "不应触发淡入淡出过渡");
    assert_eq!(scene.skin_id, skin_before, "不应无故重建贴图标识");
    let pose_after = match &scene.body {
        Puppet::Biped(b) => b.pose,
        _ => panic!(),
    };
    assert_eq!(pose_after, pose_before, "安装内容包不应重置柯尔鸭动作姿态");

    // 2. 内容包里的新两足角色可正常选中、穿新装并绘制（图元数与面积均在预算内）。
    settings.selected = "pack-duck".into();
    let mut ext_outfit = Outfit::default();
    ext_outfit.set(Slot::Head, Some(Worn::new("pack-duck-hat")));
    settings.outfits.insert("pack-duck".into(), ext_outfit.to_json());
    let pack_scene = Scene::with_catalog(catalog.selected("pack-duck"), Some(Arc::clone(&catalog)), 2, &settings);
    assert_eq!(pack_scene.character.id, "pack-duck");
    let Drawing::Rig(r) = pack_scene.draw() else { panic!("两足内容包角色应走骨骼渲染") };
    assert!(!r.prims.is_empty() && r.prims.len() <= cat_core::quadruped::MAX_PRIMS);
    let view = cat_render::View { scale: 1., origin: [0.; 2], height: 220 };
    let size = wgpu::Extent3d { width: 240, height: 220, depth_or_array_layers: 1 };
    let [_, _, w, h] = cat_render::bounds(&r, view, size);
    assert!(f64::from(w * h) / (240. * 220.) <= 0.52);

    // 3. 若内容包确实更新了当前两足角色自身的外观，replace_look 走两足原地替换分支，淡出淡入且不跳姿。
    settings.selected = "duck".into();
    let mut updated_chars = all.clone();
    let duck_mut = updated_chars.iter_mut().find(|c| c.id == "duck").unwrap();
    if let Look::Biped(s) = &mut duck_mut.look {
        s.coat.fur = [0.95, 0.90, 0.70];
    }
    let updated_catalog = Arc::new(Catalog {
        version: cat_update::Version(1, 1, 0),
        characters: updated_chars,
        wardrobe: Wardrobe::builtin().clone(),
        ..Catalog::builtin()
    });
    scene.reload(updated_catalog, &settings);
    assert_eq!(scene.skin_id, skin_before, "刚触发更新时应先淡出再替换");
    let mut swapped_delta = None;
    for _ in 0..30 {
        let prev_skin = scene.skin_id;
        let prev_pose = match &scene.body {
            Puppet::Biped(b) => b.pose,
            _ => panic!(),
        };
        scene.step(1. / 60., &moving, options);
        if scene.skin_id != prev_skin {
            let next_pose = match &scene.body {
                Puppet::Biped(b) => b.pose,
                _ => panic!(),
            };
            swapped_delta = Some((next_pose.head.z - prev_pose.head.z).abs());
        }
    }
    assert_eq!(scene.alpha, 255);
    assert_eq!(scene.character.id, "duck");
    assert!(swapped_delta.expect("应完成外观替换") < 6.0, "两足原地替换不应跳姿");
    let _ = BUILTIN;
}

#[test]
fn reload_moves_plays_new_move_and_smoothly_finishes_removed_move() {
    use cat_update::content::Catalog;

    let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
    let all = cat_core::builtins();
    let settings = cat_settings::Settings::default();
    let mut scene = Scene::new(&all[0], 1, &settings);

    let mut pack_spin_v: serde_json::Value =
        serde_json::from_str(include_str!("../../core/moves/05-spin.json")).unwrap();
    pack_spin_v["id"] = "pack-spin".into();
    let pack_spin = cat_core::IdleMove::parse("pack-spin.json", &serde_json::to_vec(&pack_spin_v).unwrap()).unwrap();
    let mut moves_v1 = cat_core::MoveLibrary::builtin().clone();
    moves_v1.overlay(pack_spin.clone(), true);

    let v1 = Arc::new(Catalog {
        version: cat_update::Version(1, 0, 0),
        characters: all.clone(),
        wardrobe: Wardrobe::builtin().clone(),
        moves: moves_v1,
        ..Catalog::builtin()
    });
    scene.reload(v1, &settings);
    assert_eq!(scene.alpha, 255, "仅新增动作不应触发角色淡出闪烁");
    assert!(scene.cat.moves.get("pack-spin").is_some());

    // 触发播放新动作至中途，随后热替换为不包含该动作的内容包
    scene.cat.try_idle_move(pack_spin);
    for _ in 0..30 {
        scene.step(1. / 60., &MouseSample::default(), options);
    }
    assert_eq!(scene.cat.state.idle_move.as_ref().map(|m| m.id()), Some("pack-spin"));

    let v2 = Arc::new(Catalog {
        version: cat_update::Version(2, 0, 0),
        characters: all,
        wardrobe: Wardrobe::builtin().clone(),
        ..Catalog::builtin()
    });
    scene.reload(v2, &settings);
    assert_eq!(scene.cat.state.idle_move, None, "移除正在播放的动作应立即进入平滑收尾");
    for _ in 0..30 {
        scene.step(1. / 60., &MouseSample::default(), options);
        let _ = scene.draw();
    }
}

#[test]
fn character_voice_and_purr_are_data_driven_with_silent_default() {
    let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
    let mut silent = cat_core::builtins()[0].clone();
    silent.id = "silent-pet".into();
    silent.voice = None;
    silent.purr = None;

    // 没写 voice 时叫声不发声，不用猫叫代替
    let mut s = Scene::new(&silent, 1, &Default::default());
    s.cat.jump(p2(0., 0.));
    let meow_cue = s.step(0.016, &MouseSample { volume: Some(0.5), ..Default::default() }, options);
    assert_eq!(s.cat.state.act, Act::Meow);
    assert_eq!(meow_cue, None, "未配置 voice 的角色叫声应静音");

    // 没写 purr 时呼噜不发声，不用猫呼噜代替
    let mut s2 = Scene::new(&silent, 1, &Default::default());
    s2.cat.jump(p2(0., 0.));
    let mut purred = false;
    for x in [36, 0, 36, 0, 36, 0] {
        let cue = s2.step(0.02, &MouseSample { p: p2(x as f64, 0.), ..Default::default() }, options);
        if s2.cat.state.act == Act::Purr {
            purred = true;
            assert_eq!(cue, None, "未配置 purr 的角色呼噜应静音");
        }
    }
    assert!(purred);

    // 写了自定义 voice（如内容包声音）时原样返回该声音组 ID
    let mut custom = silent.clone();
    custom.voice = Some("pack-chirp".into());
    custom.purr = Some("purr".into());
    let mut s3 = Scene::new(&custom, 1, &Default::default());
    s3.cat.jump(p2(0., 0.));
    assert_eq!(
        s3.step(0.016, &MouseSample { volume: Some(0.6), ..Default::default() }, options).as_deref(),
        Some("pack-chirp")
    );
}

#[test]
fn reload_toys_plays_custom_toy_and_stops_cleanly_when_removed() {
    use cat_update::content::Catalog;
    let options = Options { display: crate::options::Display::Wgpu, follow: 24., follow_dragging: 40. };
    let bell_json = r#"{
      "schema_version": 1, "id": "pack-bell", "name": "小铃铛", "behavior": "bat", "speed": 1.1,
      "parts": [{ "type": "oval", "center": [0, 0], "radii": [8, 8], "halo": true, "fill": "F2C53D", "outline": true }]
    }"#;
    let bell = cat_core::ToySpec::parse("pack-bell.json", bell_json.as_bytes()).unwrap();
    let mut toys_v1 = cat_core::ToyLibrary::builtin().clone();
    toys_v1.overlay(bell, true);
    let v1 = Arc::new(Catalog { version: cat_update::Version(1, 0, 0), toys: toys_v1, ..Catalog::builtin() });

    let mut settings = cat_settings::Settings::default();
    settings.toy = cat_settings::Plaything::parse("pack-bell");
    assert!(needs_content_pack(&settings, &cat_core::builtins()));

    let mut scene = Scene::with_catalog(&cat_core::builtins()[0], Some(v1), 1, &settings);
    scene.cat.jump(p2(0., 0.));
    for _ in 0..320 {
        scene.step(0.05, &MouseSample::default(), options);
    }
    assert_eq!(scene.cat.state.act, Act::Play);
    assert_eq!(scene.cat.state.toy_spec.id(), "pack-bell");
    let toy_in = scene.toy().expect("应渲染新玩具");
    assert!(cat_effects::render_toy(&toy_in, cat_effects::RenderTarget::new(1.0)).non_empty_pixel_count() > 0);

    // 内容包移除 pack-bell 后热更新：立即平滑停玩，不崩溃，且保留存档值
    let v2 = Arc::new(Catalog { version: cat_update::Version(2, 0, 0), ..Catalog::builtin() });
    scene.reload(v2, &settings);
    assert_ne!(scene.cat.state.act, Act::Play);
    assert_eq!(settings.toy, cat_settings::Plaything::Custom("pack-bell".into()));
}
