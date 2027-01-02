use cat_core::{math::*, *};
type P = (f64, f64);
fn feat(d: &Drawing) -> Vec<P> {
    match d {
        Drawing::Rig(r) => [r.head, r.ear_top, r.paw].iter().map(|p| (p.x as f64, p.y as f64)).collect(),
        Drawing::Picture(p) => {
            // 图片四角
            let (s, c) = (p.rotation.sin(), p.rotation.cos());
            [(-0.5, 0.0), (0.5, 0.0), (-0.5, 1.0), (0.5, 1.0), (0.0, 1.0)]
                .iter()
                .map(|&(x, y): &(f32, f32)| {
                    let (x, y) = (x * p.side * p.scale[0], (y - p.foot) * p.side * p.scale[1]);
                    ((p.at[0] + x * c - y * s) as f64, (p.at[1] + x * s + y * c) as f64)
                })
                .collect()
        }
    }
}

const DT: f64 = 1.0 / 60.0;
fn check(cat: &mut Follower, body: &mut Puppet, input: MouseSample, name: &str, n: usize) {
    let before = cat.state.clone();
    let drawing = body.draw(&before);
    cat.step(DT, &input, body);
    compare(&before, drawing, &cat.state, body.draw(&cat.state), name, n);
}
fn compare(prev: &State, before: Drawing, state: &State, after: Drawing, name: &str, n: usize) {
    let was = prev.act;
    let heading = prev.heading + prev.spin();
    let roll = prev.roll_angle;

    let act = state.act;
    let dist = feat(&before).iter().zip(feat(&after)).map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1)).fold(0.0, f64::max);
    // 60 Hz：正常跑动约 12，翻滚约 17。图片转晕每帧转 π/12，角点走约 14.4。
    let (limit, turn, max_turn) = match (&before, &after) {
        (Drawing::Picture(a), Drawing::Picture(b)) => (15.01, wrap_angle(b.rotation - a.rotation), 16.01 / 60.0),
        _ => {
            assert!(wrap_angle(state.roll_angle - roll).abs() <= 16.01 / 60.0);
            // 转晕两圈 smoothstep 的峰值为 1.5 × 4π / 0.8 rad/s。
            (17.5, wrap_angle(state.heading + state.spin() - heading), if act == Act::Fall { 0.394 } else { 0.251 })
        }
    };
    assert!(dist <= limit && turn.abs() <= max_turn, "{name} #{n} {was:?}->{act:?} distance={dist} turn={turn}");
}

fn run(name: &str, c: &Character, secs: f64, f: &dyn Fn(f64, usize) -> MouseSample) {
    for seed in 0..6 {
        let mut cat = Follower::new(c.anchor, seed);
        cat.size = 0.72;
        cat.toy = Plaything::Yarn;
        let mut body = Puppet::new(c);
        cat.jump(f(0., 0).p);
        body.snap(&cat.state);
        for n in 0..(secs / DT) as usize {
            check(&mut cat, &mut body, f(n as f64 * DT + seed as f64 * 0.013, n), name, n);
        }
    }
}

fn sample_picture() -> Character {
    Character {
        id: "picture".into(),
        name: "Picture".into(),
        category: Category::Custom,
        word: "POP!".into(),
        voice: None,
        purr: None,
        accent: [0.9, 0.7, 0.2],
        anchor: Anchor { reach: 33.0, scale: 1.0 },
        look: Look::Picture(PictureSpec {
            file: "sticker.png".into(),
            png: Vec::new(),
            placement: Placement::Centered,
            outline: [0.98, 0.98, 0.97],
            outline_width: 1.0,
        }),
        outfit: Outfit::default(),
    }
}

fn with_picture(ids: &[&str]) -> Vec<Character> {
    let mut out: Vec<_> = builtins().into_iter().filter(|c| ids.contains(&c.id.as_str())).collect();
    out.push(sample_picture());
    out
}

#[test]
fn mouse_scripts() {
    let at = |x: f64, y: f64| MouseSample { p: p2(x, y), ..Default::default() };
    for c in with_picture(&["midnight", "corgi", "frenchie"]) {
        let c = &c;
        run("swipe up/down", c, 6.0, &|t, _| at(500.0, 500.0 + if (t % 1.0) < 0.5 { 0.0 } else { 400.0 }));
        run("swipe up/down smooth", c, 6.0, &|t, _| at(500.0, 500.0 + 200.0 * libm::sin(t * 9.0)));
        run("swipe left/right", c, 6.0, &|t, _| at(500.0 + if (t % 1.0) < 0.5 { 0.0 } else { 400.0 }, 500.0));
        run("wheel bursts, reversing", c, 8.0, &|t, n| MouseSample {
            scroll: if t % 1.0 < 0.35 && n % 4 == 0 {
                if (t as i64) % 2 == 0 {
                    3.0
                } else {
                    -3.0
                }
            } else {
                0.0
            },
            ..at(500.0, 500.0)
        });
        run("wheel flick then again", c, 8.0, &|t, n| MouseSample {
            scroll: if t % 0.55 < 0.05 && n % 2 == 0 { 3.0 } else { 0.0 },
            ..at(500.0, 500.0)
        });
        run("click during purr/fall", c, 12.0, &|t, n| {
            let k = t % 6.0;
            let mut m = at(
                500.0
                    + if k < 0.8 {
                        if n / 3 % 2 == 0 {
                            0.0
                        } else {
                            80.0
                        }
                    } else {
                        0.0
                    },
                500.0,
            );
            if (k > 1.0 && k < 1.02) || (k > 1.4 && k < 1.42) {
                m.left_clicks = 1;
                m.left = true;
            }
            m
        });
        run("instant reverse", c, 3., &|_, n| MouseSample {
            scroll: if n % 36 < 18 { 4. } else { -4. },
            ..at(500., 500.)
        });
        run("clicks", c, 8.0, &|t, n| MouseSample {
            left_clicks: (n % 23 == 0) as _,
            left: t % 1.0 < 0.1,
            ..at(500.0, 500.0)
        });
        run("idle 80s", c, 80.0, &|_, _| at(500.0, 500.0));
    }
}

#[test]
fn interruptions_chase_and_food() {
    for c in with_picture(&["midnight", "corgi"]) {
        let c = &c;
        for act in [Act::Purr, Act::Fall] {
            let mut cat = Follower::new(c.anchor, 7);
            let mut body = Puppet::new(c);
            cat.jump(cat.pos);
            body.snap(&cat.state);
            let width = if act == Act::Fall { 100. } else { 30. };
            let mut origin = cat.pos;
            for n in 0..60 {
                origin = cat.pos;
                check(
                    &mut cat,
                    &mut body,
                    MouseSample { p: p2(400. + if n / 3 % 2 == 0 { width } else { 0. }, 400.), ..Default::default() },
                    "shake",
                    n,
                );
                if cat.state.act == act {
                    break;
                }
            }
            assert_eq!(cat.state.act, act);
            let far = MouseSample { p: p2(8000., -1800.), ..Default::default() };
            for n in 0..160 {
                if cat.state.finished() {
                    break;
                }
                let input = if n == 50 {
                    MouseSample { left: true, left_clicks: 1, ..far }
                } else if n == 60 {
                    MouseSample { scroll: 6., ..far }
                } else if act == Act::Purr {
                    MouseSample { p: cat.pos, ..Default::default() }
                } else {
                    far
                };
                check(&mut cat, &mut body, input, "interrupt", n);
                if act == Act::Purr && n == 50 {
                    assert_eq!(cat.state.act, Act::LeftPaw);
                    for i in 0..30 {
                        check(&mut cat, &mut body, far, "resume", i);
                    }
                    break;
                }
                assert_eq!(cat.state.act, act);
                if act == Act::Fall {
                    assert_eq!(cat.pos, origin);
                }
            }
            if act == Act::Fall {
                for n in 0..450 {
                    let old = cat.pos;
                    check(&mut cat, &mut body, far, "chase", n);
                    if n == 0 {
                        assert!(matches!(cat.state.act, Act::Walk | Act::Sit));
                    }
                    assert!(hypot(cat.pos.x - old.x, cat.pos.y - old.y) <= 1600. * DT + 1e-6);
                }
                assert!(cat.gap < 40.);
            }
        }
        let mut cat = Follower::new(c.anchor, 7);
        let mut body = Puppet::new(c);
        let home = cat.pos;
        cat.set_home(Some(home));
        body.snap(&cat.state);
        assert!(cat.feed(p2(600., 470.)));
        let mut ate = false;
        for n in 0..480 {
            check(&mut cat, &mut body, MouseSample::default(), "food", n);
            ate |= cat.state.act == Act::Eat;
        }
        assert!(ate);
        assert_eq!(cat.pos, home);
    }
}

#[test]
fn first_frame_between_all_actions() {
    for c in &builtins() {
        let mut body = Puppet::new(c);
        let mut rng = Rng::new(1);
        for from in Act::ALL {
            for to in Act::ALL {
                for n in [5, 17, 37, 56, 103] {
                    let prev = State::still(from, n as f32 / 60., -2.3, 2.4);
                    body.snap(&prev);
                    let before = body.draw(&prev);
                    let mut state = prev.clone();
                    state.play(to, true);
                    state.step(DT as f32, &mut rng);
                    body.tick(&state, DT as f32);
                    compare(&prev, before, &state, body.draw(&state), &c.id, n);
                }
            }
        }
    }
}

#[test]
fn typing_transitions_are_smooth() {
    let at = |x: f64, y: f64| MouseSample { p: p2(x, y), ..Default::default() };
    for c in with_picture(&["midnight", "bunny", "corgi"]) {
        let c = &c;
        // 1. 跟随模式：闲置玩具 -> 打字 -> 变速连打 -> 停手收起 -> 再打字 -> 鼠标移动/点击/滚轮打断
        let mut cat = Follower::new(c.anchor, 7);
        cat.size = 0.72;
        cat.toy = Plaything::Yarn;
        cat.keyboard_interact = true;
        let mut body = Puppet::new(c);
        cat.jump(p2(500., 500.));
        body.snap(&cat.state);
        for n in 0..1600 {
            let input = match n {
                0..900 => at(500., 500.),                                             // 进入 Play
                900..1020 => MouseSample { typed: n % 12 == 0, ..at(500., 500.) },    // 慢速打字打断玩具
                1020..1120 => MouseSample { typed: n % 2 == 0, ..at(500., 500.) },    // 高速连打
                1120..1260 => at(500., 500.),                                         // 停手自然收起
                1260..1340 => MouseSample { typed: n % 5 == 0, ..at(500., 500.) },    // 再次进入打字
                1340..1390 => at(820., 680.),                                         // 突然大范围移动打断
                1390..1460 => MouseSample { typed: n % 4 == 0, ..at(820., 680.) },    // 停稳后再打字
                1460 => MouseSample { left: true, left_clicks: 1, ..at(820., 680.) }, // 点击打断
                1461..1520 => MouseSample { typed: n % 5 == 0, ..at(820., 680.) },    // 再进入打字
                1520..1550 => MouseSample { scroll: 5.0, ..at(820., 680.) },          // 滚轮打断
                _ => at(820., 680.),
            };
            check(&mut cat, &mut body, input, &format!("typing-follow-{}", c.id), n);
        }

        // 2. 睡眠唤醒后进入打字，以及桌面宠物模式原地打字与投喂打断
        let mut cat = Follower::new(c.anchor, 9);
        cat.size = 0.72;
        cat.keyboard_interact = true;
        cat.set_home(Some(p2(400., 400.)));
        let mut body = Puppet::new(c);
        body.snap(&cat.state);
        for n in 0..2700 {
            check(&mut cat, &mut body, at(900., 900.), &format!("typing-sleep-{}", c.id), n);
        }
        assert_eq!(cat.state.act, Act::Sleep);
        for n in 0..240 {
            let input = MouseSample { typed: n < 120 && n % 6 == 0, ..at(900., 900.) };
            check(&mut cat, &mut body, input, &format!("typing-wake-desktop-{}", c.id), n);
        }
    }
}

#[test]
fn sleep_pause_run_and_bat() {
    for c in with_picture(&["midnight", "shiba"]) {
        let c = &c;
        run("sleep and chase", c, 91., &|t, _| MouseSample {
            p: if t < 82. { p2(0., 0.) } else { p2(1920., 1080.) },
            ..Default::default()
        });
    }
}

/// 睡醒和晕倒后的每种活动，直到追上光标。
#[test]
fn every_wake_activity_is_smooth() {
    for c in with_picture(&["midnight", "bunny", "corgi"]) {
        let c = &c;
        for (from, waits) in [(Act::Sleep, [0., 1., 1.5, 2.5, 3.5, 5.]), (Act::Fall, [0., 1., 1.5, 2.5, 3.5, 5.])] {
            for (wait, toy) in waits.iter().flat_map(|w| [(w, Plaything::Any), (w, Plaything::None)]) {
                let mut cat = Follower::new(c.anchor, 5);
                cat.size = 0.72;
                cat.toy = toy;
                (cat.sleep_wait, cat.fall_wait) = (*wait, *wait);
                let mut body = Puppet::new(c);
                for round in 0..6 {
                    let to = if round % 2 == 0 { p2(900., 500.) } else { p2(0., 0.) };
                    cat.state.play(from, true);
                    cat.state.t = 2.59;
                    for _ in 0..60 {
                        body.tick(&cat.state, DT as f32);
                    }
                    for n in 0..540 {
                        check(&mut cat, &mut body, MouseSample { p: to, ..Default::default() }, "activity", n);
                    }
                    assert!(cat.gap < 40.);
                }
            }
        }
    }
}

/// 伸爪途中任意一帧被打断都要平滑收回。
#[test]
fn interrupted_bats_are_smooth() {
    let at = |x: f64| MouseSample { p: p2(x, 500.), ..Default::default() };
    for c in &builtins() {
        for (kind, stop) in (0..5).flat_map(|k| (1..100).step_by(7).map(move |s| (k, s))) {
            let mut cat = Follower::new(c.anchor, 7);
            cat.size = 0.72;
            cat.keyboard_interact = true;
            cat.jump(p2(500., 500.));
            let mut body = Puppet::new(c);
            body.snap(&cat.state);
            let mut batting = 0;
            for n in 0..700 {
                check(&mut cat, &mut body, at(500.), "bat", n);
                batting += cat.state.bat.is_some() as usize;
                if batting == stop {
                    break;
                }
            }
            for n in 0..60 {
                let input = match kind {
                    0 => at(500. + 8. * n as f64),
                    1 => MouseSample { left: n < 8, left_clicks: (n == 0) as u32, ..at(500.) },
                    2 => MouseSample { scroll: if n < 10 { 4. } else { 0. }, ..at(500.) },
                    3 => MouseSample { typed: n % 5 == 0, ..at(500.) },
                    _ => MouseSample { busy: true, ..at(500.) },
                };
                check(&mut cat, &mut body, input, "bat interrupted", n);
            }
        }
    }
}

/// 球的滚动只需大致像样，规则见 `ball.rs`。
fn roll(b: &mut Ball) {
    let s = b.area.unwrap();
    b.pos = p2(b.pos.x + b.vel.x * DT, b.pos.y + b.vel.y * DT);
    if b.pos.x < s.min.x + 17. || b.pos.x > s.max.x - 17. {
        b.vel.x *= -0.7;
    }
    if b.pos.y < s.min.y + 17. || b.pos.y > s.max.y - 17. {
        b.vel.y *= -0.7;
    }
    b.pos = p2(b.pos.x.clamp(s.min.x + 17., s.max.x - 17.), b.pos.y.clamp(s.min.y + 17., s.max.y - 17.));
    let k = libm::exp(-1.5 * DT);
    b.vel = p2(b.vel.x * k, b.vel.y * k);
}

/// 跑、扑、拨、返回，以及任意时刻被打断，都没有硬切。
#[test]
fn chasing_the_ball_is_smooth() {
    let area = Screen { min: p2(0., 0.), max: p2(1400., 900.) };
    let at = |x: f64| MouseSample { p: p2(x, 450.), ..Default::default() };
    for c in &builtins() {
        // 0 玩到自己回来；其余依次为移动、点击、滚动、收起、抓走、打字、改音量
        for (kind, stop) in (0..8).flat_map(|k| (0..if k == 0 { 2 } else { 9 }).map(move |s| (k, 60 + s * 31))) {
            let mut cat = Follower::new(c.anchor, stop as u64);
            cat.size = 0.72;
            cat.keyboard_interact = true;
            let pet = kind == 0 && stop == 60;
            cat.jump(p2(700., 450.));
            cat.set_home(pet.then_some(p2(700., 450.)));
            let mut body = Puppet::new(c);
            body.snap(&cat.state);
            let sign = if stop % 2 == 0 { 1. } else { -1. };
            let mut ball =
                Some(Ball { pos: p2(700., 450.), vel: p2(500. * sign, 200.), grabbed: false, area: Some(area) });
            let mut seen = std::collections::HashSet::new();
            for n in 0..if kind == 0 { 1300 } else { stop + 150 } {
                let mut input = at(700.);
                if kind > 0 && n >= stop {
                    let i = n - stop;
                    match kind {
                        1 => input = at(700. - 12. * i.min(40) as f64),
                        2 => (input.left, input.left_clicks) = (i < 8, (i == 0) as u32),
                        3 => input.scroll = if i < 12 { 3. } else { 0. },
                        4 => ball = None,
                        5 => {
                            let b = ball.as_mut().unwrap();
                            b.grabbed = i < 50;
                            if i < 50 {
                                b.vel = p2(0., 0.);
                                b.pos.y = (b.pos.y + 6.).min(880.);
                            }
                            input = MouseSample { p: b.pos, left: i < 50, ..Default::default() };
                        }
                        6 => input.typed = i % 6 == 0,
                        _ => input.volume = (i == 0).then_some(0.8),
                    }
                }
                if let Some(b) = ball.as_mut().filter(|b| !b.grabbed) {
                    roll(b);
                }
                cat.ball = ball;
                let old = cat.pos;
                check(&mut cat, &mut body, input, &format!("ball {} {kind} {stop}", c.id), n);
                if cat.playing_ball() {
                    assert!(hypot(cat.pos.x - old.x, cat.pos.y - old.y) <= 1600. * DT + 1e-6);
                }
                if let (Some(v), Some(b)) = (cat.ball_hit, ball.as_mut()) {
                    b.vel = v;
                }
                seen.insert(cat.state.act);
            }
            if kind == 0 {
                for act in [Act::Run, Act::Pounce, Act::Swat] {
                    assert!(seen.contains(&act), "{} 没有 {act:?}", c.id);
                }
            }
        }
    }
}

#[test]
fn idle_moves_enter_finish_and_yield() {
    for c in builtins() {
        for m in MoveLibrary::builtin().items() {
            // 覆盖站立/坐姿进入、完整自然结束、以及中途被奔跑/拍爪/打字/进食/玩耍/坐下打断，四足、两足与图片角色均无硬切。
            for start_act in [Act::Idle, Act::Sit] {
                for (cut, next) in [
                    (1.0, Act::Idle),
                    (1.15, Act::Sit),
                    (0.5, Act::Run),
                    (0.58, Act::BothPaws),
                    (0.33, Act::Type),
                    (0.42, Act::Eat),
                    (0.67, Act::Play),
                ] {
                    let mut s = State::still(start_act, 1.0, -2.3, 1.6);
                    let mut body = Puppet::new(&c);
                    body.snap(&s);
                    let mut rng = Rng::new(1);
                    let end = (cut * m.duration() * 60.0).round() as usize;
                    let name = format!("{} {start_act:?}->{} cut={cut} to {next:?}", c.id, m.id());
                    for n in 0..end + 36 {
                        let before = s.clone();
                        let drawing = body.draw(&s);
                        if n == 0 {
                            s.play(Act::Idle, true);
                            s.idle_move = Some(m.clone());
                        }
                        if n == end {
                            s.play(next, true);
                            assert_eq!(s.idle_move, None);
                        }
                        s.step(DT as f32, &mut rng);
                        body.tick(&s, DT as f32);
                        compare(&before, drawing, &s, body.draw(&s), &name, n);
                    }
                }
            }
        }
    }

    // 真实 Follower 调度下（随机闲置 + 睡醒/晕倒等待 + 移动/点击/打字打断），四足和图片角色均无硬切。
    for c in with_picture(&["midnight", "bunny", "puppy", "corgi", "frenchie"]) {
        let c = &c;
        let mut cat = Follower::new(c.anchor, 7);
        cat.size = 0.72;
        cat.idle_moves = true;
        cat.keyboard_interact = true;
        cat.sleep_wait = 3.5;
        cat.fall_wait = 3.5;
        cat.jump(p2(500.0, 500.0));
        let mut body = Puppet::new(c);
        body.snap(&cat.state);
        let at = |x: f64, y: f64| MouseSample { p: p2(x, y), ..Default::default() };
        let mut saw_idle_move = false;
        for n in 0..1800 {
            let input = match n {
                720 => at(760.0, 520.0),
                721..780 => at(760.0, 520.0),
                1200 => MouseSample { left: true, left_clicks: 1, ..at(760.0, 520.0) },
                1450..1500 => MouseSample { typed: n % 5 == 0, ..at(760.0, 520.0) },
                _ if n < 720 => at(500.0, 500.0),
                _ => at(760.0, 520.0),
            };
            check(&mut cat, &mut body, input, &format!("follower-idle-{}", c.id), n);
            saw_idle_move |= cat.state.idle_move.is_some();
        }
        assert!(saw_idle_move, "{} 应触发至少一次闲置小动作", c.id);

        // 睡醒与晕倒后用闲置小动作填充等待时间，直到追上光标。
        for from in [Act::Sleep, Act::Fall] {
            for round in 0..6 {
                let to = if round % 2 == 0 { p2(900.0, 500.0) } else { p2(100.0, 200.0) };
                cat.state.play(from, true);
                cat.state.t = 2.59;
                for _ in 0..60 {
                    body.tick(&cat.state, DT as f32);
                }
                for n in 0..540 {
                    check(&mut cat, &mut body, at(to.x, to.y), &format!("wake-idle-{}", c.id), n);
                }
            }
        }
    }
}

/// 从投影后的 `Prim` 端点反算角色局部坐标 (x 向前, y 向左, z 向上)。
fn unproject_local(pt: [f32; 4], heading: f32) -> (f32, f32, f32) {
    const CAM_SIN: f32 = 0.42;
    const CAM_COS: f32 = 0.9075;
    let denom = CAM_SIN * CAM_SIN + CAM_COS * CAM_COS;
    let wx = pt[0] - ORIGIN.0;
    let py = pt[1] - ORIGIN.1;
    let pd = pt[2];
    let wy = (py * CAM_SIN - pd * CAM_COS) / denom;
    let wz = (py * CAM_COS + pd * CAM_SIN) / denom;
    let (sh, ch) = (sin(heading), cos(heading));
    (wx * ch + wy * sh, -wx * sh + wy * ch, wz)
}

#[test]
fn loaf_tail_rests_on_ground_across_idle_phases() {
    // 覆盖待机尾巴摆动（sin(1.7*t) 周期 ~3.7s、sin(1.1*t) 周期 ~5.7s）的完整相位。
    let start_times = [0.0f32, 0.75, 1.5, 2.25, 3.0, 3.85, 4.7, 5.6];
    let mut cape_outfit = Outfit::default();
    for (slot, id) in [
        (Slot::Head, "top-hat"),
        (Slot::Eyes, "sunglasses"),
        (Slot::Neck, "scarf"),
        (Slot::Body, "striped-shirt"),
        (Slot::Back, "cape"),
        (Slot::Feet, "rain-boots"),
    ] {
        cape_outfit.set(slot, Some(Worn::new(id)));
    }
    let mut bag_outfit = Outfit::default();
    for (slot, id) in [
        (Slot::Head, "beanie"),
        (Slot::Eyes, "round-glasses"),
        (Slot::Neck, "bow"),
        (Slot::Body, "sweater"),
        (Slot::Back, "backpack"),
        (Slot::Feet, "sneakers"),
    ] {
        bag_outfit.set(slot, Some(Worn::new(id)));
    }

    for c in builtins() {
        let Look::Quadruped(spec) = &c.look else { continue };
        let is_long_tail = matches!(spec.tail, quadruped::Tail::Long { .. });

        for heading in [-0.94f32, -2.55] {
            let view_side = if cos(heading) <= 0.0 { 1.0 } else { -1.0 };
            let mut tip_samples: Vec<(f32, f32, f32)> = Vec::new();

            for &start_time in &start_times {
                for outfit in [None, Some(&bag_outfit), Some(&cape_outfit)] {
                    let mut s = State::still(Act::Idle, start_time, heading, 1.6);
                    let mut body = Puppet::new(&c);
                    if let Some(o) = outfit {
                        assert!(body.wear(o, Wardrobe::builtin()).is_empty());
                    }
                    body.snap(&s);
                    let mut rng = Rng::new(1);

                    let loaf = MoveLibrary::builtin().get("loaf").unwrap().clone();
                    // 从当前待机相位切入揣手趴着，保留 s.time
                    s.play(Act::Idle, true);
                    s.idle_move = Some(loaf.clone());
                    let total = ((loaf.duration() + 0.5) * 60.0).round() as usize;
                    let end = (loaf.duration() * 60.0).round() as usize;

                    for n in 0..total {
                        let before = s.clone();
                        let drawing = body.draw(&s);
                        if n == end {
                            s.play(Act::Idle, true);
                        }
                        s.step(DT as f32, &mut rng);
                        body.tick(&s, DT as f32);
                        compare(&before, drawing, &s, body.draw(&s), &format!("loaf-{} t0={start_time}", c.id), n);

                        // 稳定趴下阶段：t ∈ [1.15, 3.25]
                        if s.idle_move.as_ref().is_some_and(|m| m.id() == "loaf") && s.t >= 1.15 && s.t <= 3.25 && n % 12 == 0 {
                            let Drawing::Rig(rig) = body.draw(&s) else { unreachable!() };
                            let tail_prims: Vec<_> =
                                rig.prims.iter().filter(|p| (p.info[0] - 9.0).abs() < 0.1).collect();
                            let cloth_prims: Vec<_> = rig
                                .prims
                                .iter()
                                .filter(|p| (p.info[0] - 10.0).abs() < 0.1 || (p.info[0] - 11.0).abs() < 0.1)
                                .collect();

                            if is_long_tail {
                                assert_eq!(tail_prims.len(), 18, "{} 应有 18 段长尾", c.id);
                                for (idx, tp) in tail_prims.iter().enumerate() {
                                    let (bx, by, bz) = unproject_local(tp.b, heading);
                                    // 尾巴根部起步低、第 2 节起全部贴在地面 z≈4.5，不得悬空
                                    let z_cap = if idx < 2 { 6.6 } else { 5.2 };
                                    assert!(
                                        bz >= 4.0 && bz <= z_cap,
                                        "{} t0={start_time} t={:.2} seg={idx} 尾巴未贴地: z={bz:.2}",
                                        c.id,
                                        s.t
                                    );
                                    // 外段尾巴绕向可见身侧，不向内穿入躯干或压上背饰/衣服
                                    if idx >= 5 {
                                        assert!(
                                            by * view_side > 8.0,
                                            "{} t0={start_time} t={:.2} seg={idx} 尾巴未绕向身侧: y={by:.2}",
                                            c.id,
                                            s.t
                                        );
                                        // 披风和背包位于背侧高位（z>=18），与贴地尾巴应有明显竖直间距
                                        for cp in &cloth_prims {
                                            let (_, _, caz) = unproject_local(cp.a, heading);
                                            let (_, _, cbz) = unproject_local(cp.b, heading);
                                            if caz.min(cbz) > 16.0 {
                                                let (cax, cay, _) = unproject_local(cp.a, heading);
                                                let (cbx, cby, _) = unproject_local(cp.b, heading);
                                                let mx = 0.5 * (cax + cbx);
                                                let my = 0.5 * (cay + cby);
                                                let mz = 0.5 * (caz + cbz);
                                                let d =
                                                    ((bx - mx).powi(2) + (by - my).powi(2) + (bz - mz).powi(2)).sqrt();
                                                assert!(
                                                    d > tp.b[3] + cp.b[3] * 0.5,
                                                    "{} t0={start_time} seg={idx} 尾巴与服装/背饰相撞: d={d:.2}",
                                                    c.id
                                                );
                                            }
                                        }
                                    }
                                    if idx == 17 && outfit.is_none() && (s.t - 2.0).abs() < 0.15 {
                                        tip_samples.push((bx, by, bz));
                                    }
                                }
                            } else {
                                // 绒球尾（兔/熊/仓鼠）在 dress() 之前写入，是第一个 Tail(9) 或白色 Trim(11) 图元
                                let tp = rig
                                    .prims
                                    .iter()
                                    .find(|p| (p.info[0] - 9.0).abs() < 0.1 || (p.info[0] - 11.0).abs() < 0.1)
                                    .unwrap_or_else(|| panic!("{} 应画出短尾", c.id));
                                let (_, _, bz) = unproject_local(tp.b, heading);
                                assert!(bz >= 10.0 && bz <= 26.0, "{} t0={start_time} 短尾高度异常: z={bz:.2}", c.id);
                            }
                        }
                    }
                }
            }

            if is_long_tail {
                assert!(tip_samples.len() >= start_times.len());
                let z_min = tip_samples.iter().map(|p| p.2).fold(f32::INFINITY, f32::min);
                let z_max = tip_samples.iter().map(|p| p.2).fold(f32::NEG_INFINITY, f32::max);
                assert!(z_max - z_min < 0.5, "{} 不同开始时刻的尾尖高度不一致: [{z_min:.2}, {z_max:.2}]", c.id);
                let y_min = tip_samples.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
                let y_max = tip_samples.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
                assert!(y_max - y_min < 6.0, "{} 不同开始时刻的尾尖横向摆动过大: [{y_min:.2}, {y_max:.2}]", c.id);
            }
        }
    }
}

/// 桌宠看着光标绕圈、跳到对侧，以及走回原位后转身，画面都不跳。
#[test]
fn pet_turns_without_jumps() {
    for c in with_picture(&["midnight", "puppy", "corgi", "duck"]) {
        let c = &c;
        let mut cat = Follower::new(c.anchor, 7);
        cat.size = 0.72;
        cat.idle_moves = true;
        cat.set_home(Some(cat.pos));
        let home = cat.pos;
        let mut body = Puppet::new(c);
        body.snap(&cat.state);
        for n in 0..5400 {
            let t = n as f64 * DT;
            let a = if t < 30. { t * 1.3 } else { (t / 1.7).floor() * 2.4 };
            if n % 900 == 600 {
                cat.feed(p2(home.x + 90. * libm::cos(a), home.y + 150.));
            }
            let p = p2(home.x + 90. * libm::cos(a), home.y + 30. + 80. * libm::sin(a));
            check(&mut cat, &mut body, MouseSample { p, ..Default::default() }, "pet", n);
        }
    }
}

// rig 按左前、右前、左后、右后生成 Part::Paw，检查实际绘制的两个前爪尖。
fn front_tips(body: &Puppet, state: &State) -> [(f32, f32); 2] {
    let Drawing::Rig(rig) = body.draw(state) else { unreachable!() };
    let mut paws = rig.prims.iter().filter(|p| p.info[0] == 7.);
    std::array::from_fn(|_| {
        let tip = paws.next().unwrap().b;
        (tip[0], tip[1])
    })
}

#[test]
fn typing_front_paws_survive_interruptions() {
    const MOVE: usize = 0;
    const CLICK: usize = 1;
    const OFF: usize = 2;
    const PET_OFF: usize = 3;
    const FALLBACK: usize = 4;
    const DIAGONAL: usize = 5;
    let mut maxima = [0f32; 6];
    for c in builtins().iter().filter(|c| matches!(c.id.as_str(), "midnight" | "puppy" | "bunny")) {
        for (desktop, offset) in [false, true].into_iter().flat_map(|d| (0..15).map(move |z| (d, z))) {
            let at = p2(500., 500.);
            let mut cat = Follower::new(c.anchor, 7);
            cat.jump(at);
            cat.size = 0.72;
            cat.keyboard_interact = true;
            cat.idle_moves = false;
            cat.bat_cursor = false;
            if desktop {
                cat.set_home(Some(at));
            }
            cat.state.heading = -0.8;
            let mut body = Puppet::new(c);
            body.snap(&cat.state);
            let still = MouseSample { p: at, ..Default::default() };
            // 轮换 15 个起始区域，在 24 个连续时刻分别打断。最后测无区域交替踩键。
            for n in 0..240 {
                let typed = n >= 90 && n % 6 == 0;
                let key_zone = (typed && n < 223).then_some(KeyZone::ALL[(offset + n / 6) % 15]);
                let before = (n >= 223).then(|| front_tips(&body, &cat.state));
                cat.step(DT, &MouseSample { typed, key_zone, ..still }, &mut body);
                if n < 199 {
                    continue;
                }
                assert_eq!(cat.state.act, Act::Type);
                let tips = front_tips(&body, &cat.state);
                let mut measure = |i: usize, prev: [(f32, f32); 2], now: [(f32, f32); 2]| {
                    for ((x, y), (u, v)) in prev.into_iter().zip(now) {
                        maxima[i] = maxima[i].max((x - u).hypot(y - v));
                    }
                };
                if let Some(before) = before {
                    // 从第一拍降级输入开始，排除前一次区域按压的回程。
                    if n >= 228 {
                        measure(FALLBACK, before, tips);
                    }
                    continue;
                }
                let cases: &[usize] = if desktop { &[PET_OFF] } else { &[MOVE, CLICK, OFF, DIAGONAL] };
                for &kind in cases {
                    let mut f = cat.clone();
                    let Puppet::Quadruped(q) = &body else { unreachable!() };
                    let mut b = Puppet::Quadruped(q.clone());
                    let mut prev = tips;
                    for k in 0..12 {
                        let mut m = still;
                        match kind {
                            MOVE => m.p.x += 25. * k as f64,
                            DIAGONAL => m.p = p2(500. + 9. * k as f64, 540.),
                            CLICK => {
                                m.left = k < 8;
                                m.left_clicks = u32::from(k == 0);
                            }
                            _ => f.keyboard_interact = false,
                        }
                        f.step(DT, &m, &mut b);
                        if k > 0 {
                            assert_ne!(f.state.act, Act::Type);
                        }
                        let now = front_tips(&b, &f.state);
                        measure(kind, prev, now);
                        prev = now;
                    }
                }
            }
        }
    }
    eprintln!("移动、点击、跟随关闭、桌宠关闭、降级落爪、斜向移动 {maxima:?}");
    for (peak, limit) in maxima.into_iter().zip([10., 11.5, 3.6, 2., 6., 11.]) {
        assert!(peak <= limit, "{peak} > {limit}");
    }
}

/// 8 只新狗在睡着、睡醒、晕倒和起步过程中，尾巴位置和配色朝向 `up` 都连续变化，不出现硬切或大幅跳变。
#[test]
fn new_dogs_tail_position_and_up_stay_smooth_across_sleep_wake_fall_start() {
    let measure = |id: &str, secs: f64, script: usize| -> (f32, f32, String, String) {
        let c = builtins().into_iter().find(|c| c.id == id).unwrap();
        let mut cat = Follower::new(c.anchor, 7);
        cat.size = 0.72;
        cat.toy = Plaything::None;
        let mut body = Puppet::new(&c);
        cat.jump(p2(500., 500.));
        body.snap(&cat.state);
        let mut last: Option<(Act, Vec<[f32; 4]>, Vec<[f32; 4]>)> = None;
        let (mut max_mv, mut max_deg) = (0.0f32, 0.0f32);
        let (mut mv_at, mut deg_at) = (String::new(), String::new());
        for n in 0..(secs * 60.0) as usize {
            let t = n as f64 / 60.0;
            let p = if script == 0 {
                if t < 85.0 {
                    p2(500., 500.)
                } else {
                    p2(900., 500.)
                }
            } else if t > 2.0 && t < 7.0 {
                p2(500. + 300. * (t * 14.).cos(), 500. + 300. * (t * 14.).sin())
            } else {
                p2(500., 500.)
            };
            cat.step(DT, &MouseSample { p, ..Default::default() }, &mut body);
            let Drawing::Rig(r) = body.draw(&cat.state) else { panic!() };
            let tail: Vec<_> = r.prims.iter().filter(|p| p.info[0] == 9.0).collect();
            assert!(!tail.is_empty(), "{id} 应有尾巴图元");
            let ups: Vec<_> = tail.iter().map(|p| p.up).collect();
            let pos: Vec<_> = tail.iter().map(|p| p.a).collect();
            if let Some((prev_act, prev_u, prev_p)) = &last {
                let deg = prev_u
                    .iter()
                    .zip(&ups)
                    .map(|(a, b)| (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1., 1.).acos().to_degrees())
                    .fold(0.0f32, f32::max);
                let mv = prev_p.iter().zip(&pos).map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1])).fold(0.0f32, f32::max);
                if mv > max_mv {
                    max_mv = mv;
                    mv_at = format!("t={t:.2} {prev_act:?}->{:?}", cat.state.act);
                }
                if deg > max_deg {
                    max_deg = deg;
                    deg_at = format!("t={t:.2} {prev_act:?}->{:?}", cat.state.act);
                }
            }
            last = Some((cat.state.act, ups, pos));
        }
        (max_mv, max_deg, mv_at, deg_at)
    };

    let (base_sw_mv, base_sw_deg, _, _) = measure("puppy", 100.0, 0);
    let (base_fall_mv, base_fall_deg, _, _) = measure("puppy", 20.0, 1);

    for id in ["shiba", "corgi", "golden", "husky", "border-collie", "samoyed", "frenchie", "poodle"] {
        let (sw_mv, sw_deg, sw_mv_at, sw_deg_at) = measure(id, 100.0, 0);
        assert!(
            sw_mv <= base_sw_mv + 4.0,
            "{id} 睡醒尾巴位移 {sw_mv:.1}px ({sw_mv_at}) 明显大于小狗基准 {base_sw_mv:.1}px"
        );
        assert!(
            sw_deg <= base_sw_deg + 12.0,
            "{id} 睡醒尾巴 up 变化 {sw_deg:.1}° ({sw_deg_at}) 明显大于小狗基准 {base_sw_deg:.1}°"
        );

        let (fall_mv, fall_deg, fall_mv_at, fall_deg_at) = measure(id, 20.0, 1);
        assert!(
            fall_mv <= base_fall_mv + 4.0,
            "{id} 晕倒/起步尾巴位移 {fall_mv:.1}px ({fall_mv_at}) 明显大于小狗基准 {base_fall_mv:.1}px"
        );
        assert!(
            fall_deg <= base_fall_deg + 20.0,
            "{id} 晕倒/起步尾巴 up 变化 {fall_deg:.1}° ({fall_deg_at}) 明显大于小狗基准 {base_fall_deg:.1}°"
        );
    }
}

/// 柯尔鸭在睡着、睡醒、晕倒起步、进食、叫声、打字与全部闲置小动作过渡中，
/// 尾巴、翅膀与嘴的位置和朝向都连续变化，不出现单帧跳变或瞬间翻转。
#[test]
fn call_duck_tail_wings_and_beak_stay_smooth_across_transitions() {
    let duck = builtins().into_iter().find(|c| c.id == "duck").expect("内置应有柯尔鸭");

    #[derive(Clone)]
    struct Parts {
        tail: Vec<([f32; 4], [f32; 4], [f32; 4])>,
        wings: Vec<([f32; 4], [f32; 4], [f32; 4])>,
        beak: Vec<([f32; 4], [f32; 4], [f32; 4])>,
    }

    let extract = |body: &Puppet, state: &State| -> Parts {
        let Drawing::Rig(r) = body.draw(state) else { unreachable!() };
        let pick = |part: f32| {
            r.prims.iter().filter(|p| (p.info[0] - part).abs() < 0.1).map(|p| (p.a, p.b, p.up)).collect::<Vec<_>>()
        };
        let mut wings = pick(3.0); // 翅根 2 段 (Foreleg)
        wings.extend(pick(4.0)); // 翅尖 2 段 (Forelow)
        let mut beak = pick(11.0); // 上嘴 1 段 (Trim)
        beak.extend(pick(10.0)); // 下嘴 1 段 (Cloth, 裸身无服装)
        Parts { tail: pick(9.0), wings, beak }
    };

    let seg_dir = |a: [f32; 4], b: [f32; 4]| {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let dz = b[2] - a[2];
        let l = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-5);
        [dx / l, dy / l, dz / l]
    };

    let angle_deg =
        |u: [f32; 3], v: [f32; 3]| (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0).acos().to_degrees();

    let check_script = |label: &str, secs: f64, feed_input: &dyn Fn(f64, usize) -> MouseSample| {
        let mut cat = Follower::new(duck.anchor, 7);
        cat.size = 0.72;
        cat.toy = Plaything::None;
        cat.idle_moves = true;
        cat.keyboard_interact = true;
        cat.jump(p2(500., 500.));
        let mut body = Puppet::new(&duck);
        body.snap(&cat.state);

        let mut prev: Option<(Act, Parts)> = None;
        let (mut max_tail_mv, mut max_tail_deg) = (0.0f32, 0.0f32);
        let (mut max_wing_mv, mut max_wing_deg, mut max_wing_dr) = (0.0f32, 0.0f32, 0.0f32);
        let (mut max_beak_mv, mut max_beak_deg) = (0.0f32, 0.0f32);

        for n in 0..(secs * 60.0) as usize {
            let t = n as f64 / 60.0;
            let sample = feed_input(t, n);
            cat.step(DT, &sample, &mut body);
            let now = extract(&body, &cat.state);
            assert_eq!(now.tail.len(), 2, "{label} 尾巴图元数应恒定");
            assert_eq!(now.wings.len(), 4, "{label} 翅膀图元数应恒定");
            assert_eq!(now.beak.len(), 4, "{label} 鸭嘴图元数应恒定");

            if let Some((prev_act, old)) = &prev {
                let measure_group =
                    |a: &[([f32; 4], [f32; 4], [f32; 4])], b: &[([f32; 4], [f32; 4], [f32; 4])]| -> (f32, f32, f32) {
                        let mut mv = 0.0f32;
                        let mut deg = 0.0f32;
                        let mut dr = 0.0f32;
                        for ((pa0, pb0, up0), (pa1, pb1, up1)) in a.iter().zip(b) {
                            mv = mv.max((pa0[0] - pa1[0]).hypot(pa0[1] - pa1[1]));
                            mv = mv.max((pb0[0] - pb1[0]).hypot(pb0[1] - pb1[1]));
                            dr = dr.max((pa0[3] - pa1[3]).abs()).max((pb0[3] - pb1[3]).abs());
                            let u0 = [up0[0], up0[1], up0[2]];
                            let u1 = [up1[0], up1[1], up1[2]];
                            deg = deg.max(angle_deg(u0, u1));
                            deg = deg.max(angle_deg(seg_dir(*pa0, *pb0), seg_dir(*pa1, *pb1)));
                        }
                        (mv, deg, dr)
                    };
                let (tmv, tdeg, _) = measure_group(&old.tail, &now.tail);
                let (wmv, wdeg, wdr) = measure_group(&old.wings, &now.wings);
                let (bmv, bdeg, _) = measure_group(&old.beak, &now.beak);
                max_tail_mv = max_tail_mv.max(tmv);
                max_tail_deg = max_tail_deg.max(tdeg);
                max_wing_mv = max_wing_mv.max(wmv);
                max_wing_deg = max_wing_deg.max(wdeg);
                max_wing_dr = max_wing_dr.max(wdr);
                max_beak_mv = max_beak_mv.max(bmv);
                max_beak_deg = max_beak_deg.max(bdeg);

                // 单帧不得发生剧烈硬切（含翅膀粗细半径平滑过渡，排除晕倒高速自旋时固有的角速度）
                let fast_spin =
                    matches!(cat.state.act, Act::Fall | Act::Roll) || matches!(prev_act, Act::Fall | Act::Roll);
                let mv_lim = if fast_spin { 26.0 } else { 15.0 };
                let deg_lim = if fast_spin { 45.0 } else { 25.0 };
                assert!(
                    tmv <= mv_lim && tdeg <= deg_lim,
                    "{label} t={t:.2} {prev_act:?}->{:?} 尾巴单帧跳变: mv={tmv:.2}px deg={tdeg:.1}°",
                    cat.state.act
                );
                assert!(
                    wmv <= mv_lim + 3.0 && wdeg <= deg_lim + 5.0 && wdr <= 0.25,
                    "{label} t={t:.2} {prev_act:?}->{:?} 翅膀单帧跳变: mv={wmv:.2}px deg={wdeg:.1}° dr={wdr:.2}",
                    cat.state.act
                );
                assert!(
                    bmv <= mv_lim && bdeg <= deg_lim + 5.0,
                    "{label} t={t:.2} {prev_act:?}->{:?} 鸭嘴单帧跳变: mv={bmv:.2}px deg={bdeg:.1}°",
                    cat.state.act
                );
            }
            prev = Some((cat.state.act, now));
        }
        eprintln!(
            "duck[{label}] max_mv/deg: tail=({max_tail_mv:.2}px,{max_tail_deg:.1}°) wings=({max_wing_mv:.2}px,{max_wing_deg:.1}°,dr={max_wing_dr:.2}) beak=({max_beak_mv:.2}px,{max_beak_deg:.1}°)"
        );
    };

    // 1. 静止 -> 闲置小动作 -> 坐 -> 睡着 -> 醒来起步追光标
    check_script("sleep-wake-start", 95.0, &|t, _| MouseSample {
        p: if t < 82.0 { p2(500., 500.) } else { p2(900., 500.) },
        ..Default::default()
    });
    // 2. 猛晃晕倒 -> 起身缓冲 -> 走路追光标
    check_script("fall-recover-walk", 16.0, &|t, _| MouseSample {
        p: if t > 1.5 && t < 5.5 {
            p2(500. + 300. * (t * 14.).cos(), 500. + 300. * (t * 14.).sin())
        } else if t > 11.0 {
            p2(820., 500.)
        } else {
            p2(500., 500.)
        },
        ..Default::default()
    });
    // 3. 叫声 + 点击 + 打字（15 区切换）+ 滚动 + 走跑切换
    check_script("quack-click-type-roll", 14.0, &|t, n| {
        let mut m = MouseSample { p: p2(500., 500.), ..Default::default() };
        if n == 60 {
            m.volume = Some(0.8);
        } else if n == 150 {
            m.left_clicks = 1;
        } else if n == 210 {
            m.right_clicks = 1;
        } else if (280..460).contains(&n) && n % 8 == 0 {
            m.typed = true;
            m.key_zone = Some(KeyZone::ALL[(n / 8) % 15]);
        } else if (520..560).contains(&n) {
            m.scroll = 2.0;
        } else if t > 10.5 {
            m.p = p2(500. + 240. * (t - 10.5), 500.);
        }
        m
    });
}

fn load_content_pack_five() -> Vec<Character> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/characters");
    let (chars, bad) = load_dir(&dir).expect("应能读取 content/characters");
    assert!(bad.is_empty(), "content/characters 存在坏文件：{bad:?}");
    assert_eq!(chars.len(), 5, "应包含五个正式扩展角色");
    chars
}

/// 白菜狗在坐姿、打字与摔倒、打滚、走、跑、趴睡互相切换时，
/// 全部菜叶端点（含 roll_x/roll_y 翻滚角经过 0.01 弧度处）逐帧平滑过渡，无突跳。
#[test]
fn cabbage_leaf_endpoints_stay_smooth_across_sit_type_fall_roll_walk_sleep() {
    let chars = load_content_pack_five();
    let cab = chars.iter().find(|c| c.id == "cabbage-dog").expect("应有白菜狗");

    let leaf_endpoints = |body: &Puppet, state: &State| -> Vec<([f32; 3], [f32; 3])> {
        let Drawing::Rig(r) = body.draw(state) else { unreachable!() };
        r.prims
            .iter()
            .filter(|p| (p.info[0] - 10.0).abs() < 0.1 && p.info[3] > 2.5 && p.info[3] < 4.5)
            .map(|p| ([p.a[0], p.a[1], p.a[2]], [p.b[0], p.b[1], p.b[2]]))
            .collect()
    };

    let mut rng = Rng::new(42);
    let pairs: [(Act, Act); 12] = [
        (Act::Sit, Act::Fall),
        (Act::Sit, Act::Roll),
        (Act::Sit, Act::Walk),
        (Act::Sit, Act::Sleep),
        (Act::Type, Act::Fall),
        (Act::Type, Act::Roll),
        (Act::Type, Act::Walk),
        (Act::Type, Act::Sleep),
        (Act::Fall, Act::Sit),
        (Act::Roll, Act::Sit),
        (Act::Walk, Act::Sit),
        (Act::Sleep, Act::Type),
    ];

    for (from, to) in pairs {
        for heading in [-0.85f32, -0.05] {
            let mut state = State::still(from, if from == Act::Sleep { 1.4 } else { 0.8 }, heading, 1.6);
            if from == Act::Type {
                state.key_show = 1.0;
            }
            if from == Act::Roll {
                state.roll_angle = 1.0;
            }
            let mut body = Puppet::new(cab);
            body.snap(&state);
            let mut prev = leaf_endpoints(&body, &state);
            assert_eq!(prev.len(), 7, "白菜狗应有 7 片菜叶图元");
            let mut max_step = 0.0f32;
            let mut max_at = 0usize;
            for n in 0..90 {
                if n == 6 {
                    state.play(to, true);
                }
                if to == Act::Roll && n >= 6 {
                    // 真实滚轮加速曲线：从静止平滑加速旋转，避免在 Sit 刚切换首帧瞬间叠加满速角速度。
                    let k = ((n - 6) as f32 / 18.0).min(1.0);
                    state.roll_angle = wrap_angle(state.roll_angle + 0.14 * k);
                } else if from == Act::Roll && n >= 6 {
                    state.roll_angle *= 0.85;
                } else if to == Act::Type && n >= 6 {
                    state.key_show = (state.key_show + 0.1).min(1.0);
                }
                let before_state = state.clone();
                let before_draw = body.draw(&before_state);
                state.step(DT as f32, &mut rng);
                body.tick(&state, DT as f32);
                compare(&before_state, before_draw, &state, body.draw(&state), &format!("cab {from:?}->{to:?}"), n);
                let now = leaf_endpoints(&body, &state);
                assert_eq!(now.len(), 7);
                let step = prev
                    .iter()
                    .zip(&now)
                    .map(|((a0, b0), (a1, b1))| {
                        let da = (a0[0] - a1[0]).hypot(a0[1] - a1[1]);
                        let db = (b0[0] - b1[0]).hypot(b0[1] - b1[1]);
                        da.max(db)
                    })
                    .fold(0.0f32, f32::max);
                if step > max_step {
                    max_step = step;
                    max_at = n;
                }
                prev = now;
            }
            let lim = if matches!(from, Act::Fall | Act::Roll) || matches!(to, Act::Fall | Act::Roll) {
                18.0
            } else {
                12.0
            };
            assert!(
                max_step <= lim,
                "白菜狗 {from:?}->{to:?} (h={heading}) 菜叶端点单帧突跳 {max_step:.2}px (frame #{max_at} > {lim})"
            );
        }
    }

    // 连续剧本：站 -> 坐 -> 打字 -> 打滚 -> 摔倒 -> 趴睡 -> 醒来 -> 站
    let mut state = State::still(Act::Idle, 0.5, -0.85, 1.6);
    let mut body = Puppet::new(cab);
    body.snap(&state);
    let mut prev = leaf_endpoints(&body, &state);
    let script = [
        (0usize, Act::Idle),
        (30, Act::Sit),
        (90, Act::Type),
        (150, Act::Roll),
        (210, Act::Fall),
        (290, Act::Sleep),
        (350, Act::Wake),
        (410, Act::Idle),
    ];
    let mut max_seq = 0.0f32;
    for n in 0..450 {
        if let Some(&(_, next_act)) = script.iter().find(|&&(f, _)| f == n) {
            state.play(next_act, true);
        }
        if state.act == Act::Roll {
            state.roll_angle = wrap_angle(state.roll_angle + 0.14);
        } else {
            state.roll_angle *= 0.85;
        }
        state.step(DT as f32, &mut rng);
        body.tick(&state, DT as f32);
        let now = leaf_endpoints(&body, &state);
        let step = prev
            .iter()
            .zip(&now)
            .map(|((a0, b0), (a1, b1))| (a0[0] - a1[0]).hypot(a0[1] - a1[1]).max((b0[0] - b1[0]).hypot(b0[1] - b1[1])))
            .fold(0.0f32, f32::max);
        max_seq = max_seq.max(step);
        assert!(step <= 18.0, "白菜狗连续剧本 frame #{n} ({:?}) 菜叶突跳 {step:.2}px", state.act);
        prev = now;
    }
    eprintln!("cabbage-dog 连续剧本菜叶最大单帧位移: {max_seq:.2}px");
}

/// 五个扩展角色覆盖全部动作首帧、全部闲置小动作、全部玩具、打字与睡醒追光标过渡，均无硬切。
#[test]
fn content_pack_five_characters_transitions_toys_idle_typing_are_smooth() {
    let chars = load_content_pack_five();
    let mut rng = Rng::new(7);
    for c in &chars {
        // 1. 全动作两两首帧切换
        let mut body = Puppet::new(c);
        for from in Act::ALL {
            for to in Act::ALL {
                for n in [10, 45] {
                    let prev = State::still(from, n as f32 / 60., -1.2, 1.8);
                    body.snap(&prev);
                    let before = body.draw(&prev);
                    let mut state = prev.clone();
                    state.play(to, true);
                    state.step(DT as f32, &mut rng);
                    body.tick(&state, DT as f32);
                    compare(&prev, before, &state, body.draw(&state), &c.id, n);
                }
            }
        }
        // 2. 全部内置闲置小动作（进入、完成、打断）
        for m in MoveLibrary::builtin().items() {
            let mut s = State::still(Act::Idle, 0.5, -0.85, 1.6);
            body.snap(&s);
            let end = (m.duration() * 60.0).round() as usize;
            for n in 0..end + 24 {
                let before = s.clone();
                let draw_before = body.draw(&s);
                if n == 0 {
                    s.play(Act::Idle, true);
                    s.idle_move = Some(m.clone());
                } else if n == end {
                    s.play(Act::Walk, true);
                }
                s.step(DT as f32, &mut rng);
                body.tick(&s, DT as f32);
                compare(&before, draw_before, &s, body.draw(&s), &format!("{}-{}", c.id, m.id()), n);
            }
        }
        // 3. 完整 Follower 剧本：玩具 -> 打字 -> 滚动 -> 睡着 -> 醒来追光标
        let mut cat = Follower::new(c.anchor, 7);
        cat.size = 0.72;
        cat.toy = Plaything::Any;
        cat.idle_moves = true;
        cat.keyboard_interact = true;
        cat.jump(p2(500., 500.));
        body.snap(&cat.state);
        for n in 0..1100 {
            let input = match n {
                0..650 => MouseSample { p: p2(500., 500.), ..Default::default() },
                650..740 => MouseSample {
                    p: p2(500., 500.),
                    typed: n % 6 == 0,
                    key_zone: (n % 6 == 0).then_some(KeyZone::ALL[(n / 6) % 15]),
                    ..Default::default()
                },
                740..780 => MouseSample { p: p2(500., 500.), scroll: 3.0, ..Default::default() },
                780..900 => MouseSample { p: p2(950., 540.), ..Default::default() },
                _ => MouseSample { p: p2(500., 500.), ..Default::default() },
            };
            check(&mut cat, &mut body, input, &format!("pack5-{}", c.id), n);
        }
    }
}

#[test]
fn sleepy_duck_transitions_and_drowsy_behaviors_are_smooth() {
    let duck = builtins().into_iter().find(|c| c.id == "duck").expect("内置应有柯尔鸭");
    let sleepy = builtins().into_iter().find(|c| c.id == "sleepy-duck").expect("内置应有困困鸭");

    #[derive(Clone)]
    struct Parts {
        tail: Vec<([f32; 4], [f32; 4], [f32; 4])>,
        wings: Vec<([f32; 4], [f32; 4], [f32; 4])>,
        beak: Vec<([f32; 4], [f32; 4], [f32; 4])>,
    }

    let extract = |body: &Puppet, state: &State| -> Parts {
        let Drawing::Rig(r) = body.draw(state) else { unreachable!() };
        let pick = |part: f32| {
            r.prims.iter().filter(|p| (p.info[0] - part).abs() < 0.1).map(|p| (p.a, p.b, p.up)).collect::<Vec<_>>()
        };
        let mut wings = pick(3.0);
        wings.extend(pick(4.0));
        let mut beak = pick(11.0);
        beak.extend(pick(10.0));
        Parts { tail: pick(9.0), wings, beak }
    };

    let seg_dir = |a: [f32; 4], b: [f32; 4]| {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let dz = b[2] - a[2];
        let l = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-5);
        [dx / l, dy / l, dz / l]
    };

    let angle_deg =
        |u: [f32; 3], v: [f32; 3]| (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0).acos().to_degrees();

    let check_script = |label: &str, secs: f64, feed_input: &dyn Fn(f64, usize) -> MouseSample| {
        let mut cat = Follower::new(sleepy.anchor, 7);
        cat.size = 0.72;
        cat.toy = Plaything::None;
        cat.idle_moves = true;
        cat.keyboard_interact = true;
        cat.jump(p2(500., 500.));
        let mut body = Puppet::new(&sleepy);
        body.snap(&cat.state);

        let mut prev: Option<(Act, Parts)> = None;
        let (mut max_mouth, mut max_walk_nod) = (0.0f32, -10.0f32);
        for n in 0..(secs * 60.0) as usize {
            let t = n as f64 / 60.0;
            let sample = feed_input(t, n);
            cat.step(DT, &sample, &mut body);
            if let Puppet::Biped(b) = &body {
                if cat.state.act == Act::Idle {
                    max_mouth = max_mouth.max(b.pose.mouth);
                }
                if cat.state.act == Act::Walk {
                    max_walk_nod = max_walk_nod.max(b.pose.head_pitch);
                }
            }
            let now = extract(&body, &cat.state);
            assert_eq!(now.tail.len(), 2, "{label} 尾巴图元数应恒定");
            assert_eq!(now.wings.len(), 4, "{label} 翅膀图元数应恒定");
            assert_eq!(now.beak.len(), 4, "{label} 鸭嘴图元数应恒定");

            if let Some((prev_act, old)) = &prev {
                let measure_group =
                    |a: &[([f32; 4], [f32; 4], [f32; 4])], b: &[([f32; 4], [f32; 4], [f32; 4])]| -> (f32, f32, f32) {
                        let mut mv = 0.0f32;
                        let mut deg = 0.0f32;
                        let mut dr = 0.0f32;
                        for ((pa0, pb0, up0), (pa1, pb1, up1)) in a.iter().zip(b) {
                            mv = mv.max((pa0[0] - pa1[0]).hypot(pa0[1] - pa1[1]));
                            mv = mv.max((pb0[0] - pb1[0]).hypot(pb0[1] - pb1[1]));
                            dr = dr.max((pa0[3] - pa1[3]).abs()).max((pb0[3] - pb1[3]).abs());
                            let u0 = [up0[0], up0[1], up0[2]];
                            let u1 = [up1[0], up1[1], up1[2]];
                            deg = deg.max(angle_deg(u0, u1));
                            deg = deg.max(angle_deg(seg_dir(*pa0, *pb0), seg_dir(*pa1, *pb1)));
                        }
                        (mv, deg, dr)
                    };
                let (tmv, tdeg, _) = measure_group(&old.tail, &now.tail);
                let (wmv, wdeg, wdr) = measure_group(&old.wings, &now.wings);
                let (bmv, bdeg, _) = measure_group(&old.beak, &now.beak);

                let fast_spin =
                    matches!(cat.state.act, Act::Fall | Act::Roll) || matches!(prev_act, Act::Fall | Act::Roll);
                let mv_lim = if fast_spin { 26.0 } else { 15.0 };
                let deg_lim = if fast_spin { 45.0 } else { 25.0 };
                assert!(
                    tmv <= mv_lim && tdeg <= deg_lim,
                    "sleepy-duck[{label}] t={t:.2} {prev_act:?}->{:?} 尾巴单帧跳变: mv={tmv:.2}px deg={tdeg:.1}°",
                    cat.state.act
                );
                assert!(
                    wmv <= mv_lim + 3.0 && wdeg <= deg_lim + 5.0 && wdr <= 0.25,
                    "sleepy-duck[{label}] t={t:.2} {prev_act:?}->{:?} 翅膀单帧跳变: mv={wmv:.2}px deg={wdeg:.1}° dr={wdr:.2}",
                    cat.state.act
                );
                assert!(
                    bmv <= mv_lim && bdeg <= deg_lim + 5.0,
                    "sleepy-duck[{label}] t={t:.2} {prev_act:?}->{:?} 鸭嘴单帧跳变: mv={bmv:.2}px deg={bdeg:.1}°",
                    cat.state.act
                );
            }
            prev = Some((cat.state.act, now));
        }
        (max_mouth, max_walk_nod)
    };

    // 1. 静止 -> 站立打盹晃动 + 原地打哈欠 + 闲置小动作 -> 坐 -> 睡着 -> 醒来起步追光标
    let (yawn_open, _) = check_script("idle-yawn-sway-sleep-wake", 95.0, &|t, _| MouseSample {
        p: if t < 82.0 { p2(500., 500.) } else { p2(920., 500.) },
        ..Default::default()
    });
    assert!(yawn_open > 0.35, "困困鸭静止期间应触发打哈欠张嘴：max_mouth={yawn_open:.2}");

    // 2. 连续慢速行走 12 秒（触发走路打盹惊醒）+ 鼠标点击慢半拍 + 15 区打字
    let (_, max_walk_nod) = check_script("long-walk-doze-click-type", 18.0, &|t, n| {
        let mut m = MouseSample { p: p2(500., 500.), ..Default::default() };
        if t > 1.0 && t < 13.0 {
            m.p = p2(500. + 95. * (t - 1.0), 500.);
        } else if t >= 13.0 {
            m.p = p2(1640., 500.);
        }
        if n == 840 || n == 920 {
            m.left_clicks = 1;
        }
        if (960..1040).contains(&n) && n % 8 == 0 {
            m.typed = true;
            m.key_zone = Some(KeyZone::ALL[(n / 8) % 15]);
        }
        m
    });
    assert!(max_walk_nod > 0.14, "困困鸭长时间行走应出现走路打盹低头：max_walk_nod={max_walk_nod:.2}");

    // 3. 猛晃晕倒 -> 起身缓冲 -> 滚轮打滚 -> 走路追光标
    check_script("fall-recover-roll", 16.0, &|t, n| {
        let mut m = MouseSample {
            p: if t > 1.5 && t < 5.5 {
                p2(500. + 300. * (t * 14.).cos(), 500. + 300. * (t * 14.).sin())
            } else if t > 11.0 {
                p2(860., 500.)
            } else {
                p2(500., 500.)
            },
            ..Default::default()
        };
        if (720..760).contains(&n) {
            m.scroll = 2.0;
        }
        m
    });

    // 4. 确认困困鸭专属小动作不拖慢跟随光标（Follower 轨迹与柯尔鸭完全一致）
    let mut f_duck = Follower::new(duck.anchor, 7);
    let mut f_sleepy = Follower::new(sleepy.anchor, 7);
    f_duck.jump(p2(200., 200.));
    f_sleepy.jump(p2(200., 200.));
    let mut p_duck = Puppet::new(&duck);
    let mut p_sleepy = Puppet::new(&sleepy);
    p_duck.snap(&f_duck.state);
    p_sleepy.snap(&f_sleepy.state);
    for n in 0..360 {
        let t = n as f64 / 60.0;
        let sample = MouseSample {
            p: if t < 3.0 { p2(200. + 220. * t, 200. + 40. * (t * 2.).sin()) } else { p2(860., 200.) },
            ..Default::default()
        };
        f_duck.step(DT, &sample, &mut p_duck);
        f_sleepy.step(DT, &sample, &mut p_sleepy);
        assert!(
            (f_duck.pos.x - f_sleepy.pos.x).abs() < 1e-5 && (f_duck.pos.y - f_sleepy.pos.y).abs() < 1e-5,
            "困困鸭不得拖慢光标跟随"
        );
    }
}
