mod ball;
mod bat;
mod facing;
mod pet;
mod recovery;
use crate::{math::*, Act, Anchor, Body, IdleMove, IdleMoveSet, MoveLibrary, Plaything, Rng, State, ToyLibrary};
pub use ball::Ball;
pub use pet::{Food, Screen};

/// 一帧的鼠标状态。y 向上。真实程序从系统读取，测试里用脚本给出。
#[derive(Clone, Copy, Debug, Default)]
pub struct MouseSample {
    pub p: P2,
    /// 此刻按着的键。
    pub left: bool,
    pub right: bool,
    pub other: bool,
    /// 上一帧以来新按下的次数。
    pub left_clicks: u32,
    pub right_clicks: u32,
    pub other_clicks: u32,
    pub scroll: f64,
    /// 音量刚变化时为新音量。
    pub volume: Option<f32>,
    /// 电脑忙碌。
    pub busy: bool,
    /// 角色应缩小，例如指针在文字上。
    pub small: bool,
    /// 上一帧以来是否有键盘打字（由调用方传入，核心不监听键盘）。
    pub typed: bool,
    /// 本帧最后一次落键的粗略区域。降级检测只有 typed。
    pub key_zone: Option<crate::KeyZone>,
}

/// 决定角色做什么、站在哪里。
#[derive(Clone, Debug)]
pub struct Follower {
    home: Option<P2>,
    grab: Option<(P2, P2)>,
    food: Option<Food>,
    pub state: State,
    /// 角色脚下的位置。
    pub pos: P2,
    /// 每个骨骼单位占多少点，不含角色自己的比例。
    pub size: f64,
    pub anchor: Anchor,
    pub allow_sleep: bool,
    /// 键盘互动开关；默认关闭。关闭时完全不触发打字动作。
    pub keyboard_interact: bool,
    aside: f64,
    /// 闲置时玩什么玩具；默认不玩，由上层按用户设置填入。
    pub toy: Plaything,
    /// 既无鼠标操作也无打字的安静时长，秒。
    pub calm: f64,
    /// 当前缩小到几成。
    pub shrink: f64,
    /// 鼠标多久没动，秒。
    pub idle: f64,
    /// 脚与指针的距离。
    pub gap: f64,
    /// 需要配声音的动作开始的那一帧才有值。
    pub cue: Option<Act>,
    /// 桌面上由用户扔出的毛线球，由上层每帧填入；没有时为 `None`。
    pub ball: Option<Ball>,
    /// 这一帧拨到了球：球应变成的速度，单位与 [`Ball::vel`] 相同。
    pub ball_hit: Option<P2>,
    game: ball::Game,
    rng: Rng,
    toy_rng: Rng,
    play_from: f64,
    play_for: f64,
    last: Option<P2>,
    /// 像牵绳一样拖在指针后面，让角色面朝前进方向。
    trail: Option<P2>,
    down_at: Option<P2>,
    dragging: bool,
    velocity: f64,
    scroll_idle: f64,
    roll_target: f32,
    chase_speed: f64,
    /// 晕倒起身和睡醒后在原处活动的秒数。
    pub fall_wait: f64,
    pub sleep_wait: f64,
    /// 醒后追赶速度上限，逻辑点/秒。
    pub chase_limit: f64,
    pub bat_cursor: bool,
    /// 闲置小动作开关；默认在核心关闭以保持历史回归基线，应用设置里默认开启。
    pub idle_moves: bool,
    /// 允许随机触发的闲置小动作集合；全部关闭时等同关闭闲置小动作。
    pub enabled_idle_moves: IdleMoveSet,
    /// 当前可用的闲置小动作库（内置 + 内容包增量）。
    pub moves: MoveLibrary,
    /// 当前可用的闲置玩具库（内置 + 内容包增量）。
    pub toys: ToyLibrary,
    chasing: bool,
    pause: Option<recovery::Pause>,
    recovery_rng: Rng,
    /// 上一次睡醒和晕倒后的活动，避免连续重复。
    last_kind: [Option<recovery::Kind>; 2],
    /// 醒来途中点击或滚动过，醒后不再活动。
    hurry: bool,
    bat: bat::Bat,
    rest: Option<facing::Rest>,
    idle_rng: Rng,
    next_idle_move: f64,
    last_idle_move: Option<String>,
    /// 用户点击「试一下」主动触发的一次闲置小动作；不受总开关或单项开关拦截。
    manual_idle_move: Option<IdleMove>,
    dir_x: f64,
    run_x: f64,
    run_start: f64,
    clock: f64,
    cooldown: f64,
    next_stretch: f64,
    wanted: f32,
    /// 最近的左右折返：时刻与速度。
    reversals: Vec<(f64, f64)>,
    /// 近期键盘输入相对时刻（仅内存 1 秒窗口，用于防误触和估算节奏）。
    typing_hits: Vec<f64>,
    typing_active: bool,
    typing_idle: f64,
    last_key_tap: f64,
    next_key_left: bool,
    pending_key_tap: bool,
    pending_zone: Option<crate::KeyZone>,
}

/// 不开启玩具时，闲置多少秒后睡觉。
const SLEEP_AFTER: f64 = 40.0;
/// 开启玩具时，闲置多少秒后睡觉。
const SLEEP_AFTER_WITH_TOY: f64 = 80.0;
/// 派生玩具随机流用的固定混洗常量，避免扰动主随机流（眨眼、抖耳、伸懒腰）。
const TOY_RNG_SALT: u64 = 0x544F_5953_5F52_4E47;
/// 键盘互动防误触窗口（秒）：窗口内至少两次输入才开始。
const TYPING_WINDOW: f64 = 1.0;
const TYPING_START_HITS: usize = 2;
/// 停止输入后自然收起前的等待时长（秒）。
const TYPING_TIMEOUT: f64 = 1.5;
/// 两次落爪之间的最小间隔（秒），限制最高频率让动作看得清。
const TYPING_MIN_INTERVAL: f64 = 0.095;

impl Follower {
    pub fn new(anchor: Anchor, seed: u64) -> Self {
        Follower {
            home: None,
            grab: None,
            food: None,
            state: State::default(),
            pos: p2(400.0, 400.0),
            size: 1.0,
            anchor,
            allow_sleep: true,
            keyboard_interact: false,
            aside: 0.,
            toy: Plaything::None,
            calm: 0.0,
            shrink: 1.0,
            idle: 0.0,
            gap: 0.0,
            cue: None,
            ball: None,
            ball_hit: None,
            game: ball::Game::new(seed),
            rng: Rng::new(seed),
            toy_rng: Rng::new(seed ^ TOY_RNG_SALT),
            play_from: 12.0,
            play_for: 15.0,
            last: None,
            trail: None,
            down_at: None,
            dragging: false,
            velocity: 0.0,
            scroll_idle: 9.0,
            roll_target: 0.0,
            chase_speed: 0.0,
            fall_wait: 1.5,
            sleep_wait: 2.5,
            chase_limit: 1600.,
            bat_cursor: true,
            idle_moves: false,
            enabled_idle_moves: IdleMoveSet::all(),
            moves: MoveLibrary::builtin().clone(),
            toys: ToyLibrary::builtin().clone(),
            chasing: false,
            pause: None,
            recovery_rng: Rng::new(seed ^ 0x57414b45),
            last_kind: [None, None],
            hurry: false,
            bat: bat::Bat::new(seed),
            rest: None,
            idle_rng: Rng::new(seed ^ 0x4944_4C45),
            next_idle_move: 5.5,
            last_idle_move: None,
            manual_idle_move: None,
            dir_x: 0.0,
            run_x: 0.0,
            run_start: 0.0,
            clock: 0.0,
            cooldown: 0.0,
            next_stretch: 14.0,
            wanted: -2.3,
            reversals: Vec::new(),
            typing_hits: Vec::new(),
            typing_active: false,
            typing_idle: TYPING_TIMEOUT + 1.0,
            last_key_tap: -1.0,
            next_key_left: true,
            pending_key_tap: false,
            pending_zone: None,
        }
    }

    pub fn jump(&mut self, p: P2) {
        self.pos = p;
        self.last = Some(p);
        self.trail = None;
    }

    /// 画角色时每个骨骼单位占多少点。
    pub fn scale(&self) -> f64 {
        self.size * self.shrink * self.anchor.scale as f64
    }

    /// 醒来活动、玩球和限速追赶期间，平台层不要再乘跟随倍率。
    pub fn catching_up(&self) -> bool {
        self.chasing || self.pause.is_some() || self.game.on()
    }

    /// 键盘互动开启期间不让开。
    pub fn suppresses_hide_typing(&self) -> bool {
        self.keyboard_interact
    }

    pub fn can_step_aside(&self) -> bool {
        self.home.is_none()
            && !self.suppresses_hide_typing()
            && !self.catching_up()
            && !self.dragging
            && self.food.is_none()
            && !matches!(self.state.act, Act::Fall | Act::Sleep | Act::Wake | Act::Eat)
    }

    /// Shift only the follow target, leaving real mouse coordinates for gestures.
    pub fn step_aside(&mut self, dt: f64, direction: f64) {
        let goal = if self.can_step_aside() { direction.clamp(-1., 1.) * 150. * self.size.max(0.8) } else { 0. };
        self.aside += (goal - self.aside) * ease(7., dt);
        if self.aside.abs() < 0.01 {
            self.aside = 0.;
        }
        if goal != 0. {
            self.idle = 0.;
            self.calm = 0.;
        }
    }

    pub(super) fn clear_typing(&mut self) {
        self.typing_hits.clear();
        self.typing_active = false;
        self.typing_idle = TYPING_TIMEOUT + 1.0;
        self.pending_key_tap = false;
        self.pending_zone = None;
    }

    pub(super) fn update_typing(&mut self, dt: f64, typed: bool, interrupted: bool) {
        if !self.keyboard_interact {
            if self.typing_active || !self.typing_hits.is_empty() || self.pending_key_tap {
                self.clear_typing();
            }
            return;
        }
        if interrupted {
            self.clear_typing();
            return;
        }
        let now = self.clock;
        self.typing_hits.retain(|&t| now - t <= TYPING_WINDOW);
        if typed {
            self.typing_hits.push(now);
            self.typing_idle = 0.0;
            if !self.typing_active && self.typing_hits.len() >= TYPING_START_HITS {
                self.typing_active = true;
                self.pending_key_tap = true;
            } else if self.typing_active {
                self.pending_key_tap = true;
            }
        } else if self.typing_active {
            self.typing_idle += dt;
            // 从睡眠醒来（Act::Wake 约 0.9 秒）期间保持打字意图，醒后顺利衔接打字。
            if self.typing_idle >= TYPING_TIMEOUT && self.state.act != Act::Wake {
                self.clear_typing();
                return;
            }
        }
        if self.typing_active {
            let rate = self.typing_hits.len() as f32 / TYPING_WINDOW as f32;
            let target_tempo = ((rate - 1.0) / 9.0).clamp(0.0, 1.0);
            self.state.key_tempo += (target_tempo - self.state.key_tempo) * ease(7.0, dt) as f32;
        }
    }

    pub(super) fn fire_key_tap(&mut self) {
        if self.state.act == Act::Type
            && self.pending_key_tap
            && (self.clock - self.last_key_tap) >= TYPING_MIN_INTERVAL
        {
            if let Some(zone) = self.pending_zone {
                self.state.tap_zone(zone);
            } else {
                self.state.tap_key(self.next_key_left);
            }
            self.next_key_left = !self.next_key_left;
            self.last_key_tap = self.clock;
            self.pending_key_tap = false;
            self.pending_zone = None;
        }
    }

    /// 是否存在可用的闲置小动作（总开关开启且至少保留一个动作）。
    pub fn has_idle_moves(&self) -> bool {
        self.idle_moves && !self.enabled_idle_moves.is_empty_for(&self.moves)
    }

    /// 热更新可用动作库：若当前正在播放已被移除的动作，经弹簧与 spin_offset 平滑收尾。
    pub fn set_moves(&mut self, moves: MoveLibrary) {
        self.moves = moves;
        if let Some(m) = &self.manual_idle_move {
            if self.moves.get(m.id()).is_none() {
                self.manual_idle_move = None;
            }
        }
        if let Some(m) = &self.state.idle_move {
            if self.moves.get(m.id()).is_none() {
                self.state.play(if self.idle > 6.0 { Act::Sit } else { Act::Idle }, true);
                self.next_idle_move = self.idle + self.idle_rng.range(10.0, 20.0);
            }
        }
        if let Some(p) = &mut self.pause {
            p.drop_missing_move(&self.moves);
        }
        for slot in &mut self.last_kind {
            if let Some(k) = slot {
                if k.is_missing_move(&self.moves) {
                    *slot = None;
                }
            }
        }
        if let Some(id) = &self.last_idle_move {
            if self.moves.get(id).is_none() {
                self.last_idle_move = None;
            }
        }
    }

    /// 热更新可用玩具库：若当前正在玩已被移除的玩具则平滑收尾，若修订则立即换上新规格。
    pub fn set_toys(&mut self, toys: ToyLibrary) {
        self.toys = toys;
        if self.state.act == Act::Play {
            match self.toys.get(self.state.toy_spec.id()).cloned() {
                Some(revised) => {
                    self.state.toy = revised.behavior;
                    self.state.toy_spec = revised;
                }
                None => {
                    self.state.play(if self.idle > 6.0 { Act::Sit } else { Act::Idle }, false);
                }
            }
        } else if let Some(revised) = self.toys.get(self.state.toy_spec.id()).cloned() {
            self.state.toy = revised.behavior;
            self.state.toy_spec = revised;
        }
    }

    /// 让桌宠马上平滑地做一次指定的闲置小动作（例如设置窗口点击「试一下」）。
    /// 不受总开关或单项开关影响，完成后自然恢复待机；若正在进食或被抓起则不强行打断。
    pub fn try_idle_move(&mut self, m: IdleMove) {
        if self.state.act == Act::Eat || self.grab.is_some() {
            return;
        }
        self.pause = None;
        self.hurry = false;
        self.chasing = false;
        self.state.bat = None;
        self.clear_typing();
        self.stop_ball();
        if self.home.is_none() {
            self.wanted = if cos(self.wanted) <= 0.0 { -2.35 } else { -0.8 };
        }
        self.last_idle_move = Some(m.id().to_owned());
        self.manual_idle_move = Some(m.clone());
        self.state.play(Act::Idle, true);
        self.state.idle_move = Some(m);
    }

    fn hit(&mut self, act: Act) {
        self.manual_idle_move = None;
        self.state.play(act, true);
        self.cue = Some(act);
    }

    /// 前进一帧，并让 `body` 跟着动。不需要画时，`body` 可以传 `&mut ()`。
    pub fn step(&mut self, dt: f64, m: &MouseSample, body: &mut impl Body) {
        let dt = dt.max(1e-4);
        self.clock += dt;
        if m.typed && self.keyboard_interact {
            self.pending_zone = m.key_zone;
        }
        self.cooldown -= dt;
        self.cue = None;
        self.age_food(dt);
        self.update_bat(m);
        self.watch_ball(dt, m);
        if self.home.is_some() {
            self.desktop(dt, m, body);
            self.advance(dt as f32, body);
            return;
        }
        if self.eating() {
            self.clear_typing();
            self.advance(dt as f32, body);
            return;
        }
        let from = self.last.unwrap_or(m.p);
        self.last = Some(m.p);
        let dx = m.p.x - from.x;
        let moved = hypot(dx, m.p.y - from.y);
        let was_idle = self.idle;
        if moved > 0.5 || m.left_clicks + m.right_clicks + m.other_clicks > 0 || m.scroll != 0.0 {
            self.idle = 0.0;
        } else {
            self.idle += dt;
        }
        if self.idle < was_idle {
            self.next_stretch = self.rng.range(12.0, 17.0);
            self.reset_idle_move_timer();
        }
        if self.idle == 0.0 || m.typed {
            if self.calm > 0.0 {
                self.play_from = self.toy_rng.range(11.0, 14.0);
                self.play_for = self.toy_rng.range(14.0, 20.0);
            }
            self.calm = 0.0;
        } else {
            self.calm += dt;
        }
        let act = self.state.act;
        let falling = act == Act::Fall && !self.state.finished();
        let shake = if falling || self.pause.is_some() || matches!(act, Act::Wake | Act::Sleep) {
            None
        } else {
            // 追赶和玩球途中仍可摇晕，但离光标还远，不打呼噜。
            self.shake(dt, dx, m.left).filter(|&a| !self.catching_up() || a == Act::Fall)
        };
        if falling || shake == Some(Act::Fall) {
            self.clear_typing();
            if !falling {
                self.stop_ball();
                self.hit(Act::Fall);
                self.run_x = 0.0;
                self.down_at = None;
                self.dragging = false;
                self.scroll_idle = 9.0;
                self.velocity = 0.0;
                self.chasing = false;
                self.state.turn_rate = 0.0;
                self.state.push = 0.0;
                self.state.held = false;
            }
            self.gap = hypot(m.p.x - self.pos.x, m.p.y - self.pos.y);
            self.advance(dt as f32, body);
            return;
        }
        if self.play_ball(dt, m) || self.recover(dt, m, moved) {
            self.gap = hypot(m.p.x - self.pos.x, m.p.y - self.pos.y);
            self.advance(dt as f32, body);
            return;
        }
        let act = self.state.act;
        self.shrink += (if m.small { 0.62 } else { 1.0 } - self.shrink) * ease(12.0, dt);
        let k = self.scale();

        // 朝哪里看、站在哪里：爪子刚好在指针后面。
        let dist = hypot(m.p.x - self.pos.x, m.p.y - self.pos.y);
        let tail = self.trail.unwrap_or(m.p);
        let (px, py) = (m.p.x - tail.x, m.p.y - tail.y);
        let (leash, reach) = (hypot(px, py), 12.0 * k);
        self.trail = Some(tail);
        if self.chasing && dist > 55. * k {
            self.wanted = libm::atan2((m.p.y - self.pos.y) / 0.62, m.p.x - self.pos.x) as f32;
            self.trail = Some(m.p);
        } else if leash > reach {
            self.trail = Some(p2(m.p.x - px / leash * reach, m.p.y - py / leash * reach));
            self.wanted = libm::atan2(py / 0.62, px) as f32;
        } else if (self.idle > 0.35 || self.typing_active) && !m.left && act != Act::Fall && act != Act::Purr {
            // 停下或打字时转回来面向人，身体不会挡住指针和小键盘。
            self.wanted = if cos(self.wanted) <= 0.0 { -2.35 } else { -0.8 };
        }
        let locked = act == Act::Purr && !self.state.finished();
        let st = &mut self.state;
        if locked {
            st.turn_rate = 0.0;
        } else {
            let mut turn = wrap_angle(self.wanted - st.heading);
            // 从正面转身，让脸一直看得见。
            if turn.abs() > 2.2 && sin(self.wanted) < 0.4 && sin(st.heading + turn / 2.0) > 0.1 {
                turn -= if turn > 0.0 { 2.0 * PI } else { -2.0 * PI };
            }
            let max = st.turn_limit(dt as f32);
            let now = (turn * ease(18.0, dt) as f32).clamp(-max, max);
            st.heading = wrap_angle(st.heading + now);
            st.turn_rate += (now / dt as f32 - st.turn_rate) * ease(20.0, dt) as f32;
        }
        let r = self.anchor.reach;
        let g = project_ground(cos(st.heading) * r, sin(st.heading) * r);
        let ex = m.p.x + self.aside - g.x as f64 * k - self.pos.x;
        let ey = m.p.y - (g.y as f64 * k - 1.0) - self.pos.y;
        let err = hypot(ex, ey);
        self.gap = dist;
        // 打呼噜时留在原地，指针走远了才滑过去。
        let pull = if locked { (1.0 - 90.0 / err.max(1.0)).max(0.0) } else { 1.0 };
        let mut speed = 0.0;
        if pull > 0.0 {
            let mut f = ease(if m.left { 22.0 } else { 11.0 }, dt) * pull;
            if self.chasing {
                self.chase_speed = (self.chase_speed + self.chase_limit * dt / 0.25).min(self.chase_limit);
                f = ease(11., dt).min(self.chase_speed * dt / err.max(0.001));
                // 光标还在动时，追到普通跟随（最快每秒 40 倍距离）也不会超速的地方就切回去。
                if err < 2. || (moved > 0.5 && err * 40. < self.chase_limit) {
                    self.chasing = false;
                }
            }
            self.pos.x += ex * f;
            self.pos.y += ey * f;
            speed = err * f / dt;
        }
        let unit = speed / k;
        self.momentum(unit, dt);

        let st = &mut self.state;
        st.held = m.left || m.right || m.other;
        if m.left_clicks > 0 {
            self.down_at = Some(m.p);
        }
        if !m.left {
            self.down_at = None;
            self.dragging = false;
        } else if self.down_at.is_some_and(|d| hypot(m.p.x - d.x, m.p.y - d.y) > 6.0) {
            self.dragging = true;
        }
        self.scroll_idle = if m.scroll != 0.0 { 0.0 } else { self.scroll_idle + dt };
        let moving = unit > 26.0 || err > 9.0 * k;
        let mouse_interrupt = self.idle == 0.0 || m.left || m.right || m.other || shake.is_some() || moving;
        self.update_typing(dt, m.typed, mouse_interrupt);

        if self.try_bite(dt) {
            self.clear_typing();
        } else {
            self.choose(m, act, shake, moving, unit, dist, k, body);
        }
        self.fire_key_tap();

        let st = &mut self.state;
        st.gait = if st.act == Act::Run {
            if self.chasing {
                (unit / 390.).clamp(2., 5.) as f32
            } else {
                (unit / 120.0).clamp(2.0, 3.4) as f32
            }
        } else {
            (unit / 55.0).clamp(1.1, 2.6) as f32
        };
        if m.scroll != 0.0 {
            let dir = if m.scroll > 0.0 { -1.0 } else { 1.0 };
            self.roll_target = (m.scroll.abs() as f32 * 1.1 + 4.0).clamp(4.0, 16.0) * dir;
        }
        if st.act == Act::Roll {
            if act != Act::Roll {
                st.roll_speed = 0.0;
            }
            st.roll_speed += (self.roll_target - st.roll_speed) * ease(24.0, dt) as f32;
        }
        self.advance(dt as f32, body);
    }

    /// 按速度变化算出加速或刹车时身体的前后倾。
    fn momentum(&mut self, unit: f64, dt: f64) {
        let push = (unit - self.velocity) * ease(9.0, dt);
        self.velocity += push;
        self.state.push = ((push / dt) as f32 / 2200.0).clamp(-1.0, 1.0);
    }

    fn advance(&mut self, dt: f32, body: &mut impl Body) {
        self.state.step(dt, &mut self.rng);
        body.tick(&self.state, dt);
    }

    /// 短时间内多次左右折返就是摇晃；速度区分抚摸和猛晃。
    fn shake(&mut self, dt: f64, dx: f64, pressed: bool) -> Option<Act> {
        if dx != 0.0 {
            if dx * self.dir_x < 0.0 {
                let secs = self.clock - self.run_start;
                if self.run_x.abs() > 14.0 && secs < 0.6 {
                    self.reversals.push((self.clock, self.run_x.abs() / secs.max(0.01)));
                }
                self.run_x = 0.0;
                self.run_start = self.clock;
            }
            if self.run_x == 0.0 {
                self.run_start = self.clock - dt;
            }
            self.run_x += dx;
            self.dir_x = dx;
        }
        let clock = self.clock;
        self.reversals.retain(|r| clock - r.0 <= 1.3);
        if self.reversals.len() < 5 || self.cooldown > 0.0 || pressed {
            return None;
        }
        let average = self.reversals.iter().map(|r| r.1).sum::<f64>() / self.reversals.len() as f64;
        self.reversals.clear();
        self.cooldown = 3.0;
        Some(if average > 1100.0 { Act::Fall } else { Act::Purr })
    }

    pub(super) fn reset_idle_move_timer(&mut self) {
        self.next_idle_move = self.idle_rng.range(4.5, 9.0);
    }

    /// 选动作，越紧急越靠前。`act` 是这一帧开始时的动作。
    #[allow(clippy::too_many_arguments)]
    fn choose(
        &mut self,
        m: &MouseSample,
        act: Act,
        shake: Option<Act>,
        moving: bool,
        unit: f64,
        dist: f64,
        k: f64,
        body: &mut impl Body,
    ) {
        let sleep_after = if self.toy == Plaything::None { SLEEP_AFTER } else { SLEEP_AFTER_WITH_TOY };
        if let Some(mv) = self.manual_idle_move.clone() {
            let grace = self.state.t < 0.25;
            let clicks = m.left_clicks + m.right_clicks + m.other_clicks > 0;
            let removed = self.moves.get(mv.id()).is_none();
            let interrupted = removed
                || shake.is_some()
                || self.dragging
                || self.ball.is_some()
                || self.food.is_some()
                || self.typing_active
                || m.scroll != 0.0
                || m.volume.is_some()
                || (!grace && (clicks || moving));
            if !interrupted && act == Act::Idle && self.state.idle_move.as_ref() == Some(&mv) {
                if self.state.t < mv.duration() {
                    return;
                }
                self.manual_idle_move = None;
                self.state.play(if self.idle > 6.0 { Act::Sit } else { Act::Idle }, true);
                self.next_idle_move = self.idle + self.idle_rng.range(10.0, 20.0);
                return;
            }
            self.manual_idle_move = None;
            if removed {
                self.state.play(if self.idle > 6.0 { Act::Sit } else { Act::Idle }, true);
                return;
            }
        }
        let interruptible = matches!(act, Act::Pounce | Act::Swat)
            || act == Act::Stretch && ((moving && dist > 70.0 * k) || self.typing_active);
        if let Some(s) = shake {
            self.hit(s);
        } else if m.left_clicks > 0 {
            self.hit(Act::LeftPaw);
        } else if m.right_clicks > 0 {
            self.hit(Act::RightPaw);
        } else if m.other_clicks > 0 {
            self.hit(Act::BothPaws);
        } else if self.dragging {
            self.state.play(Act::Drag, false);
        } else if let Some(v) = m.volume {
            self.state.loudness = v;
            self.hit(Act::Meow);
            if act == Act::Meow {
                self.advance(0.13, body); // 本来就在说话：跳过开头
            }
        } else if act.duration().is_some() && !self.state.finished() && !interruptible {
            // 让一次性动作做完
        } else if self.scroll_idle < 0.32 && (m.scroll != 0.0 || act == Act::Roll) {
            if act != Act::Roll {
                self.cue = Some(Act::Roll);
            }
            self.state.play(Act::Roll, false);
        } else if moving {
            let fast = if act == Act::Run { 190.0 } else { 260.0 };
            let next = if unit > fast { Act::Run } else { Act::Walk };
            self.state.play(next, false);
        } else if m.busy {
            self.state.play(Act::Loading, false);
        } else if self.typing_active {
            if act == Act::Sleep {
                self.state.play(Act::Wake, false);
            } else {
                self.state.play(Act::Type, false);
            }
        } else if act == Act::Sleep && self.idle < 0.1 {
            self.state.play(Act::Wake, false);
        } else if self.idle > sleep_after && self.allow_sleep {
            self.state.play(Act::Sleep, false);
        } else if self.toy != Plaything::None && self.ball.is_none() && self.calm > self.play_from {
            self.state.toys = self.toy.clone();
            if self.calm < self.play_from + self.play_for {
                if self.state.act != Act::Play {
                    let picked = self.toys.resolve(&self.toy, &mut self.toy_rng);
                    self.state.play_toy_spec(picked, false);
                }
            } else {
                self.play_from = self.calm + self.toy_rng.range(8.0, 14.0);
                self.play_for = self.toy_rng.range(14.0, 20.0);
                self.state.play(Act::Sit, false);
            }
        } else if self.state.bat.is_some() {
            if self.state.idle_move.is_some() {
                self.state.play(if self.idle > 6.0 { Act::Sit } else { Act::Idle }, true);
            } else if self.idle > 6.0 {
                self.state.play(Act::Sit, false);
            } else {
                self.state.play(Act::Idle, false);
            }
        } else if act == Act::Idle && self.state.idle_move.is_some() {
            let m = self.state.idle_move.as_ref().unwrap();
            if !self.idle_moves
                || !self.enabled_idle_moves.contains(m.id())
                || self.moves.get(m.id()).is_none()
                || self.ball.is_some()
                || self.food.is_some()
                || self.state.t >= m.duration()
            {
                self.state.play(if self.idle > 6.0 { Act::Sit } else { Act::Idle }, true);
                self.next_idle_move = self.idle + self.idle_rng.range(10.0, 20.0);
            }
        } else if self.has_idle_moves()
            && self.ball.is_none()
            && self.food.is_none()
            && self.idle >= self.next_idle_move
            && self.calm >= 3.0
        {
            if let Some(m) = self.moves.pick(
                &mut self.idle_rng,
                self.last_idle_move.as_deref(),
                false,
                None,
                &self.enabled_idle_moves,
            ) {
                let dur = f64::from(m.duration());
                self.last_idle_move = Some(m.id().to_owned());
                self.state.play(Act::Idle, true);
                self.state.idle_move = Some(m);
                self.next_idle_move = self.idle + dur + self.idle_rng.range(10.0, 20.0);
            } else {
                self.next_idle_move = self.idle + self.idle_rng.range(10.0, 20.0);
            }
        } else if self.idle > 6.0 {
            if self.idle > self.next_stretch {
                self.next_stretch = self.idle + self.rng.range(14.0, 24.0);
                self.state.play(Act::Stretch, true);
            } else {
                self.state.play(Act::Sit, false);
            }
        } else {
            self.state.play(Act::Idle, false);
        }
    }
}
