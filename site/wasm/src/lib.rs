#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

use cat_core::{
    math::p2,
    quadruped::Rgb,
    Act, Ball, Body, Category, Character, Drawing, Follower, Gaze, HeadGroup, IdleMove, Look, MouseSample,
    MoveLibrary, Outfit, Puppet, Rng, Screen, Slot, State, Wardrobe, Worn, ORIGIN,
};
#[cfg(target_arch = "wasm32")]
use cat_render::WebRigRenderer;
use cat_render::View;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, OffscreenCanvas};

fn zh_character_name(c: &Character) -> &str {
    match c.id.as_str() {
        "midnight" => "黑猫",
        "marmalade" => "橘猫",
        "tuxedo" => "奶牛猫",
        "calico" => "三花猫",
        "siamese" => "暹罗猫",
        "smoke" => "灰猫",
        "fox" => "狐狸",
        "bunny" => "小兔",
        "bear" => "小熊",
        "puppy" => "小狗",
        "hamster" => "仓鼠",
        "shiba" => "柴犬",
        "corgi" => "柯基",
        "golden" => "金毛",
        "husky" => "哈士奇",
        "border-collie" => "边牧",
        "samoyed" => "萨摩耶",
        "frenchie" => "法斗",
        "poodle" => "泰迪",
        "duck" => "柯尔鸭",
        "sleepy-duck" => "困困鸭",
        _ => &c.name,
    }
}

struct DemoManifest {
    characters: Vec<String>,
    outfits: Vec<String>,
    sets: Vec<String>,
    coat_swatches: Vec<String>,
}

fn load_demo_manifest() -> DemoManifest {
    let v: Value = serde_json::from_str(include_str!("../../demo-manifest.json"))
        .expect("invalid site/demo-manifest.json");
    let strings = |key: &str| -> Vec<String> {
        v.get(key)
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
            .unwrap_or_default()
    };
    DemoManifest {
        characters: strings("characters"),
        outfits: strings("outfits"),
        sets: strings("sets"),
        coat_swatches: strings("coatSwatches"),
    }
}

fn rgb_to_hex(rgb: Rgb) -> String {
    let r = (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn parse_hex_rgb(s: &str) -> Option<Rgb> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([
        ((n >> 16) & 255) as f32 / 255.0,
        ((n >> 8) & 255) as f32 / 255.0,
        (n & 255) as f32 / 255.0,
    ])
}

fn slot_from_key(key: &str) -> Option<Slot> {
    Slot::ALL.into_iter().find(|s| s.key() == key)
}

fn head_group_key(g: HeadGroup) -> &'static str {
    match g {
        HeadGroup::Hat => "hat",
        HeadGroup::Hood => "hood",
        HeadGroup::Theme => "theme",
    }
}

fn footprint_key(f: &str) -> &'static str {
    match f {
        "cat" => "cat",
        "dog" => "dog",
        "fox" => "fox",
        "rabbit" => "rabbit",
        "bear" => "bear",
        "hamster" => "hamster",
        "web" => "web",
        _ => "dot",
    }
}

fn outfit_to_value(outfit: &Outfit) -> Value {
    let mut map = serde_json::Map::new();
    for slot in Slot::ALL {
        if let Some(w) = outfit.get(slot) {
            let colors: Vec<String> = w.colors.iter().copied().map(rgb_to_hex).collect();
            map.insert(
                slot.key().into(),
                json!({
                    "item": w.item,
                    "colors": colors,
                }),
            );
        }
    }
    Value::Object(map)
}

fn parse_outfit_json(raw: &str, wardrobe: &Wardrobe) -> Option<Outfit> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let obj = val.as_object()?;
    let mut out = Outfit::default();
    for (slot_key, entry) in obj {
        let Some(slot) = slot_from_key(slot_key) else { continue };
        let Some(e) = entry.as_object() else { continue };
        let Some(item) = e.get("item").and_then(Value::as_str) else { continue };
        let colors: Vec<Rgb> = e
            .get("colors")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|v| v.as_str().and_then(parse_hex_rgb)).collect())
            .unwrap_or_default();
        out.set(slot, Some(Worn { item: item.to_owned(), colors }));
    }
    out.sanitize(wardrobe);
    Some(out)
}

fn parse_coat_json(raw: &str) -> Vec<(String, Rgb)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(trimmed) else {
        return Vec::new();
    };
    obj.into_iter()
        .filter_map(|(k, v)| Some((k, parse_hex_rgb(v.as_str()?)?)))
        .collect()
}

/// 暴露给网页的真实角色、服装、套装、动作与统计信息：
/// - 总数（character_count / outfit_count / set_count / idle_move_count / act_count）动态读取自完整 `cat-core`；
/// - 网页体验区可交互名单严格按 `site/demo-manifest.json` 精简过滤，不打包未入选的动物与服装。
#[wasm_bindgen]
pub fn catalog_json() -> String {
    let chars = cat_core::builtins();
    let wardrobe = Wardrobe::builtin();
    let sets = cat_core::builtin_sets();
    let moves = MoveLibrary::builtin();
    let demo = load_demo_manifest();

    let categories: Vec<_> = Category::ALL
        .iter()
        .map(|cat| {
            json!({
                "key": cat.key(),
                "name": cat.name(),
            })
        })
        .collect();

    let characters: Vec<_> = demo
        .characters
        .iter()
        .filter_map(|cid| chars.iter().find(|c| &c.id == cid))
        .map(|c| {
            let color_slots: Vec<_> = c
                .color_slots()
                .into_iter()
                .map(|slot| {
                    json!({
                        "key": slot.key,
                        "label": slot.label,
                        "default": rgb_to_hex(slot.default),
                    })
                })
                .collect();
            let footprint = match &c.look {
                Look::Quadruped(q) => footprint_key(&q.footprint),
                Look::Biped(b) => footprint_key(&b.footprint),
                Look::Picture(_) => "dot",
            };
            let dressable = match &c.look {
                Look::Quadruped(_) | Look::Biped(_) => true,
                Look::Picture(_) => false,
            };
            json!({
                "id": c.id,
                "name": c.name,
                "zh_name": zh_character_name(c),
                "category": c.category.key(),
                "category_name": c.category.name(),
                "word": c.word,
                "dressable": dressable,
                "footprint": footprint,
                "default_outfit": outfit_to_value(&c.outfit),
                "color_slots": color_slots,
            })
        })
        .collect();

    let outfits: Vec<_> = demo
        .outfits
        .iter()
        .filter_map(|gid| wardrobe.get(gid))
        .map(|g| {
            let colors: Vec<String> = g.colors.iter().copied().map(rgb_to_hex).collect();
            let requires = g.requires.as_ref().map(|r| {
                json!({
                    "slot": r.slot.key(),
                    "default": r.default,
                })
            });
            json!({
                "id": g.id,
                "name": g.name,
                "slot": g.slot.key(),
                "group": head_group_key(g.group),
                "hides_ears": g.hides_ears,
                "uses_extras": g.uses_extras(),
                "requires": requires,
                "colors": colors,
            })
        })
        .collect();

    let sets_json: Vec<_> = sets
        .iter()
        .filter(|s| demo.sets.iter().any(|id| id == &s.id))
        .map(|s| {
            json!({
                "id": s.id,
                "name": s.name,
                "outfit": outfit_to_value(&s.outfit),
            })
        })
        .collect();

    let idle_moves: Vec<_> = moves
        .items()
        .iter()
        .map(|m| {
            json!({
                "id": m.id(),
                "name": m.name(),
                "group": m.group().key(),
                "duration": m.duration(),
            })
        })
        .collect();

    let slots: Vec<&str> = Slot::ALL.iter().map(|s| s.key()).collect();

    json!({
        "character_count": chars.len(),
        "outfit_count": wardrobe.items().len(),
        "set_count": sets.len(),
        "idle_move_count": moves.items().len(),
        "act_count": Act::ALL.len(),
        "demo_character_count": characters.len(),
        "demo_outfit_count": outfits.len(),
        "coat_swatches": demo.coat_swatches,
        "categories": categories,
        "slots": slots,
        "characters": characters,
        "outfits": outfits,
        "sets": sets_json,
        "idle_moves": idle_moves,
    })
    .to_string()
}

fn outfit_needs_extras(outfit: &Outfit, wardrobe: &Wardrobe) -> bool {
    Slot::ALL
        .into_iter()
        .any(|slot| outfit.get(slot).and_then(|w| wardrobe.get(&w.item)).is_some_and(|g| g.uses_extras()))
}

#[derive(Clone, Debug, PartialEq)]
struct Appearance {
    character_id: String,
    outfit: Outfit,
    coat: Vec<(String, Rgb)>,
}

impl Appearance {
    fn from_character(c: &Character) -> Self {
        Self { character_id: c.id.clone(), outfit: c.outfit.clone(), coat: Vec::new() }
    }

    fn needs_extras(&self) -> bool {
        outfit_needs_extras(&self.outfit, Wardrobe::builtin())
    }

    fn apply_to_puppet(&self, puppet: &mut Puppet, c: &Character, state: &State, snap: bool) {
        let wardrobe = Wardrobe::builtin();
        puppet.replace_look(c, wardrobe, 1.0, None, &self.outfit, state);
        puppet.set_coat(self.coat.iter().map(|(k, v)| (k.as_str(), *v)));
        if snap {
            puppet.snap(state);
        }
    }
}

#[derive(Clone, Debug)]
struct FootprintEvent {
    x: f32,
    y: f32,
    angle: f32,
    shape: &'static str,
    scale: f32,
    source: &'static str,
}

#[derive(Default)]
struct StepTracker {
    last: Option<[f32; 2]>,
    airborne: [bool; 4],
}

impl StepTracker {
    fn reset(&mut self) {
        self.last = None;
        self.airborne = [false; 4];
    }

    #[allow(clippy::too_many_arguments)]
    fn sample(
        &mut self,
        puppet: &Puppet,
        state: &State,
        feet_css_x: f32,
        feet_css_y: f32,
        scale: f32,
        source: &'static str,
        out: &mut Vec<FootprintEvent>,
    ) {
        if !matches!(state.act, Act::Walk | Act::Run) {
            self.reset();
            return;
        }
        let Some([lx, ly]) = self.last.replace([feet_css_x, feet_css_y]) else {
            return;
        };
        let dx = feet_css_x - lx;
        let dy = feet_css_y - ly;
        let dist = dx.hypot(dy) / scale.max(0.1);
        if dist > 140.0 || dist < 0.05 {
            return;
        }
        let angle = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
        match puppet {
            Puppet::Quadruped(q) => {
                for (i, [cx, cy, h]) in q.contacts(state).into_iter().enumerate() {
                    if h > 2.0 {
                        self.airborne[i] = true;
                    }
                    if h <= 0.65 && std::mem::take(&mut self.airborne[i]) {
                        let shape = match q.footwear.as_deref() {
                            Some("sneakers") => "sole0",
                            Some("rain-boots") => "sole1",
                            Some(_) => "sole2",
                            None => match q.spec.footprint.as_str() {
                                "rabbit" => {
                                    if i >= 2 {
                                        "bunny_rear"
                                    } else {
                                        "bunny_front"
                                    }
                                }
                                other => footprint_key(other),
                            },
                        };
                        out.push(FootprintEvent {
                            x: feet_css_x + cx * scale,
                            y: feet_css_y - cy * scale,
                            angle,
                            shape,
                            scale,
                            source,
                        });
                    }
                }
            }
            Puppet::Biped(b) => {
                for (i, [cx, cy, h]) in b.contacts(state).into_iter().enumerate() {
                    if h > 2.0 {
                        self.airborne[i] = true;
                    }
                    if h <= 0.65 && std::mem::take(&mut self.airborne[i]) {
                        let shape = match b.footwear.as_deref() {
                            Some("sneakers") => "sole0",
                            Some("rain-boots") => "sole1",
                            Some(_) => "sole2",
                            None => footprint_key(&b.spec.footprint),
                        };
                        out.push(FootprintEvent {
                            x: feet_css_x + cx * scale,
                            y: feet_css_y - cy * scale,
                            angle,
                            shape,
                            scale,
                            source,
                        });
                    }
                }
            }
            Puppet::Picture(..) => {}
        }
    }
}

/// 轻量毛线球物理（参数对齐 `crates/effects/src/yarn.rs`），不增加 WASM 体积。
#[derive(Clone, Debug)]
struct WebYarn {
    present: bool,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    spin: f64,
    grabbed: bool,
    last_cursor: Option<(f64, f64)>,
}

impl Default for WebYarn {
    fn default() -> Self {
        Self { present: false, x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, spin: 0.0, grabbed: false, last_cursor: None }
    }
}

impl WebYarn {
    const RADIUS: f64 = 17.0;
    const HIT_RADIUS: f64 = 24.0;
    const DAMPING: f64 = 1.5;
    const RESTITUTION: f64 = 0.7;

    fn toss(&mut self, x: f64, y: f64, seed: u64) {
        let mut rng = Rng::new(seed ^ 0x9E37_79B9_7F4A_7C15);
        let dir = if rng.range(0.0, 1.0) < 0.5 { 1.0 } else { -1.0 };
        self.present = true;
        self.x = x;
        self.y = y;
        self.vx = rng.range(260.0, 440.0) * dir;
        self.vy = rng.range(-160.0, 160.0);
        self.grabbed = false;
        self.last_cursor = None;
    }

    fn remove(&mut self) {
        self.present = false;
        self.grabbed = false;
        self.vx = 0.0;
        self.vy = 0.0;
    }

    fn hit(&mut self, vx: f64, vy: f64) {
        if self.present && !self.grabbed && vx.is_finite() && vy.is_finite() {
            self.vx = vx;
            self.vy = vy;
        }
    }

    fn step(
        &mut self,
        dt: f64,
        cx: f64,
        cy: f64,
        held: bool,
        just_pressed: bool,
        area: Screen,
    ) {
        if !self.present || dt <= 0.0 {
            return;
        }
        let r = Self::RADIUS;
        let (prev_x, prev_y) = self.last_cursor.unwrap_or((cx, cy));
        let px = (cx - prev_x) / dt;
        let py = (cy - prev_y) / dt;
        self.last_cursor = Some((cx, cy));

        if !self.grabbed && just_pressed && held && (cx - self.x).hypot(cy - self.y) < Self::HIT_RADIUS {
            self.grabbed = true;
            self.vx = 0.0;
            self.vy = 0.0;
        }

        if self.grabbed {
            if held {
                let blend = 1.0 - (-25.85 * dt).exp();
                self.vx += (px - self.vx) * blend;
                self.vy += (py - self.vy) * blend;
                let nx = cx.clamp(area.min.x + r, (area.max.x - r).max(area.min.x + r));
                let ny = cy.clamp(area.min.y + r, (area.max.y - r).max(area.min.y + r));
                self.spin += (nx - self.x) / r;
                self.x = nx;
                self.y = ny;
                return;
            }
            self.grabbed = false;
            let spd = self.vx.hypot(self.vy);
            if spd > 1200.0 {
                let k = 1200.0 / spd;
                self.vx *= k;
                self.vy *= k;
            }
        } else {
            let cursor_speed = px.hypot(py);
            if !held && cursor_speed > 360.0 {
                let ox = self.x - cx;
                let oy = self.y - cy;
                let d = ox.hypot(oy);
                if d < r + 8.0 {
                    let n = d.max(1.0);
                    let push = 620.0_f64.min(cursor_speed * 0.45);
                    self.vx = ox / n * push * 0.4 + px / cursor_speed * push;
                    self.vy = oy / n * push * 0.4 + py / cursor_speed * push;
                }
            }
        }

        let decay = (-Self::DAMPING * dt).exp();
        let integral = (1.0 - decay) / Self::DAMPING;
        let dx = self.vx * integral;
        let dy = self.vy * integral;
        self.x += dx;
        self.y += dy;
        self.spin += dx / r;
        self.vx *= decay;
        self.vy *= decay;

        let lo_x = area.min.x + r;
        let hi_x = area.max.x - r;
        if lo_x <= hi_x {
            if self.x < lo_x {
                self.x = lo_x;
                self.vx = self.vx.abs() * Self::RESTITUTION;
            } else if self.x > hi_x {
                self.x = hi_x;
                self.vx = -self.vx.abs() * Self::RESTITUTION;
            }
        }
        let lo_y = area.min.y + r;
        let hi_y = area.max.y - r;
        if lo_y <= hi_y {
            if self.y < lo_y {
                self.y = lo_y;
                self.vy = self.vy.abs() * Self::RESTITUTION;
            } else if self.y > hi_y {
                self.y = hi_y;
                self.vy = -self.vy.abs() * Self::RESTITUTION;
            }
        }
        if self.vx.hypot(self.vy) < 3.0 {
            self.vx = 0.0;
            self.vy = 0.0;
        }
    }
}

struct StagePet {
    appearance: Appearance,
    desired: Appearance,
    puppet: Puppet,
    state: State,
    rng: Rng,
    idle_move: Option<IdleMove>,
    transition_yaw: f32,
    transition_hop: f32,
    base_heading: f32,
    scroll_walk_active: bool,
    scroll_walk_phase: f32,
    patrol_active: bool,
    patrol_time: f32,
    patrol_offset_x: f32,
    patrol_offset_y: f32,
    steps: StepTracker,
    time: f32,
    first_frame_pending: bool,
}

impl StagePet {
    fn new(c: &Character) -> Self {
        let mut state = State::default();
        state.heading = -1.12;
        state.play(Act::Idle, false);
        let mut puppet = Puppet::new(c);
        puppet.snap(&state);
        let initial = Appearance::from_character(c);
        Self {
            appearance: initial.clone(),
            desired: initial,
            puppet,
            state,
            rng: Rng::new(0xD35C_9A01),
            idle_move: MoveLibrary::builtin().get("sway").cloned(),
            transition_yaw: 0.0,
            transition_hop: 0.0,
            base_heading: -1.12,
            scroll_walk_active: false,
            scroll_walk_phase: 0.0,
            patrol_active: false,
            patrol_time: 0.0,
            patrol_offset_x: 0.0,
            patrol_offset_y: 0.0,
            steps: StepTracker::default(),
            time: 0.0,
            first_frame_pending: true,
        }
    }

    fn apply_appearance(&mut self, next: Appearance, c: &Character, keep_heading: f32, extras_ready: bool) -> bool {
        self.desired = next.clone();
        if next.needs_extras() && !extras_ready {
            // 扩展着色器尚未就绪：保持上一套可安全绘制的装扮，绝不缺件或闪烁。
            return true;
        }
        self.apply_active(next, c, keep_heading);
        false
    }

    fn apply_active(&mut self, next: Appearance, c: &Character, keep_heading: f32) {
        if self.appearance == next {
            return;
        }
        let same_char = self.appearance.character_id == next.character_id;
        self.appearance = next;
        if same_char {
            self.appearance.apply_to_puppet(&mut self.puppet, c, &self.state, false);
        } else {
            self.puppet = Puppet::new(c);
            self.state.heading = keep_heading;
            self.appearance.apply_to_puppet(&mut self.puppet, c, &self.state, true);
        }
    }
}

struct CursorPet {
    appearance: Appearance,
    desired: Appearance,
    follower: Follower,
    puppet: Puppet,
    steps: StepTracker,
    initialized: bool,
    switch_pulse: f32,
}

impl CursorPet {
    fn new(c: &Character) -> Self {
        let mut follower = Follower::new(c.anchor, 0xCA70_5056);
        follower.size = 0.62;
        follower.allow_sleep = true;
        follower.idle_moves = true;
        follower.bat_cursor = true;
        let mut puppet = Puppet::new(c);
        puppet.snap(&follower.state);
        let initial = Appearance::from_character(c);
        Self {
            appearance: initial.clone(),
            desired: initial,
            follower,
            puppet,
            steps: StepTracker::default(),
            initialized: false,
            switch_pulse: 0.0,
        }
    }

    /// 切换动物、服装或毛色，完整保留位置、速度与跟随状态，绝不打断追光标。
    fn apply_appearance(&mut self, next: &Appearance, c: &Character, in_scroll_arc: bool, extras_ready: bool) -> bool {
        self.desired = next.clone();
        if next.needs_extras() && !extras_ready {
            return true;
        }
        self.apply_active(next, c, in_scroll_arc);
        false
    }

    fn apply_active(&mut self, next: &Appearance, c: &Character, in_scroll_arc: bool) {
        if &self.appearance == next {
            return;
        }
        let char_changed = self.appearance.character_id != next.character_id;
        self.appearance = next.clone();
        self.follower.anchor = c.anchor;
        self.appearance.apply_to_puppet(&mut self.puppet, c, &self.follower.state, char_changed);
        if char_changed && !in_scroll_arc {
            self.switch_pulse = 1.0;
        }
    }
}

struct PlaygroundPet {
    appearance: Appearance,
    desired: Appearance,
    follower: Follower,
    puppet: Puppet,
    yarn: WebYarn,
    steps: StepTracker,
    visible: bool,
    /// Arena 盒在视口中的 CSS 坐标：left, top, width, height。
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    scale: f32,
    /// Arena 本地指针（x 向右，y 向上，原点在 arena 左下角）。
    ptr_x: f64,
    ptr_y: f64,
    ptr_down: bool,
    ptr_clicks: u32,
    ptr_just_pressed: bool,
    customized: bool,
}

impl PlaygroundPet {
    fn new(c: &Character) -> Self {
        let mut follower = Follower::new(c.anchor, 0xD35C_01A7);
        follower.size = 1.25;
        follower.allow_sleep = false;
        follower.idle_moves = true;
        follower.bat_cursor = false;
        follower.set_home(Some(p2(240.0, 115.0)));
        let mut puppet = Puppet::new(c);
        puppet.snap(&follower.state);
        let initial = Appearance::from_character(c);
        Self {
            appearance: initial.clone(),
            desired: initial,
            follower,
            puppet,
            yarn: WebYarn::default(),
            steps: StepTracker::default(),
            visible: false,
            left: 0.0,
            top: 0.0,
            width: 480.0,
            height: 360.0,
            scale: 1.25,
            ptr_x: 240.0,
            ptr_y: 180.0,
            ptr_down: false,
            ptr_clicks: 0,
            ptr_just_pressed: false,
            customized: false,
        }
    }

    fn area(&self) -> Screen {
        Screen {
            min: p2(28.0, 26.0),
            max: p2((self.width as f64 - 28.0).max(80.0), (self.height as f64 - 28.0).max(80.0)),
        }
    }

    fn apply_appearance(&mut self, next: Appearance, c: &Character, extras_ready: bool) -> bool {
        self.desired = next.clone();
        if next.needs_extras() && !extras_ready {
            return true;
        }
        self.apply_active(next, c);
        false
    }

    fn apply_active(&mut self, next: Appearance, c: &Character) {
        if self.appearance == next {
            return;
        }
        let char_changed = self.appearance.character_id != next.character_id;
        self.appearance = next;
        self.follower.anchor = c.anchor;
        self.appearance.apply_to_puppet(&mut self.puppet, c, &self.follower.state, char_changed);
    }

    fn state_json(&self) -> Value {
        let coat_map: serde_json::Map<String, Value> = self
            .desired
            .coat
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(rgb_to_hex(*v))))
            .collect();
        let food = self.follower.food().map(|f| {
            let eating_t = if self.follower.state.act == Act::Eat { Some(self.follower.state.t) } else { None };
            json!({
                "present": true,
                "x": f.pos.x,
                "y": self.height as f64 - f.pos.y,
                "age": f.age,
                "eating_t": eating_t,
            })
        });
        json!({
            "character": self.desired.character_id,
            "outfit": outfit_to_value(&self.desired.outfit),
            "coat": Value::Object(coat_map),
            "ball": {
                "present": self.yarn.present,
                "x": self.yarn.x,
                "y": self.height as f64 - self.yarn.y,
                "spin": self.yarn.spin,
                "grabbed": self.yarn.grabbed,
            },
            "food": food.unwrap_or_else(|| json!({ "present": false })),
            "pet": {
                "x": self.follower.pos.x,
                "y": self.height as f64 - self.follower.pos.y,
                "act": format!("{:?}", self.follower.state.act),
            }
        })
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn precompile_extras_offscreen(canvas: OffscreenCanvas) -> Result<f64, JsValue> {
    let (_instance, surface, adapter) = DeskPawEngine::pick_adapter_offscreen(&canvas)
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
    let (device, _queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("deskpaw-extras-precompile"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        })
        .await
        .map_err(|e| JsValue::from_str(&format!("无法打开预编译设备：{e}")))?;
    let caps = surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| matches!(f, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm))
        .or_else(|| caps.formats.first().copied())
        .ok_or_else(|| JsValue::from_str("画布没有可用像素格式"))?;
    let t0 = js_sys::Date::now();
    WebRigRenderer::precompile_extras_only(&device, format);
    let elapsed = (js_sys::Date::now() - t0).max(0.0);
    Ok(elapsed)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub struct DeskPawEngine {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: WebRigRenderer,
    backend_name: String,
    shader_compile_ms: f64,
    extras_compile_ms: Option<f64>,
    extras_requested: bool,
    characters: Vec<Character>,
    stage: StagePet,
    cursor: CursorPet,
    playground: PlaygroundPet,
    playground_owns_cursor: bool,
    cursor_footprints_enabled: bool,
    footprints: Vec<FootprintEvent>,
    css_w: f32,
    css_h: f32,
    dpr: f32,
    stage_visible: bool,
    stage_cx: f32,
    stage_feet_y: f32,
    stage_scale: f32,
    stage_clip_top: f32,
    cursor_enabled: bool,
    pointer_x: f32,
    pointer_y: f32,
    left_down: bool,
    right_down: bool,
    left_clicks: u32,
    right_clicks: u32,
    scroll_accum: f64,
    over_text: bool,
    reduced_motion: bool,
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
impl DeskPawEngine {
    /// 初始化单个共享 WebGL2 / WebGPU 上下文（主线程兜底路径），只编译基础管线。
    #[wasm_bindgen]
    pub async fn create(canvas: HtmlCanvasElement) -> Result<DeskPawEngine, JsValue> {
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);
        let (instance, surface, adapter) = Self::pick_adapter_html(&canvas)
            .await
            .map_err(|e| JsValue::from_str(&e))?;
        Self::finish_create(instance, surface, adapter, width, height).await
    }

    /// 在 Web Worker 的 OffscreenCanvas 上初始化引擎，主线程零渲染负担。
    #[wasm_bindgen]
    pub async fn create_offscreen(canvas: OffscreenCanvas) -> Result<DeskPawEngine, JsValue> {
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);
        let (instance, surface, adapter) = Self::pick_adapter_offscreen(&canvas)
            .await
            .map_err(|e| JsValue::from_str(&e))?;
        Self::finish_create(instance, surface, adapter, width, height).await
    }

    async fn finish_create(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        adapter: wgpu::Adapter,
        width: u32,
        height: u32,
    ) -> Result<DeskPawEngine, JsValue> {
        let characters = cat_core::builtins();
        if characters.is_empty() {
            return Err(JsValue::from_str("没有找到内置角色"));
        }

        let info = adapter.get_info();
        let backend_name = format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type);

        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("deskpaw-web"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await
            .map_err(|e| JsValue::from_str(&format!("无法打开图形设备：{e}")))?;

        device.on_uncaptured_error(std::sync::Arc::new(|err| {
            web_sys::console::error_1(&JsValue::from_str(&format!("WGPU ERROR: {err}")));
        }));

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm))
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| JsValue::from_str("画布没有可用像素格式"))?;

        let alpha_mode = [
            wgpu::CompositeAlphaMode::PreMultiplied,
            wgpu::CompositeAlphaMode::Auto,
            wgpu::CompositeAlphaMode::Inherit,
        ]
        .into_iter()
        .find(|m| caps.alpha_modes.contains(m))
        .unwrap_or(caps.alpha_modes[0]);

        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes[0]
        };

        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or_else(|| JsValue::from_str("画布不支持默认配置"))?;
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        config.format = format;
        config.present_mode = present_mode;
        config.alpha_mode = alpha_mode;
        config.view_formats = vec![];
        config.desired_maximum_frame_latency = 2;
        surface.configure(&device, &config);

        let t0 = js_sys::Date::now();
        let renderer = WebRigRenderer::new(&device, &queue, format);
        let shader_compile_ms = (js_sys::Date::now() - t0).max(0.0);

        let initial = characters.iter().find(|c| c.id == "marmalade").unwrap_or(&characters[0]);
        let stage = StagePet::new(initial);
        let cursor = CursorPet::new(initial);
        let playground = PlaygroundPet::new(initial);
        let _ = instance;

        Ok(DeskPawEngine {
            surface,
            config,
            device,
            queue,
            renderer,
            backend_name,
            shader_compile_ms,
            extras_compile_ms: None,
            extras_requested: false,
            characters,
            stage,
            cursor,
            playground,
            playground_owns_cursor: false,
            cursor_footprints_enabled: false,
            footprints: Vec::new(),
            css_w: width as f32,
            css_h: height as f32,
            dpr: 1.0,
            stage_visible: true,
            stage_cx: width as f32 * 0.5,
            stage_feet_y: height as f32 * 0.62,
            stage_scale: 1.4,
            stage_clip_top: 0.0,
            cursor_enabled: true,
            pointer_x: width as f32 * 0.5,
            pointer_y: height as f32 * 0.5,
            left_down: false,
            right_down: false,
            left_clicks: 0,
            right_clicks: 0,
            scroll_accum: 0.0,
            over_text: false,
            reduced_motion: false,
        })
    }

    async fn pick_adapter_html(
        canvas: &HtmlCanvasElement,
    ) -> Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter), String> {
        let mut errors = Vec::new();
        for (label, backends) in [("WebGL2", wgpu::Backends::GL), ("WebGPU", wgpu::Backends::BROWSER_WEBGPU)] {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let target = wgpu::SurfaceTarget::Canvas(canvas.clone());
            let surface = match instance.create_surface(target) {
                Ok(s) => s,
                Err(e) => {
                    errors.push(format!("{label} 创建画布失败: {e}"));
                    continue;
                }
            };
            match instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    force_fallback_adapter: false,
                    compatible_surface: Some(&surface),
                    ..Default::default()
                })
                .await
            {
                Ok(adapter) => return Ok((instance, surface, adapter)),
                Err(e) => errors.push(format!("{label} 找不到适配器: {e}")),
            }
        }
        Err(errors.join("；"))
    }

    async fn pick_adapter_offscreen(
        canvas: &OffscreenCanvas,
    ) -> Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter), String> {
        let mut errors = Vec::new();
        for (label, backends) in [("WebGL2", wgpu::Backends::GL), ("WebGPU", wgpu::Backends::BROWSER_WEBGPU)] {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let target = wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone());
            let surface = match instance.create_surface(target) {
                Ok(s) => s,
                Err(e) => {
                    errors.push(format!("{label} 创建离屏画布失败: {e}"));
                    continue;
                }
            };
            match instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    force_fallback_adapter: false,
                    compatible_surface: Some(&surface),
                    ..Default::default()
                })
                .await
            {
                Ok(adapter) => return Ok((instance, surface, adapter)),
                Err(e) => errors.push(format!("{label} 找不到适配器: {e}")),
            }
        }
        Err(errors.join("；"))
    }

    fn find_char(&self, id: &str) -> Option<&Character> {
        self.characters.iter().find(|c| c.id == id)
    }

    #[wasm_bindgen]
    pub fn backend_info(&self) -> String {
        self.backend_name.clone()
    }

    #[wasm_bindgen]
    pub fn shader_compile_ms(&self) -> f64 {
        self.shader_compile_ms
    }

    #[wasm_bindgen]
    pub fn extras_pipeline_created(&self) -> bool {
        self.renderer.extras_pipeline_created()
    }

    /// 是否有待换上的扩展装扮正在等待编译。
    #[wasm_bindgen]
    pub fn needs_extras_compile(&self) -> bool {
        self.extras_requested && !self.renderer.extras_pipeline_created()
    }

    /// 编译（或从浏览器缓存命中）扩展管线，并平滑把所有挂起的装扮切换到位。
    #[wasm_bindgen]
    pub fn compile_extras_now(&mut self) -> f64 {
        let t0 = js_sys::Date::now();
        self.renderer.compile_extras();
        let ms = (js_sys::Date::now() - t0).max(0.0);
        if self.extras_compile_ms.is_none() {
            self.extras_compile_ms = Some(ms);
        }
        self.extras_requested = false;

        let stage_desired = self.stage.desired.clone();
        if let Some(c) = self.find_char(&stage_desired.character_id).cloned() {
            let keep_heading = (self.stage.base_heading + self.stage.transition_yaw)
                .clamp(-std::f32::consts::PI + 0.24, -0.24);
            self.stage.apply_active(stage_desired, &c, keep_heading);
        }
        let cursor_desired = self.cursor.desired.clone();
        if let Some(c) = self.find_char(&cursor_desired.character_id).cloned() {
            self.cursor.apply_active(&cursor_desired, &c, false);
        }
        let pg_desired = self.playground.desired.clone();
        if let Some(c) = self.find_char(&pg_desired.character_id).cloned() {
            self.playground.apply_active(pg_desired, &c);
        }
        ms
    }

    /// 画面上没有任何宠物可见时清空画布一次，随后停帧省电。
    #[wasm_bindgen]
    pub fn clear_canvas(&mut self) {
        if let wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) =
            self.surface.get_current_texture()
        {
            let target = frame.texture.create_view(&Default::default());
            self.renderer.clear(&target);
            self.queue.present(frame);
        }
    }

    #[wasm_bindgen]
    pub fn resize(&mut self, css_w: f32, css_h: f32, dpr: f32) {
        let dpr = dpr.clamp(0.45, 2.0);
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);
        let pw = ((css_w.max(1.0) * dpr).round() as u32).clamp(1, max_dim);
        let ph = ((css_h.max(1.0) * dpr).round() as u32).clamp(1, max_dim);
        self.css_w = css_w.max(1.0);
        self.css_h = css_h.max(1.0);
        self.dpr = pw as f32 / self.css_w;
        if self.config.width != pw || self.config.height != ph {
            self.config.width = pw;
            self.config.height = ph;
            self.surface.configure(&self.device, &self.config);
        }
    }

    #[wasm_bindgen]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    #[wasm_bindgen]
    pub fn set_cursor_enabled(&mut self, enabled: bool) {
        self.cursor_enabled = enabled;
    }

    #[wasm_bindgen]
    pub fn set_cursor_footprints(&mut self, enabled: bool) {
        self.cursor_footprints_enabled = enabled;
        if !enabled {
            self.cursor.steps.reset();
        }
    }

    #[wasm_bindgen]
    pub fn set_stage_layout(&mut self, visible: bool, cx: f32, feet_y: f32, scale: f32, clip_top: f32) {
        self.stage_visible = visible;
        self.stage_cx = cx;
        self.stage_feet_y = feet_y;
        self.stage_scale = scale.clamp(0.3, 4.5);
        self.stage_clip_top = clip_top.max(0.0);
    }

    #[wasm_bindgen]
    pub fn set_stage_walk(&mut self, active: bool, walk_phase: f32) {
        self.stage.scroll_walk_active = active;
        self.stage.scroll_walk_phase = walk_phase.rem_euclid(1.0);
    }

    /// 动作章节“脚印漫步”循环走动模式。
    #[wasm_bindgen]
    pub fn set_stage_patrol(&mut self, active: bool) {
        if self.stage.patrol_active != active {
            self.stage.patrol_active = active;
            if !active {
                self.stage.patrol_offset_x = 0.0;
                self.stage.patrol_offset_y = 0.0;
                self.stage.steps.reset();
            }
        }
    }

    /// 切换舞台当前动物、服饰、毛色与过渡参数，并自动同步给光标宠物（非体验区接管时）。
    #[wasm_bindgen]
    #[allow(clippy::too_many_arguments)]
    pub fn set_showcase_state(
        &mut self,
        character_id: &str,
        idle_move_id: &str,
        transition_yaw: f32,
        transition_hop: f32,
        base_heading: f32,
        outfit_json: &str,
        coat_json: &str,
    ) -> bool {
        let Some(c) = self.find_char(character_id).cloned() else {
            return false;
        };
        let wardrobe = Wardrobe::builtin();
        let outfit = parse_outfit_json(outfit_json, wardrobe).unwrap_or_else(|| c.outfit.clone());
        let coat = parse_coat_json(coat_json);
        let appearance = Appearance { character_id: c.id.clone(), outfit, coat };

        let target_heading = (base_heading + transition_yaw).clamp(-std::f32::consts::PI + 0.24, -0.24);
        let in_scroll_arc = transition_hop > 0.05;
        let extras_ready = self.renderer.extras_pipeline_created();
        if self.stage.apply_appearance(appearance.clone(), &c, target_heading, extras_ready) {
            self.extras_requested = true;
        }
        if !self.playground_owns_cursor
            && self.cursor.apply_appearance(&appearance, &c, in_scroll_arc, extras_ready)
        {
            self.extras_requested = true;
        }
        self.stage.idle_move = MoveLibrary::builtin().get(idle_move_id).cloned();
        self.stage.transition_yaw = transition_yaw;
        self.stage.transition_hop = transition_hop.clamp(0.0, 1.0);
        self.stage.base_heading = base_heading;
        true
    }

    #[wasm_bindgen]
    pub fn trigger_stage_hop(&mut self) {
        self.stage.state.play(Act::Idle, true);
        self.stage.state.idle_move = MoveLibrary::builtin().get("hop").cloned();
    }

    // ─── PLAYGROUND CONTROLS ────────────────────────────────────────────────

    #[wasm_bindgen]
    pub fn set_playground_layout(&mut self, visible: bool, left: f32, top: f32, width: f32, height: f32, scale: f32) {
        let w = width.max(120.0);
        let h = height.max(120.0);
        let size_changed = (self.playground.width - w).abs() > 2.0 || (self.playground.height - h).abs() > 2.0;
        self.playground.visible = visible;
        self.playground.left = left;
        self.playground.top = top;
        self.playground.width = w;
        self.playground.height = h;
        self.playground.scale = scale.clamp(0.55, 2.6);
        self.playground.follower.size = f64::from(self.playground.scale);
        if size_changed || self.playground.follower.home().is_none() {
            let home = p2(f64::from(w) * 0.5, f64::from(h) * 0.34);
            self.playground.follower.set_home(Some(home));
        }
    }

    #[wasm_bindgen]
    pub fn set_playground_owns_cursor(&mut self, owns: bool) {
        if self.playground_owns_cursor == owns {
            return;
        }
        self.playground_owns_cursor = owns;
        let extras_ready = self.renderer.extras_pipeline_created();
        if owns {
            if !self.playground.customized {
                let app = self.stage.desired.clone();
                if let Some(c) = self.find_char(&app.character_id).cloned() {
                    if self.playground.apply_appearance(app, &c, extras_ready) {
                        self.extras_requested = true;
                    }
                }
            }
            self.sync_cursor_to_playground();
        } else if let Some(c) = self.find_char(&self.stage.desired.character_id).cloned() {
            if self.cursor.apply_appearance(&self.stage.desired, &c, false, extras_ready) {
                self.extras_requested = true;
            }
        }
    }

    fn sync_cursor_to_playground(&mut self) {
        let extras_ready = self.renderer.extras_pipeline_created();
        if let Some(c) = self.find_char(&self.playground.desired.character_id).cloned() {
            if self.cursor.apply_appearance(&self.playground.desired, &c, false, extras_ready) {
                self.extras_requested = true;
            }
        }
    }

    fn apply_playground_appearance(&mut self, next: Appearance) {
        let extras_ready = self.renderer.extras_pipeline_created();
        if let Some(c) = self.find_char(&next.character_id).cloned() {
            if self.playground.apply_appearance(next, &c, extras_ready) {
                self.extras_requested = true;
            }
            self.sync_cursor_to_playground();
        }
    }

    #[wasm_bindgen]
    pub fn playground_state_json(&self) -> String {
        self.playground.state_json().to_string()
    }

    #[wasm_bindgen]
    pub fn playground_set_character(&mut self, character_id: &str) -> String {
        if let Some(c) = self.find_char(character_id).cloned() {
            self.playground.customized = true;
            // 保留已穿搭配（若当前为空则套用该角色默认搭配），毛色恢复为新角色的默认值。
            let outfit = if self.playground.desired.outfit.is_empty() {
                c.outfit.clone()
            } else {
                self.playground.desired.outfit.clone()
            };
            let next = Appearance { character_id: c.id.clone(), outfit, coat: Vec::new() };
            self.apply_playground_appearance(next);
        }
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_toggle_garment(&mut self, slot_key: &str, item_id: &str) -> String {
        if let Some(slot) = slot_from_key(slot_key) {
            let wardrobe = Wardrobe::builtin();
            let mut next = self.playground.desired.clone();
            let already = next.outfit.get(slot).is_some_and(|w| w.item == item_id);
            if already {
                next.outfit.wear_slot(slot, None, wardrobe);
            } else if wardrobe.get(item_id).is_some_and(|g| g.slot == slot) {
                next.outfit.wear_slot(slot, Some(Worn::new(item_id)), wardrobe);
            }
            self.playground.customized = true;
            self.apply_playground_appearance(next);
        }
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_set_garment_color(&mut self, slot_key: &str, color_idx: usize, hex: &str) -> String {
        if let (Some(slot), Some(rgb)) = (slot_from_key(slot_key), parse_hex_rgb(hex)) {
            let wardrobe = Wardrobe::builtin();
            let mut next = self.playground.desired.clone();
            if let Some(worn) = next.outfit.get(slot).cloned() {
                if let Some(g) = wardrobe.get(&worn.item) {
                    if color_idx < g.colors.len() {
                        let mut colors = worn.colors;
                        while colors.len() < g.colors.len() {
                            colors.push(g.colors[colors.len()]);
                        }
                        colors[color_idx] = rgb;
                        next.outfit.set(slot, Some(Worn { item: worn.item, colors }));
                        self.playground.customized = true;
                        self.apply_playground_appearance(next);
                    }
                }
            }
        }
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_apply_set(&mut self, set_id: &str) -> String {
        if let Some(set) = cat_core::builtin_sets().iter().find(|s| s.id == set_id) {
            let mut next = self.playground.desired.clone();
            next.outfit = set.outfit.clone();
            self.playground.customized = true;
            self.apply_playground_appearance(next);
        }
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_random_outfit(&mut self, seed: f64) -> String {
        let wardrobe = Wardrobe::builtin();
        let demo = load_demo_manifest();
        let mut rng = Rng::new(seed.to_bits() ^ 0xA5A5_1057);
        let mut outfit = Outfit::default();
        for slot in Slot::ALL {
            let candidates: Vec<_> = demo
                .outfits
                .iter()
                .filter_map(|id| wardrobe.get(id))
                .filter(|g| g.slot == slot)
                .collect();
            if candidates.is_empty() {
                continue;
            }
            if rng.range(0.0, 1.0) < 0.55 {
                let idx = (rng.range(0.0, candidates.len() as f64) as usize) % candidates.len();
                let g = candidates[idx];
                outfit.wear_slot(slot, Some(Worn::new(&g.id)), wardrobe);
            }
        }
        // 至少穿上 2 件精选单品，避免随机结果全空
        let worn_count = Slot::ALL.into_iter().filter(|&s| outfit.get(s).is_some()).count();
        if worn_count < 2 {
            for fallback_id in ["beret", "striped-shirt"] {
                if let Some(g) = wardrobe.get(fallback_id) {
                    outfit.wear_slot(g.slot, Some(Worn::new(&g.id)), wardrobe);
                }
            }
        }
        let mut next = self.playground.desired.clone();
        next.outfit = outfit;
        self.playground.customized = true;
        self.apply_playground_appearance(next);
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_clear_outfit(&mut self) -> String {
        let mut next = self.playground.desired.clone();
        next.outfit = Outfit::default();
        self.playground.customized = true;
        self.apply_playground_appearance(next);
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_set_coat_color(&mut self, slot_key: &str, hex: &str) -> String {
        if let Some(rgb) = parse_hex_rgb(hex) {
            let mut next = self.playground.desired.clone();
            if let Some(entry) = next.coat.iter_mut().find(|(k, _)| k == slot_key) {
                entry.1 = rgb;
            } else {
                next.coat.push((slot_key.to_owned(), rgb));
            }
            self.playground.customized = true;
            self.apply_playground_appearance(next);
        }
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_reset_coat(&mut self) -> String {
        let mut next = self.playground.desired.clone();
        next.coat.clear();
        self.playground.customized = true;
        self.apply_playground_appearance(next);
        self.playground_state_json()
    }

    #[wasm_bindgen]
    pub fn playground_feed(&mut self, arena_x: f32, arena_y: f32) -> bool {
        let area = self.playground.area();
        let x = f64::from(arena_x).clamp(area.min.x + 24.0, (area.max.x - 24.0).max(area.min.x + 24.0));
        let y_up = f64::from(self.playground.height - arena_y)
            .clamp(area.min.y + 16.0, (area.max.y - 36.0).max(area.min.y + 16.0));
        self.playground.follower.feed(p2(x, y_up))
    }

    #[wasm_bindgen]
    pub fn playground_toggle_ball(&mut self, seed: f64) -> bool {
        if self.playground.yarn.present {
            self.playground.yarn.remove();
            self.playground.follower.ball = None;
            false
        } else {
            let cx = f64::from(self.playground.width) * 0.5;
            let cy = f64::from(self.playground.height) * 0.55;
            self.playground.yarn.toss(cx, cy, seed.to_bits());
            true
        }
    }

    #[wasm_bindgen]
    pub fn playground_try_idle_move(&mut self, move_id: &str) {
        if let Some(mv) = MoveLibrary::builtin().get(move_id).cloned() {
            self.playground.follower.try_idle_move(mv);
        }
    }

    #[wasm_bindgen]
    pub fn playground_pointer(&mut self, arena_x: f32, arena_y: f32, left_down: bool, just_pressed: bool) {
        self.playground.ptr_x = f64::from(arena_x);
        self.playground.ptr_y = f64::from(self.playground.height - arena_y);
        self.playground.ptr_down = left_down;
        if just_pressed {
            self.playground.ptr_clicks = self.playground.ptr_clicks.saturating_add(1);
            self.playground.ptr_just_pressed = true;
        }
    }

    // ─── POINTER & FRAME LOOP ───────────────────────────────────────────────

    #[wasm_bindgen]
    pub fn pointer_move(&mut self, x: f32, y: f32, over_text: bool) {
        self.pointer_x = x;
        self.pointer_y = y;
        self.over_text = over_text;
        if !self.cursor.initialized {
            self.cursor.initialized = true;
            let start = p2(f64::from(x) - 34.0, f64::from(self.css_h - y) - 10.0);
            self.cursor.follower.jump(start);
        }
    }

    #[wasm_bindgen]
    pub fn pointer_button(&mut self, button: i32, down: bool) {
        match button {
            0 => {
                if down && !self.left_down {
                    self.left_clicks = self.left_clicks.saturating_add(1);
                }
                self.left_down = down;
            }
            2 => {
                if down && !self.right_down {
                    self.right_clicks = self.right_clicks.saturating_add(1);
                }
                self.right_down = down;
            }
            _ => {}
        }
    }

    #[wasm_bindgen]
    pub fn wheel(&mut self, delta_y: f32) {
        let steps = (f64::from(delta_y) / 100.0).clamp(-6.0, 6.0);
        self.scroll_accum += steps;
    }

    #[wasm_bindgen]
    pub fn touch_tap(&mut self, x: f32, y: f32) {
        self.pointer_move(x, y, false);
        self.left_clicks = self.left_clicks.saturating_add(1);
    }

    #[wasm_bindgen]
    pub fn take_footprints_json(&mut self) -> String {
        if self.footprints.is_empty() {
            return "[]".into();
        }
        let items: Vec<_> = self
            .footprints
            .drain(..)
            .map(|f| {
                json!({
                    "x": f.x,
                    "y": f.y,
                    "angle": f.angle,
                    "shape": f.shape,
                    "scale": f.scale,
                    "source": f.source,
                })
            })
            .collect();
        Value::Array(items).to_string()
    }

    /// 推进一帧逻辑并绘制到单个共享画布（舞台角色 + 体验区宠物 + 光标宠物）。
    #[wasm_bindgen]
    pub fn frame(&mut self, dt_secs: f32) -> Result<bool, JsValue> {
        let dt = dt_secs.clamp(0.001, 0.05);
        self.step_stage(dt);
        if self.playground.visible {
            self.step_playground(dt);
        }
        if self.cursor_enabled && self.cursor.initialized {
            self.step_cursor(dt);
        } else {
            self.left_clicks = 0;
            self.right_clicks = 0;
            self.scroll_accum = 0.0;
        }

        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return Ok(false),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(JsValue::from_str("图形画布验证错误"));
            }
        };

        let target = output.texture.create_view(&Default::default());
        let mut drew_any = false;
        let had_extras = self.renderer.extras_pipeline_created();
        let draw_t0 = if had_extras { 0.0 } else { js_sys::Date::now() };

        if self.stage_visible {
            if let Drawing::Rig(rig) = self.stage.puppet.draw(&self.stage.state) {
                let char_scale = self
                    .find_char(&self.stage.appearance.character_id)
                    .map_or(1.0, |c| c.anchor.scale);
                let hop_lift_px = self.stage.transition_hop * 38.0 * self.stage_scale;
                let view = self.make_view(
                    self.stage_cx + self.stage.patrol_offset_x,
                    self.stage_feet_y + self.stage.patrol_offset_y - hop_lift_px,
                    self.stage_scale * char_scale,
                );
                let clip_top_px = (self.stage_clip_top * self.dpr).round().max(0.0) as u32;
                self.renderer.draw_clipped(&rig, &target, view, clip_top_px);
                drew_any = true;
            }
        }

        if self.playground.visible {
            if let Drawing::Rig(rig) = self.playground.puppet.draw(&self.playground.follower.state) {
                let feet_x = self.playground.left + self.playground.follower.pos.x as f32;
                let feet_y = self.playground.top + (self.playground.height - self.playground.follower.pos.y as f32);
                let scale = self.playground.follower.scale() as f32;
                let view = self.make_view(feet_x, feet_y, scale);
                let clip_l = (self.playground.left.max(0.0) * self.dpr).floor() as u32;
                let clip_t = (self.playground.top.max(0.0) * self.dpr).floor() as u32;
                let clip_r = ((self.playground.left + self.playground.width).max(0.0) * self.dpr).ceil() as u32;
                let clip_b = ((self.playground.top + self.playground.height).max(0.0) * self.dpr).ceil() as u32;
                self.renderer
                    .draw_clipped_rect(&rig, &target, view, !drew_any, [clip_l, clip_t, clip_r, clip_b]);
                drew_any = true;
            }
        }

        if self.cursor_enabled && self.cursor.initialized {
            if let Drawing::Rig(rig) = self.cursor.puppet.draw(&self.cursor.follower.state) {
                let feet_x = self.cursor.follower.pos.x as f32;
                let feet_y = self.css_h - self.cursor.follower.pos.y as f32;
                let pulse_arc = if self.reduced_motion {
                    0.0
                } else {
                    let click_arc = (self.cursor.switch_pulse * std::f32::consts::PI).sin().max(0.0);
                    if self.playground_owns_cursor {
                        click_arc
                    } else {
                        self.stage.transition_hop.max(click_arc)
                    }
                };
                let base_scale = self.cursor.follower.scale() as f32;
                let scale = base_scale * (1.0 + 0.14 * pulse_arc);
                let hop_lift_px = pulse_arc * 18.0 * base_scale;
                let view = self.make_view(feet_x, feet_y - hop_lift_px, scale);
                if drew_any {
                    self.renderer.draw_over(&rig, &target, view);
                } else {
                    self.renderer.draw_clipped(&rig, &target, view, 0);
                }
                drew_any = true;
            }
        }

        if !drew_any {
            self.renderer.clear(&target);
        }

        if !had_extras && self.renderer.extras_pipeline_created() && self.extras_compile_ms.is_none() {
            self.extras_compile_ms = Some((js_sys::Date::now() - draw_t0).max(0.0));
        }

        self.queue.present(output);
        Ok(true)
    }

    fn make_view(&self, feet_css_x: f32, feet_css_y: f32, scale_css: f32) -> View {
        let scale = (scale_css * self.dpr).max(0.1);
        let feet_px_x = feet_css_x * self.dpr;
        let feet_px_y_up = (self.css_h - feet_css_y) * self.dpr;
        let origin = [ORIGIN.0 - feet_px_x / scale, ORIGIN.1 - feet_px_y_up / scale];
        View { scale, origin, height: self.config.height }
    }

    fn step_stage(&mut self, dt: f32) {
        let s = &mut self.stage;
        let yaw = if self.reduced_motion { 0.0 } else { s.transition_yaw };
        let desired_heading = (s.base_heading + yaw).clamp(-std::f32::consts::PI + 0.24, -0.24);

        if s.first_frame_pending {
            s.first_frame_pending = false;
            s.state.heading = desired_heading;
            s.state.turn_rate = 0.0;
            s.state.gaze = Gaze::default();
            s.state.idle_move = None;
            s.state.play(Act::Idle, false);
            s.puppet.snap(&s.state);
            return;
        }

        s.time += dt;
        if self.reduced_motion {
            s.patrol_offset_x = 0.0;
            s.patrol_offset_y = 0.0;
            s.state.heading = desired_heading;
            s.state.turn_rate = 0.0;
            s.state.gaze = Gaze::default();
            s.state.idle_move = None;
            s.state.play(Act::Idle, false);
            s.puppet.snap(&s.state);
            return;
        }

        if s.patrol_active && s.transition_hop <= 0.08 {
            // 动作章节“脚印漫步”：在舞台左右温和巡步，每一步从真实骨骼落爪点印下脚印。
            s.patrol_time += dt;
            let amp_x = (self.css_w * 0.21).clamp(70.0, 230.0);
            let amp_y = (self.css_h * 0.032).clamp(12.0, 28.0);
            let omega = 1.45_f32;
            let nx = (s.patrol_time * omega).sin() * amp_x;
            let ny = (s.patrol_time * omega * 2.0).sin() * amp_y;
            let vx = (s.patrol_time * omega).cos() * amp_x * omega;
            let vy = (s.patrol_time * omega * 2.0).cos() * amp_y * omega * 2.0;
            s.patrol_offset_x = nx;
            s.patrol_offset_y = ny;

            // 面朝前进方向，保持在正面/侧身半球（可见五官和脚步）。
            let raw_dir = (-vy / 0.62).atan2(vx);
            let patrol_heading = if vx >= 0.0 {
                (-0.48 + raw_dir * 0.15).clamp(-0.95, -0.26)
            } else {
                (-std::f32::consts::PI + 0.48 + raw_dir * 0.08).clamp(-std::f32::consts::PI + 0.26, -2.18)
            };
            let diff = patrol_heading - s.state.heading;
            let step_turn = diff * (1.0 - (-12.0 * dt).exp());
            s.state.heading = (s.state.heading + step_turn).clamp(-std::f32::consts::PI + 0.20, -0.20);
            s.state.turn_rate = (step_turn / dt).clamp(-10.0, 10.0);
            s.state.gaze = Gaze::default();
            if s.state.act != Act::Walk {
                s.state.play(Act::Walk, false);
            }
            s.state.gait = 2.6;
            s.state.step(dt, &mut s.rng);
            s.puppet.tick(&s.state, dt);

            if self.stage_visible {
                let char_scale = self
                    .characters
                    .iter()
                    .find(|c| c.id == s.appearance.character_id)
                    .map_or(1.0, |c| c.anchor.scale);
                let fx = self.stage_cx + s.patrol_offset_x;
                let fy = self.stage_feet_y + s.patrol_offset_y;
                s.steps.sample(
                    &s.puppet,
                    &s.state,
                    fx,
                    fy,
                    self.stage_scale * char_scale,
                    "stage",
                    &mut self.footprints,
                );
            }
            return;
        }

        // 平滑归零巡步位移
        let decay = (-10.0 * dt).exp();
        s.patrol_offset_x *= decay;
        s.patrol_offset_y *= decay;

        let diff = desired_heading - s.state.heading;
        let step_turn = diff * (1.0 - (-18.0 * dt).exp());
        s.state.heading = (s.state.heading + step_turn).clamp(-std::f32::consts::PI + 0.20, -0.20);
        s.state.turn_rate = (step_turn / dt).clamp(-10.0, 10.0);

        let dx = (self.pointer_x - self.stage_cx) / self.css_w.max(320.0);
        let dy = (self.stage_feet_y - 90.0 - self.pointer_y) / self.css_h.max(320.0);
        let gaze_w = (1.0 - s.transition_hop * 1.4).clamp(0.0, 1.0) * 0.65;
        s.state.gaze = Gaze {
            yaw: (-dx * 1.1).clamp(-0.55, 0.55),
            up: (dy * 0.55).clamp(-0.25, 0.35),
            weight: gaze_w,
        };

        if s.transition_hop > 0.08 {
            if s.state.act != Act::Run {
                s.state.play(Act::Run, false);
            }
            s.state.gait = 2.6;
            s.state.step(dt, &mut s.rng);
        } else if s.scroll_walk_active {
            if s.state.act != Act::Walk {
                s.state.play(Act::Walk, false);
            }
            s.state.gait = 0.0;
            s.state.step(dt, &mut s.rng);
            s.state.phase = s.scroll_walk_phase;
        } else {
            if s.state.act != Act::Idle {
                s.state.play(Act::Idle, false);
            }
            if let Some(mv) = s.idle_move.clone() {
                if s.state.idle_move.as_ref().map(IdleMove::id) != Some(mv.id()) || s.state.t >= mv.duration() {
                    s.state.play(Act::Idle, true);
                    s.state.idle_move = Some(mv);
                }
            }
            s.state.step(dt, &mut s.rng);
        }
        s.puppet.tick(&s.state, dt);
    }

    fn step_playground(&mut self, dt: f32) {
        let dt64 = f64::from(dt);
        let area = self.playground.area();
        if self.playground.yarn.present {
            self.playground.yarn.step(
                dt64,
                self.playground.ptr_x,
                self.playground.ptr_y,
                self.playground.ptr_down,
                self.playground.ptr_just_pressed,
                area,
            );
            self.playground.follower.ball = Some(Ball {
                pos: p2(self.playground.yarn.x, self.playground.yarn.y),
                vel: p2(self.playground.yarn.vx, self.playground.yarn.vy),
                grabbed: self.playground.yarn.grabbed,
                area: Some(area),
            });
        } else {
            self.playground.follower.ball = None;
        }
        self.playground.ptr_just_pressed = false;

        let sample = MouseSample {
            p: p2(self.playground.ptr_x, self.playground.ptr_y),
            left: self.playground.ptr_down,
            left_clicks: self.playground.ptr_clicks,
            ..MouseSample::default()
        };
        self.playground.ptr_clicks = 0;

        self.playground
            .follower
            .step(dt64, &sample, &mut self.playground.puppet);
        self.playground.follower.fit_home(&[area]);

        if let Some(hit) = self.playground.follower.ball_hit.take() {
            self.playground.yarn.hit(hit.x, hit.y);
        }

        if self.cursor_footprints_enabled {
            let fx = self.playground.left + self.playground.follower.pos.x as f32;
            let fy = self.playground.top + (self.playground.height - self.playground.follower.pos.y as f32);
            let scale = self.playground.follower.scale() as f32;
            self.playground.steps.sample(
                &self.playground.puppet,
                &self.playground.follower.state,
                fx,
                fy,
                scale,
                "playground",
                &mut self.footprints,
            );
        }
    }

    fn step_cursor(&mut self, dt: f32) {
        if self.cursor.switch_pulse > 0.0 {
            self.cursor.switch_pulse = (self.cursor.switch_pulse - dt / 0.36).max(0.0);
        }
        let sample = MouseSample {
            p: p2(f64::from(self.pointer_x), f64::from(self.css_h - self.pointer_y)),
            left: self.left_down,
            right: self.right_down,
            left_clicks: self.left_clicks,
            right_clicks: self.right_clicks,
            scroll: self.scroll_accum,
            small: self.over_text,
            ..MouseSample::default()
        };
        self.left_clicks = 0;
        self.right_clicks = 0;
        self.scroll_accum = 0.0;
        self.cursor
            .follower
            .step(f64::from(dt), &sample, &mut self.cursor.puppet);

        if self.cursor_footprints_enabled && !self.reduced_motion {
            let fx = self.cursor.follower.pos.x as f32;
            let fy = self.css_h - self.cursor.follower.pos.y as f32;
            let scale = self.cursor.follower.scale() as f32;
            self.cursor.steps.sample(
                &self.cursor.puppet,
                &self.cursor.follower.state,
                fx,
                fy,
                scale,
                "cursor",
                &mut self.footprints,
            );
        }
    }

    #[wasm_bindgen]
    pub fn debug_state_json(&self) -> String {
        let counts = self.renderer.counts();
        let hop_lift_px = self.stage.transition_hop * 38.0 * self.stage_scale;
        json!({
            "backend": self.backend_name,
            "shader_compile_ms": self.shader_compile_ms,
            "extras_compile_ms": self.extras_compile_ms,
            "extras_pipeline_created": self.renderer.extras_pipeline_created(),
            "counts": {
                "submits": counts.submits,
                "draws": counts.draws,
                "shaded": counts.shaded,
            },
            "stage": {
                "character": self.stage.appearance.character_id,
                "outfit": outfit_to_value(&self.stage.appearance.outfit),
                "coat_overrides": self.stage.appearance.coat.len(),
                "act": format!("{:?}", self.stage.state.act),
                "idle_move": self.stage.state.idle_move.as_ref().map(IdleMove::id),
                "heading": self.stage.state.heading,
                "visible": self.stage_visible,
                "patrol": self.stage.patrol_active,
                "cx": self.stage_cx + self.stage.patrol_offset_x,
                "feet_y": self.stage_feet_y + self.stage.patrol_offset_y - hop_lift_px,
                "scale": self.stage_scale,
            },
            "playground": {
                "visible": self.playground.visible,
                "owns_cursor": self.playground_owns_cursor,
                "character": self.playground.appearance.character_id,
                "outfit": outfit_to_value(&self.playground.appearance.outfit),
                "coat_overrides": self.playground.appearance.coat.len(),
                "ball": self.playground.yarn.present,
                "food": self.playground.follower.food().is_some(),
                "act": format!("{:?}", self.playground.follower.state.act),
            },
            "cursor": {
                "character": self.cursor.appearance.character_id,
                "outfit": outfit_to_value(&self.cursor.appearance.outfit),
                "coat_overrides": self.cursor.appearance.coat.len(),
                "enabled": self.cursor_enabled,
                "initialized": self.cursor.initialized,
                "act": format!("{:?}", self.cursor.follower.state.act),
                "x": self.cursor.follower.pos.x,
                "y": self.css_h as f64 - self.cursor.follower.pos.y,
                "idle": self.cursor.follower.idle,
            }
        })
        .to_string()
    }
}
