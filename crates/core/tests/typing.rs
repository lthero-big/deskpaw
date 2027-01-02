use cat_core::{math::*, quadruped::MAX_PRIMS, *};

const DT: f64 = 1.0 / 60.0;

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn act_id(a: Act) -> u32 {
    Act::ALL.iter().position(|&x| x == a).unwrap() as u32
}

fn toy_id(t: Toy) -> u32 {
    match t {
        Toy::Yarn => 0,
        Toy::Mouse => 1,
        Toy::Feather => 2,
        Toy::Fish => 3,
    }
}

/// 覆盖鼠标移动、点击、滚轮、闲置玩具、typed 清零 calm 停玩具、睡眠与桌宠的复合输入脚本。
fn mixed_typed_sample(i: usize, desktop: bool) -> MouseSample {
    let mut m = MouseSample { p: p2(500.0, 500.0), ..Default::default() };
    if !desktop {
        if i < 60 {
            m.p = p2(500.0 + 4.0 * i as f64, 500.0);
        } else if i == 90 {
            m.left_clicks = 1;
            m.left = true;
        } else if i < 120 {
            m.p = p2(740.0, 500.0);
        } else if (120..150).contains(&i) {
            m.p = p2(740.0, 500.0);
            m.scroll = 4.0;
        } else {
            m.p = p2(740.0, 500.0);
        }
        // 16 秒时在玩玩具期间连续打字（关闭键盘互动时仍应清零 calm 并停下玩具）
        if (960..1080).contains(&i) && i % 6 == 0 {
            m.typed = true;
        }
        // 静置进入睡眠（> 80s = 4800 帧）后再次打字
        if (5200..5320).contains(&i) && i % 5 == 0 {
            m.typed = true;
        }
    } else {
        // 桌宠模式：闲置期间与 20 秒后均有频繁打字
        if (60..180).contains(&i) && i % 6 == 0 {
            m.typed = true;
        }
        if (1200..1320).contains(&i) && i % 4 == 0 {
            m.typed = true;
        }
    }
    m
}

fn run_disabled_trace(char_id: &str, desktop: bool, frames: usize) -> (u64, u32, u32, f64) {
    let c = if char_id == "picture" {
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
    } else {
        builtins().into_iter().find(|c| c.id == char_id).unwrap()
    };
    let mut f = Follower::new(c.anchor, 7);
    assert!(!f.keyboard_interact, "键盘互动必须默认关闭");
    f.bat_cursor = false; // 复现引入闲时扒拉前的逐帧基线。
    f.size = 0.72;
    f.toy = Plaything::Yarn;
    f.jump(p2(500.0, 500.0));
    if desktop {
        f.set_home(Some(p2(500.0, 500.0)));
    }
    let mut body = Puppet::new(&c);
    body.snap(&f.state);
    let mut hash = 0xcbf29ce484222325u64;
    let mut play_frames = 0u32;
    let mut sleep_frames = 0u32;
    for i in 0..frames {
        let m = mixed_typed_sample(i, desktop);
        f.step(DT, &m, &mut body);
        assert_ne!(f.state.act, Act::Type, "关闭时绝不应进入 Act::Type");
        assert_eq!(f.state.key_show, 0.0);
        assert_eq!(f.state.key_taps, 0);
        if f.state.act == Act::Play {
            play_frames += 1;
        }
        if f.state.act == Act::Sleep {
            sleep_frames += 1;
        }
        let s = &f.state;
        hash = fnv1a_update(hash, &act_id(s.act).to_le_bytes());
        hash = fnv1a_update(hash, &act_id(s.from).to_le_bytes());
        hash = fnv1a_update(hash, &s.starts.to_le_bytes());
        for v in [
            s.t,
            s.time,
            s.heading,
            s.turn_rate,
            s.push,
            s.phase,
            s.gait,
            s.roll_angle,
            s.roll_speed,
            s.toy_time,
            s.toy_show,
        ] {
            hash = fnv1a_update(hash, &v.to_bits().to_le_bytes());
        }
        hash = fnv1a_update(hash, &[u8::from(s.held)]);
        hash = fnv1a_update(hash, &toy_id(s.toy).to_le_bytes());
        for v in [f.pos.x, f.pos.y, f.calm, f.idle, f.shrink] {
            hash = fnv1a_update(hash, &v.to_bits().to_le_bytes());
        }
        hash = fnv1a_update(hash, &f.cue.map_or(u32::MAX, act_id).to_le_bytes());
        match &body {
            Puppet::Quadruped(q) => {
                hash = fnv1a_update(hash, bytemuck::bytes_of(&q.pose));
            }
            Puppet::Picture(_, Some(pf)) => {
                for v in [pf.at[0], pf.at[1], pf.rotation, pf.scale[0], pf.scale[1], pf.foot] {
                    hash = fnv1a_update(hash, &v.to_bits().to_le_bytes());
                }
            }
            _ => {}
        }
    }
    (hash, play_frames, sleep_frames, f.calm)
}

/// 关闭键盘互动时，在同一段包含 `typed: true` 的复合输入下，与修改前（基线提交 fa5ff65）逐帧比特一致；
/// 且保留原有 `typed` 清零 `calm`、停止闲置玩具的行为。
#[test]
fn disabled_matches_pre_change_baseline_frame_by_frame() {
    let cases = [
        ("midnight", false, 5400usize, 0x0724dd0a7c797f87u64, 1979u32, 450u32),
        ("picture", false, 5400, 0x6958ffb6aaa2951a, 1979, 450),
        // 桌宠停稳后改为正面或侧面朝外，这一条随之更新；上面两条跟随模式的不变。
        ("midnight", true, 1800, 0x551bd5693c746d82, 901, 0),
    ];
    for (id, desktop, frames, expected_hash, expected_play, expected_sleep) in cases {
        let (h, p, sl, _) = run_disabled_trace(id, desktop, frames);
        assert_eq!(
            (h, p, sl),
            (expected_hash, expected_play, expected_sleep),
            "{id} desktop={desktop} 关闭时应与修改前基线逐帧一致"
        );
    }

    // 显式确认：关闭时在玩耍中途输入 typed: true 仍会清零 calm 并停下玩具
    let c = &builtins()[0];
    let mut f = Follower::new(c.anchor, 7);
    f.toy = Plaything::Yarn;
    f.jump(p2(500.0, 500.0));
    let still = MouseSample { p: p2(500.0, 500.0), ..Default::default() };
    for _ in 0..900 {
        f.step(DT, &still, &mut ());
    }
    assert_eq!(f.state.act, Act::Play);
    assert!(f.calm > 14.0);
    f.step(DT, &MouseSample { typed: true, ..still }, &mut ());
    assert_eq!(f.calm, 0.0);
    assert_ne!(f.state.act, Act::Play);
    assert_ne!(f.state.act, Act::Type);
}

fn live_enabled(id: &str) -> (Follower, Puppet) {
    let c = builtins().into_iter().find(|c| c.id == id).unwrap();
    let mut f = Follower::new(c.anchor, 7);
    f.size = 0.72;
    f.toy = Plaything::Yarn;
    f.keyboard_interact = true;
    f.jump(p2(500.0, 500.0));
    let mut body = Puppet::new(&c);
    for _ in 0..90 {
        f.step(DT, &MouseSample { p: p2(500.0, 500.0), ..Default::default() }, &mut body);
    }
    (f, body)
}

#[test]
fn single_shortcut_ignored_two_inputs_start_and_alternate_paws() {
    let (mut f, mut body) = live_enabled("midnight");
    let still = MouseSample { p: p2(500.0, 500.0), ..Default::default() };

    // 单次按键（例如快捷键）不触发
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    assert_ne!(f.state.act, Act::Type);
    // 间隔超过 1 秒再按一次，仍不触发
    for _ in 0..70 {
        f.step(DT, &still, &mut body);
        assert_ne!(f.state.act, Act::Type);
    }
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    assert_ne!(f.state.act, Act::Type);

    // 1 秒内第二次输入：立刻进入 Act::Type，左爪在约 45 ms 后压到底
    for _ in 0..10 {
        f.step(DT, &still, &mut body);
    }
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    assert_eq!(f.state.act, Act::Type);
    assert_eq!(f.state.key_taps, 1);
    assert!((0.0..0.4).contains(&f.state.key_left_press));
    for _ in 0..2 {
        f.step(DT, &still, &mut body);
    }
    assert!(f.state.key_left_press > 0.7);
    assert!(f.state.key_right_press < 0.1);

    // 再次输入：落右爪
    for _ in 0..10 {
        f.step(DT, &still, &mut body);
    }
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    assert_eq!(f.state.act, Act::Type);
    assert_eq!(f.state.key_taps, 2);
    assert!((0.0..0.4).contains(&f.state.key_right_press));
    for _ in 0..2 {
        f.step(DT, &still, &mut body);
    }
    assert!(f.state.key_right_press > 0.7);
    assert!(f.state.key_right_press > f.state.key_left_press);

    // 第三次输入：回到左爪
    for _ in 0..10 {
        f.step(DT, &still, &mut body);
    }
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    assert_eq!(f.state.key_taps, 3);
    assert!(f.state.key_left_press > f.state.key_right_press);
}

#[test]
fn typing_speed_scales_tempo_and_caps_peak_frequency() {
    let still = MouseSample { p: p2(500.0, 500.0), ..Default::default() };

    let measure = |every_n_frames: usize| -> (u32, f32) {
        let (mut f, mut body) = live_enabled("midnight");
        // 先连续两次激活
        f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
        f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
        let start_taps = f.state.key_taps;
        for i in 0..120 {
            let typed = i % every_n_frames == 0;
            f.step(DT, &MouseSample { typed, ..still }, &mut body);
        }
        (f.state.key_taps - start_taps, f.state.key_tempo)
    };

    let (slow_taps, slow_tempo) = measure(27); // ~2.2 Hz
    let (med_taps, med_tempo) = measure(10); // ~6 Hz
    let (fast_taps, fast_tempo) = measure(1); // 60 Hz 极端连打

    assert!(med_taps > slow_taps, "中速 ({med_taps}) 应比慢速 ({slow_taps}) 踩得更多");
    assert!(fast_taps > med_taps, "高速 ({fast_taps}) 应比中速 ({med_taps}) 踩得更快");
    assert!(med_tempo > slow_tempo, "中速节奏 ({med_tempo}) 应高于慢速 ({slow_tempo})");
    assert!(fast_tempo > slow_tempo + 0.3, "节奏强度应随速度明显上升：{slow_tempo} vs {fast_tempo}");
    // 2 秒内按上限 ~10.5 Hz，最多不超过 23 次，确保高速输入时动作依然清晰
    assert!(fast_taps <= 23, "高速踩键应有最高频率限制，实测 2 秒内 {fast_taps} 次");
}

#[test]
fn stops_and_retracts_smoothly_after_pause() {
    let (mut f, mut body) = live_enabled("midnight");
    let still = MouseSample { p: p2(500.0, 500.0), ..Default::default() };
    for i in 0..40 {
        f.step(DT, &MouseSample { typed: i % 6 == 0, ..still }, &mut body);
    }
    assert_eq!(f.state.act, Act::Type);
    assert!(f.state.key_show > 0.9);

    // 停手 1 秒内仍保持打字姿，不会过早收起
    for _ in 0..60 {
        f.step(DT, &still, &mut body);
    }
    assert_eq!(f.state.act, Act::Type);

    // 停手达到 1.5 秒后退出 Act::Type，且 key_show 平滑缩小到接近 0
    for _ in 0..40 {
        f.step(DT, &still, &mut body);
    }
    assert_ne!(f.state.act, Act::Type);
    let mut prev = f.state.key_show;
    for _ in 0..40 {
        f.step(DT, &still, &mut body);
        assert!(f.state.key_show <= prev + 1e-6);
        prev = f.state.key_show;
    }
    assert!(f.state.key_show < 0.02);
}

#[test]
fn mouse_move_click_and_scroll_interrupt_typing_immediately() {
    let still = MouseSample { p: p2(500.0, 500.0), ..Default::default() };
    let start_typing = || {
        let (mut f, mut body) = live_enabled("midnight");
        for i in 0..24 {
            f.step(DT, &MouseSample { typed: i % 4 == 0, ..still }, &mut body);
        }
        assert_eq!(f.state.act, Act::Type);
        (f, body)
    };

    // 鼠标移动
    let (mut f, mut body) = start_typing();
    f.step(DT, &MouseSample { p: p2(580.0, 500.0), ..still }, &mut body);
    assert!(matches!(f.state.act, Act::Walk | Act::Run));

    // 左键点击
    let (mut f, mut body) = start_typing();
    f.step(DT, &MouseSample { left: true, left_clicks: 1, ..still }, &mut body);
    assert_eq!(f.state.act, Act::LeftPaw);

    // 右键点击
    let (mut f, mut body) = start_typing();
    f.step(DT, &MouseSample { right: true, right_clicks: 1, ..still }, &mut body);
    assert_eq!(f.state.act, Act::RightPaw);

    // 滚轮滚动
    let (mut f, mut body) = start_typing();
    f.step(DT, &MouseSample { scroll: 5.0, ..still }, &mut body);
    assert_eq!(f.state.act, Act::Roll);
}

#[test]
fn typing_interrupts_toy_and_wakes_from_sleep_first() {
    let still = MouseSample { p: p2(500.0, 500.0), ..Default::default() };

    // 1. 优先于闲置玩具
    let (mut f, mut body) = live_enabled("midnight");
    for _ in 0..900 {
        f.step(DT, &still, &mut body);
    }
    assert_eq!(f.state.act, Act::Play);
    assert!(f.state.toy_show > 0.9);
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    assert_eq!(f.state.act, Act::Type);
    for _ in 0..30 {
        f.step(DT, &still, &mut body);
    }
    assert!(f.state.toy_show < 0.05);
    assert!(f.state.key_show > 0.9);

    // 2. 睡着时先醒来（Act::Wake），播完后进入 Act::Type
    let (mut f, mut body) = live_enabled("midnight");
    f.toy = Plaything::None;
    for _ in 0..2700 {
        f.step(DT, &still, &mut body);
    }
    assert_eq!(f.state.act, Act::Sleep);
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
    assert_eq!(f.state.act, Act::Wake, "睡着时必须先播醒来动作");
    let mut saw_wake = false;
    let mut saw_type = false;
    for i in 0..100 {
        let typed = i % 10 == 0;
        f.step(DT, &MouseSample { typed, ..still }, &mut body);
        saw_wake |= f.state.act == Act::Wake;
        if f.state.act == Act::Type {
            saw_type = true;
            break;
        }
    }
    assert!(saw_wake && saw_type, "醒来后应自然衔接打字动作");
}

#[test]
fn desktop_pet_mode_types_in_place_and_wakes_from_sleep() {
    let (mut f, mut body) = live_enabled("midnight");
    let home = p2(320.0, 260.0);
    f.set_home(Some(home));
    f.toy = Plaything::None;
    let far = MouseSample { p: p2(1200.0, 700.0), ..Default::default() };

    // 在桌面宠物模式下打字：即使鼠标在远处活动/点击，角色仍在原位打字
    for i in 0..40 {
        let m = MouseSample {
            p: p2(1200.0 + i as f64 * 3.0, 700.0),
            left_clicks: u32::from(i == 15),
            scroll: if i == 20 { 4.0 } else { 0.0 },
            typed: i % 5 == 0,
            ..far
        };
        f.step(DT, &m, &mut body);
        assert_eq!(f.pos, home, "桌宠打字时必须留在原位");
    }
    assert_eq!(f.state.act, Act::Type);
    assert!(f.state.key_taps >= 3);
    assert!(f.suppresses_hide_typing());

    // 投喂小鱼干：中断打字去吃，吃完回到原位
    assert!(f.feed(p2(480.0, 260.0)));
    f.step(DT, &far, &mut body);
    assert_ne!(f.state.act, Act::Type);
    for _ in 0..400 {
        f.step(DT, &far, &mut body);
    }
    assert_eq!(f.pos, home);

    // 在原位睡着后打字：先醒来再原地打字
    for _ in 0..2700 {
        f.step(DT, &far, &mut body);
    }
    assert_eq!(f.state.act, Act::Sleep);
    f.step(DT, &MouseSample { typed: true, ..far }, &mut body);
    f.step(DT, &MouseSample { typed: true, ..far }, &mut body);
    assert_eq!(f.state.act, Act::Wake);
    let mut typed_after_wake = false;
    for i in 0..90 {
        f.step(DT, &MouseSample { typed: i % 8 == 0, ..far }, &mut body);
        assert_eq!(f.pos, home);
        if f.state.act == Act::Type {
            typed_after_wake = true;
            break;
        }
    }
    assert!(typed_after_wake);
}

#[test]
fn all_characters_and_dressed_outfits_support_typing_without_overflow() {
    let all = builtins();
    assert_eq!(all.len(), 21);
    let w = Wardrobe::builtin();
    let mut full = Outfit::default();
    for s in Slot::ALL {
        full.set(s, w.in_slot(s).next().map(|g| Worn::new(&g.id)));
    }

    for c in &all {
        let mut f = Follower::new(c.anchor, 11);
        f.keyboard_interact = true;
        f.jump(p2(500.0, 500.0));
        let mut body = Puppet::new(c);
        assert!(body.wear(&full, w).is_empty());
        let still = MouseSample { p: p2(500.0, 500.0), ..Default::default() };
        for i in 0..60 {
            f.step(DT, &MouseSample { typed: i % 6 == 0, ..still }, &mut body);
        }
        assert_eq!(f.state.act, Act::Type, "{}", c.id);
        match body.draw(&f.state) {
            Drawing::Rig(r) => {
                assert!(r.prims.len() <= MAX_PRIMS, "{} 超出图元上限", c.id);
                assert!(bytemuck::cast_slice::<_, f32>(&r.prims).iter().all(|v| v.is_finite()));
            }
            Drawing::Picture(p) => {
                assert!(p.at[0].is_finite() && p.at[1].is_finite() && p.rotation.is_finite());
            }
        }
    }
}

#[test]
fn every_zone_drives_its_own_paw_and_bursts_leave_no_queue() {
    for desktop in [false, true] {
        let (mut f, mut body) = live_enabled("midnight");
        let p = p2(500., 500.);
        if desktop {
            f.set_home(Some(p));
        }
        let still = MouseSample { p, ..Default::default() };
        f.step(DT, &MouseSample { typed: true, ..still }, &mut body);
        for zone in KeyZone::ALL {
            for frame in 0..10 {
                let typed = frame == 0;
                f.step(DT, &MouseSample { typed, key_zone: typed.then_some(zone), ..still }, &mut body);
                if frame == 2 {
                    let i = usize::from(!zone.left());
                    assert_eq!(f.state.key_zones[i], zone);
                    let press = [f.state.key_left_press, f.state.key_right_press];
                    assert!(press[i] > 0.9 && press[1 - i] < 0.01);
                }
            }
        }
        for i in 0..120 {
            f.step(DT, &MouseSample { typed: true, key_zone: Some(KeyZone::ALL[i % 15]), ..still }, &mut body);
        }
        let taps = f.state.key_taps;
        for _ in 0..60 {
            f.step(DT, &still, &mut body);
        }
        assert!(f.state.key_taps <= taps + 1);
        assert_eq!(f.state.key_zones[1], KeyZone::ALL[14]);
    }
}

#[test]
fn aside_eases_both_ways_and_leaves_protected_actions_alone() {
    let c = &builtins()[0];
    let mut f = Follower::new(c.anchor, 7);
    let mut body = Puppet::new(c);
    let mouse = MouseSample::default();
    f.jump(mouse.p);
    for _ in 0..120 {
        f.step(DT, &mouse, &mut body);
    }
    let start = f.pos.x;
    for direction in [1., 0., -1., 0.] {
        for _ in 0..90 {
            let prev = f.pos.x;
            f.step_aside(DT, direction);
            f.step(DT, &mouse, &mut body);
            assert!((f.pos.x - prev).abs() < 15.);
        }
        assert!((f.pos.x - start - direction * 150.).abs() < 2.);
    }
    f.keyboard_interact = true;
    assert!(!f.can_step_aside());
    f.keyboard_interact = false;
    for act in [Act::Sleep, Act::Fall, Act::Wake, Act::Eat] {
        f.state.play(act, true);
        assert!(!f.can_step_aside());
        f.step_aside(DT, 1.);
        assert_eq!(f.state.act, act);
    }
    f.state.play(Act::Idle, true);
    let home = p2(150., 50.);
    f.set_home(Some(home));
    assert!(!f.can_step_aside());
    f.step_aside(DT, 1.);
    assert_eq!(f.home(), Some(home));
}
