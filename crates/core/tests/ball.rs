//! 追用户扔出的毛线球。球的滚动规则与 `cat-effects` 的 `Yarn` 相同。
use cat_core::{math::*, *};

const DT: f64 = 1. / 60.;
const AREA: Screen = Screen { min: p2(0., 0.), max: p2(1920., 1040.) };
const HOME: P2 = p2(900., 500.);

struct Desk {
    f: Follower,
    ball: Option<Ball>,
    hits: u32,
}

impl Desk {
    fn new(seed: u64) -> Self {
        let mut f = Follower::new(builtins()[0].anchor, seed);
        f.size = 0.72;
        f.jump(HOME);
        let mut d = Self { f, ball: None, hits: 0 };
        d.go(2., HOME);
        d
    }
    fn toss(&mut self, vx: f64, vy: f64) {
        self.ball = Some(Ball { pos: HOME, vel: p2(vx, vy), grabbed: false, area: Some(AREA) });
    }
    fn step(&mut self, m: MouseSample) {
        if let Some(b) = self.ball.as_mut().filter(|b| !b.grabbed) {
            roll(b, DT);
        }
        self.f.ball = self.ball;
        let old = self.f.pos;
        self.f.step(DT, &m, &mut ());
        let moved = hypot(self.f.pos.x - old.x, self.f.pos.y - old.y);
        if self.f.playing_ball() {
            assert!(!self.f.can_step_aside());
            assert!(moved <= self.f.chase_limit * DT + 1e-6, "玩球时瞬移 {moved}");
        }
        if let (Some(v), Some(b)) = (self.f.ball_hit, self.ball.as_mut()) {
            b.vel = v;
            self.hits += 1;
        }
    }
    fn go(&mut self, secs: f64, p: P2) {
        for _ in 0..(secs / DT).round() as usize {
            self.step(MouseSample { p, ..Default::default() });
        }
    }
    /// 直到 `done`，返回用了多少秒。
    fn until(&mut self, what: &str, most: f64, done: impl Fn(&Desk) -> bool) -> f64 {
        for n in 0..(most / DT) as usize {
            if done(self) {
                return n as f64 * DT;
            }
            self.go(DT, HOME);
        }
        panic!("{most} 秒内没有{what}：{:?}", self.f.state.act);
    }
}

fn roll(b: &mut Ball, dt: f64) {
    let k = (-1.5 * dt).exp();
    b.pos.x += b.vel.x * (1. - k) / 1.5;
    b.pos.y += b.vel.y * (1. - k) / 1.5;
    (b.vel.x, b.vel.y) = (b.vel.x * k, b.vel.y * k);
    let s = b.area.unwrap_or(AREA);
    for (x, v, lo, hi) in
        [(&mut b.pos.x, &mut b.vel.x, s.min.x, s.max.x), (&mut b.pos.y, &mut b.vel.y, s.min.y, s.max.y)]
    {
        if *x < lo + 17. || *x > hi - 17. {
            *v = -*v * 0.7;
            *x = x.clamp(lo + 17., hi - 17.);
        }
    }
    if hypot(b.vel.x, b.vel.y) < 3. {
        b.vel = p2(0., 0.);
    }
}

#[test]
fn chases_bats_returns_and_plays_again_later() {
    for seed in 0..12 {
        for (vx, vy) in [(500., 100.), (-600., -250.), (400., 300.)] {
            let mut d = Desk::new(seed);
            d.toss(vx, vy);
            let start = d.until("开始追", 1., |d| d.f.playing_ball());
            assert!(start < 0.6);
            d.until("拨到球", 5., |d| d.hits > 0);
            let played = d.until("玩够", 17., |d| !d.f.playing_ball());
            assert!((3. ..16.).contains(&played), "玩了 {played}");
            assert!(d.hits >= 5, "种子 {seed} 只拨了 {} 次", d.hits);
            d.until("回到光标", 4., |d| d.f.gap < 40. && !d.f.catching_up());
            // 歇一阵再去，不会一直追
            d.f.allow_sleep = false;
            let rest = d.until("再去玩", 45., |d| d.f.playing_ball());
            assert!(rest > 10., "只歇了 {rest}");
        }
    }
}

#[test]
fn moving_clicking_and_scrolling_bring_it_back_at_once() {
    let far = p2(HOME.x - 300., HOME.y);
    let at = |p| MouseSample { p, ..Default::default() };
    for wait in [0.6, 1.2, 2.1, 3.3, 5.4] {
        for input in [
            at(far),
            MouseSample { left_clicks: 1, ..at(HOME) },
            MouseSample { right_clicks: 1, ..at(HOME) },
            MouseSample { scroll: 1., ..at(HOME) },
        ] {
            let mut d = Desk::new(4);
            d.toss(550., 150.);
            d.until("开始追", 1., |d| d.f.playing_ball());
            d.go(wait, HOME);
            assert!(d.f.playing_ball());
            d.step(input);
            assert!(!d.f.playing_ball(), "{wait}");
            for _ in 0..90 {
                d.step(at(input.p));
            }
            assert!(d.f.gap < 45., "{wait} 离光标还有 {}", d.f.gap);
        }
        // 手抖不算
        let mut d = Desk::new(4);
        d.toss(550., 150.);
        for n in 0..240 {
            d.step(at(p2(HOME.x + (n % 3) as f64, HOME.y - (n % 2) as f64 * 2.)));
        }
        assert!(d.f.playing_ball() && d.hits > 0);
    }
}

#[test]
fn removed_or_out_of_reach_ball_ends_the_game() {
    let mut d = Desk::new(1);
    d.toss(500., 0.);
    d.until("拨到球", 6., |d| d.hits > 0);
    d.ball = None;
    d.go(0.2, HOME);
    assert!(d.f.playing_ball(), "先停一下，不是立刻掉头");
    d.go(2.5, HOME);
    assert!(!d.f.playing_ball() && d.f.gap < 40.);

    // 从一开始就在另一块屏幕
    let mut d = Desk::new(1);
    d.toss(500., 0.);
    d.ball.as_mut().unwrap().area = None;
    d.go(20., HOME);
    assert!(d.hits == 0 && !d.f.playing_ball());
    // 拿回来就去玩，中途被带走就回来
    d.ball.as_mut().unwrap().area = Some(AREA);
    d.until("拨到球", 6., |d| d.hits > 0);
    d.ball.as_mut().unwrap().area = None;
    d.go(3., HOME);
    assert!(!d.f.playing_ball() && d.f.gap < 40.);
}

#[test]
fn watches_while_the_user_holds_the_ball() {
    let mut d = Desk::new(2);
    d.toss(500., 0.);
    d.until("拨到球", 6., |d| d.hits > 0);
    let hits = d.hits;
    let mut p = d.ball.unwrap().pos;
    // 移到球上，抓起来拖动
    for n in 0..60 {
        p.x += if n < 30 { 4. } else { -4. };
        let b = d.ball.as_mut().unwrap();
        (b.grabbed, b.pos, b.vel) = (true, p, p2(0., 0.));
        d.step(MouseSample { p, left: true, left_clicks: (n == 0) as u32, ..Default::default() });
        assert_eq!(d.f.ball_hit, None);
        if n > 0 {
            assert!(d.f.playing_ball() && d.f.state.act == Act::Idle);
        }
    }
    let feet = d.f.pos;
    let b = d.ball.as_mut().unwrap();
    (b.grabbed, b.vel) = (false, p2(-500., 100.));
    d.go(0.2, p);
    assert_eq!(d.f.pos, feet);
    d.go(5., p);
    assert!(d.hits > hits, "松手后应接着追");
}

#[test]
fn pet_leaves_home_plays_and_walks_back() {
    let mut d = Desk::new(3);
    d.f.set_home(Some(HOME));
    d.toss(500., 100.);
    let mut far: f64 = 0.;
    // 其他窗口里的鼠标操作不影响桌宠
    for n in 0..60 * 17 {
        let p = p2(300. + (n % 200) as f64, 50.);
        d.step(MouseSample { p, left_clicks: (n % 40 == 0) as u32, ..Default::default() });
        far = far.max(hypot(d.f.pos.x - HOME.x, d.f.pos.y - HOME.y));
        assert_eq!(d.f.home(), Some(HOME));
    }
    assert!(d.hits >= 5 && far > 150.);
    d.ball = None;
    d.go(20., p2(300., 50.));
    assert_eq!(d.f.pos, HOME);
}

#[test]
fn food_typing_and_dizziness_come_first() {
    let mut d = Desk::new(5);
    d.f.set_home(Some(HOME));
    d.toss(300., 0.);
    d.until("拨到球", 6., |d| d.hits > 0);
    assert!(d.f.feed(p2(HOME.x - 80., HOME.y)));
    d.go(0.1, p2(0., 0.));
    assert!(!d.f.playing_ball());
    d.until("吃到", 15., |d| d.f.state.act == Act::Eat);

    let mut d = Desk::new(5);
    d.f.keyboard_interact = true;
    d.toss(500., 0.);
    d.until("拨到球", 6., |d| d.hits > 0);
    for n in 0..180 {
        d.step(MouseSample { p: HOME, typed: n % 8 == 0, ..Default::default() });
    }
    assert_eq!(d.f.state.act, Act::Type);

    let mut d = Desk::new(5);
    d.toss(500., 0.);
    d.go(1.5, HOME);
    for n in 0..60 {
        let x = if n / 3 % 2 == 0 { 100. } else { 0. };
        d.step(MouseSample { p: p2(HOME.x + x, HOME.y), ..Default::default() });
        if d.f.state.act == Act::Fall {
            break;
        }
    }
    assert!(d.f.state.act == Act::Fall && !d.f.playing_ball());
    d.go(2.4, HOME);
    assert_eq!(d.f.state.act, Act::Fall);
}

#[test]
fn a_toss_wakes_it_first() {
    for pet in [false, true] {
        let mut d = Desk::new(6);
        d.f.toy = Plaything::None;
        d.f.set_home(pet.then_some(HOME));
        d.go(45., HOME);
        assert_eq!(d.f.state.act, Act::Sleep);
        d.toss(500., 0.);
        let mut acts = vec![];
        for _ in 0..180 {
            let (old, waking) = (d.f.pos, d.f.state.act == Act::Wake && !d.f.state.finished());
            d.go(DT, HOME);
            assert!(!waking || d.f.pos == old, "还没醒就跑了");
            if acts.last() != Some(&d.f.state.act) {
                acts.push(d.f.state.act);
            }
        }
        acts.retain(|a| *a != Act::Sleep);
        assert_eq!(acts[0], Act::Wake, "{pet}");
        assert!(!acts.contains(&Act::Stretch) && d.f.playing_ball(), "{pet} {acts:?}");
    }
}

/// 桌面有球时不出现第二个；没有球时和从来没有这个功能时一样。
#[test]
fn never_two_balls() {
    for toy in [Plaything::Yarn, Plaything::Any, Plaything::Mouse, Plaything::None] {
        for area in [Some(AREA), None] {
            let mut d = Desk::new(8);
            d.f.toy = toy.clone();
            // 正拿着玩具时扔出球
            if toy != Plaything::None {
                d.until("拿出玩具", 20., |d| d.f.state.act == Act::Play);
            }
            d.toss(400., 0.);
            d.ball.as_mut().unwrap().area = area;
            d.go(0.5, HOME);
            for _ in 0..60 * 60 {
                d.go(DT, HOME);
                assert_ne!(d.f.state.act, Act::Play);
                assert!(d.f.state.toy_show < 0.01);
            }
            assert_eq!(d.hits > 0, area.is_some(), "{toy:?}");
        }
    }
    let mut d = Desk::new(8);
    d.f.toy = Plaything::Yarn;
    d.until("拿出玩具", 20., |d| d.f.state.act == Act::Play);
}

/// 醒后活动时也不能拿出第二个。
#[test]
fn waking_up_does_not_bring_a_second_ball() {
    for seed in 0..12 {
        let mut d = Desk::new(seed);
        d.f.toy = Plaything::Yarn;
        d.f.sleep_wait = 5.;
        d.toss(400., 0.);
        d.ball.as_mut().unwrap().area = None;
        d.f.state.play(Act::Sleep, true);
        for _ in 0..500 {
            d.go(DT, p2(100., 100.));
            assert_ne!(d.f.state.act, Act::Play);
        }
    }
}
