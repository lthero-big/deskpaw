//! 真正画出来检查（角色、动作、玩具与外观基础项）。需要显卡或软件渲染器（Linux 上是 `mesa-vulkan-drivers`）。

use cat_core::{builtins, math::*, Act, Character, Drawing, Look, Outfit, Slot, State, Toy, Wardrobe, Worn};
use cat_effects::{render_keyboard, render_toy, KeyboardInput, RenderTarget, Rgb, ToyInput, ToyKind};
use cat_render::Offscreen;
use image::RgbaImage;

mod common;
use common::{full_outfits, one_at_a_time, pieces, tile};

#[test]
fn every_character_and_move_is_whole_and_inside_the_canvas() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    for c in builtins() {
        for act in Act::ALL {
            for (t, heading) in [(0.1, -2.3), (0.6, -0.85), (1.4, PI / 2.0)] {
                let what = format!("{} {act:?} {t} {heading}", c.id);
                let i = tile(gpu, &c, &State::still(act, t, heading, 1.6));
                let (w, h) = i.dimensions();
                for (x, y, p) in i.enumerate_pixels() {
                    let border = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                    assert!(!border || p[3] < 128, "{what}：角色在 {x},{y} 被画布切掉");
                }
                assert_eq!(i.get_pixel(0, 0)[3], 0, "{what}：背景应透明");
                assert_eq!(pieces(&i), 1, "{what}：身体断开或没有画出来");
            }
        }
    }
}

#[test]
fn same_state_gives_the_same_picture() {
    let mut lock = one_at_a_time();
    let a = lock.fast();
    let b = Offscreen::new().unwrap();
    for c in builtins() {
        let s = State::still(Act::Walk, 0.3, -2.3, 1.6);
        assert!(tile(a, &c, &s) == tile(&b, &c, &s), "{}", c.id);
    }
}

#[test]
fn every_character_and_toy_fits_inside_canvas() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let samples: [(Toy, ToyKind, &[f32]); 4] = [
        (Toy::Yarn, ToyKind::Yarn, &[0.15, 0.55, 3.25, 3.55]),
        (Toy::Mouse, ToyKind::Mouse, &[0.8, 2.95, 3.8, 5.1]),
        (Toy::Feather, ToyKind::Feather, &[0.3, 1.1, 2.25, 2.55]),
        (Toy::Fish, ToyKind::Fish, &[0.35, 2.3, 3.8, 5.7]),
    ];

    let mut issues = Vec::new();
    for c in builtins() {
        let skin = gpu.load(&c).unwrap();
        for (toy, kind, times) in samples {
            for &t in times {
                for heading in [-2.35f32, -0.8f32] {
                    let s = State::still_play(toy, t, heading);
                    let what = format!("{} {toy:?} t={t} h={heading}", c.id);
                    let body = gpu.still(&c, &skin, &s, 1.0).unwrap();
                    let (w, h) = body.dimensions();
                    let mut bad = Vec::new();
                    for (x, y, p) in body.enumerate_pixels() {
                        let border = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                        if border && p[3] >= 128 {
                            bad.push((x, y, p[3]));
                        }
                    }
                    if !bad.is_empty() {
                        issues.push(format!(
                            "{what} body border hits={} first={:?} last={:?}",
                            bad.len(),
                            bad[0],
                            bad[bad.len() - 1]
                        ));
                    }
                    if pieces(&body) != 1 {
                        issues.push(format!("{what} pieces={}", pieces(&body)));
                    }

                    let spot = s.toy_spot();
                    let toy_img = render_toy(
                        &ToyInput {
                            toy: kind,
                            pos: [spot.p.x, spot.p.y, spot.p.z],
                            turn: spot.turn,
                            back: spot.back,
                            elapsed: s.toy_time,
                            heading: s.heading,
                            show: s.toy_show,
                            ..Default::default()
                        },
                        RenderTarget::new(1.0),
                    );
                    if let Some((min_x, min_y, max_x, max_y)) = toy_img.opaque_bounds() {
                        if min_x == 0 || min_y == 0 || max_x >= toy_img.width - 1 || max_y >= toy_img.height - 1 {
                            issues.push(format!("{what} toy bounds=({min_x},{min_y})..=({max_x},{max_y})"));
                        }
                    }
                }
            }
        }
    }
    assert!(issues.is_empty(), "边界/完整性问题：\n{}", issues.join("\n"));
}

#[test]
fn a_damaged_picture_is_an_error() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let bad = Character {
        id: "broken-picture".into(),
        name: "Broken".into(),
        category: cat_core::Category::Custom,
        word: "POP!".into(),
        voice: None,
        purr: None,
        accent: [0.9, 0.7, 0.2],
        anchor: cat_core::Anchor { reach: 33.0, scale: 1.0 },
        look: Look::Picture(cat_core::PictureSpec {
            file: "broken.png".into(),
            png: b"\x89PNG\r\n\x1a\ncorrupt".to_vec(),
            placement: cat_core::Placement::Centered,
            outline: [1.0; 3],
            outline_width: 1.0,
        }),
        outfit: Outfit::default(),
    };
    assert!(gpu.load(&bad).err().unwrap().contains("图片打不开"));
}

/// 键盘画在角色下层（DST_OVER）时，在左、右、正、背四种朝向下都清晰可见且不越界。
#[test]
fn keyboard_visible_under_character_in_all_four_orientations() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let orientations = [
        ("left", PI),
        ("left-front", -2.35),
        ("right", 0.0),
        ("right-front", -0.8),
        ("front", -PI / 2.0),
        ("back", PI / 2.0),
    ];
    for c in builtins() {
        let skin = gpu.load(&c).unwrap();
        let [r, g, b] = c.accent.map(|v| (255.0 * v).round() as u8);
        for (name, heading) in orientations {
            let s = State::still(Act::Type, 0.30, heading, 1.6);
            let body = gpu.still(&c, &skin, &s, 1.0).unwrap();
            let kb = render_keyboard(
                &KeyboardInput {
                    heading: s.heading,
                    show: s.key_show,
                    left_press: s.key_left_press,
                    right_press: s.key_right_press,
                    zones: s.key_zones,
                    accent: Rgb::new(r, g, b),
                },
                RenderTarget::new(1.0),
            );
            let (min_x, min_y, max_x, max_y) = kb.opaque_bounds().unwrap();
            assert!(
                min_x > 0 && min_y > 0 && max_x < kb.width - 1 && max_y < kb.height - 1,
                "{} {name} 小键盘被画布裁切",
                c.id
            );
            // 统计小键盘未被角色完全盖住（body alpha < 220）的可见像素数
            let mut visible_kb_pixels = 0usize;
            for y in 0..kb.height {
                for x in 0..kb.width {
                    if kb.pixel(x, y)[3] >= 128 && body.get_pixel(x, y)[3] < 220 {
                        visible_kb_pixels += 1;
                    }
                }
            }
            assert!(
                visible_kb_pixels >= 120,
                "{} {name} 朝向下小键盘被遮挡过多，仅剩 {visible_kb_pixels} 可见像素",
                c.id
            );
        }
    }
}

#[test]
fn idle_moves_stay_whole_and_in_bounds() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let outfits = full_outfits();
    let mut headphones = Outfit::default();
    headphones.set(Slot::Ears, Some(Worn::new("headphones")));
    let mut earbuds = Outfit::default();
    earbuds.set(Slot::Ears, Some(Worn::new("earbuds")));
    let samples = [(0.22, -2.35), (0.38, -0.8), (0.55, 0.0), (0.63, PI / 2.0), (0.82, -1.57)];
    for c in builtins() {
        let skin = gpu.load(&c).unwrap();
        let mut puppet = cat_core::Puppet::new(&c);
        // 裸身全角色 + 关键体型全套服装（含高礼帽、披风、背包、雨靴、头戴式/入耳式耳机）+ 其余新狗穿满与耳机
        let check_all_outfits = matches!(
            c.id.as_str(),
            "midnight" | "bunny" | "puppy" | "fox" | "bear" | "hamster" | "corgi" | "samoyed" | "duck"
        );
        let is_other_dog =
            matches!(c.id.as_str(), "shiba" | "golden" | "husky" | "border-collie" | "frenchie" | "poodle");
        let variants: Vec<Option<&Outfit>> = if check_all_outfits {
            std::iter::once(None).chain(outfits.iter().map(Some)).chain([Some(&headphones), Some(&earbuds)]).collect()
        } else if is_other_dog {
            vec![None, Some(&outfits[0]), Some(&headphones)]
        } else {
            vec![None, Some(&outfits[0])]
        };
        for (vi, outfit) in variants.into_iter().enumerate() {
            if let Some(o) = outfit {
                assert!(puppet.wear(o, Wardrobe::builtin()).is_empty());
            } else {
                puppet.wear(&c.outfit, Wardrobe::builtin());
            }
            for m in cat_core::MoveLibrary::builtin().items() {
                for (u, h) in samples {
                    let s = State::still_idle_move(m.clone(), m.duration() * u, h);
                    puppet.snap(&s);
                    let img = gpu.image(&puppet.draw(&s), &skin, 1.0).unwrap();
                    let what = format!("{} {} u={u} h={h} variant={vi}", c.id, m.id());
                    assert_eq!(pieces(&img), 1, "{what}");
                    for (x, y, p) in img.enumerate_pixels() {
                        if x == 0 || y == 0 || x + 1 == img.width() || y + 1 == img.height() {
                            assert!(p[3] < 128, "{what} {x},{y}");
                        }
                    }
                }
            }
        }
    }
}

/// 统计两张同尺寸图片不同的像素数及包围盒（左、上、右、下）。
fn diff_box(a: &RgbaImage, b: &RgbaImage) -> (usize, Option<(u32, u32, u32, u32)>) {
    let mut count = 0usize;
    let mut bounds = [u32::MAX, u32::MAX, 0, 0];
    for ((x, y, pa), pb) in a.enumerate_pixels().zip(b.pixels()) {
        if pa != pb {
            count += 1;
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        }
    }
    (count, (count > 0).then_some((bounds[0], bounds[1], bounds[2], bounds[3])))
}

/// 通过把 `butt[3]` 置 0 与正常帧逐像素对比，精确分离小「x」的像素。
fn butt_mark_diff(
    gpu: &Offscreen,
    c: &Character,
    outfit: &Outfit,
    state: &State,
    scale: f32,
) -> (usize, Option<(u32, u32, u32, u32)>, cat_core::quadruped::RigFrame) {
    let skin = gpu.load(c).unwrap();
    let mut puppet = cat_core::Puppet::new(c);
    puppet.wear(outfit, Wardrobe::builtin());
    puppet.snap(state);
    let Drawing::Rig(rig) = puppet.draw(state) else { unreachable!() };
    let mut no_mark = rig.clone();
    no_mark.uniforms.butt[3] = 0.0;
    let with_x = gpu.image(&Drawing::Rig(rig.clone()), &skin, scale).unwrap();
    let without_x = gpu.image(&Drawing::Rig(no_mark), &skin, scale).unwrap();
    let (count, bounds) = diff_box(&with_x, &without_x);
    (count, bounds, *rig)
}

#[test]
fn butt_x_position_visibility_and_clothing_occlusion() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let quadrupeds: Vec<_> = builtins().into_iter().filter(|c| matches!(c.look, Look::Quadruped(_))).collect();
    assert_eq!(quadrupeds.len(), 19);

    // 1. 全部四足角色：正面与侧面完全看不见（与无「x」逐像素相同）；背面在 1.0 与默认 0.72 缩放下都清晰可见、四象限完整且落在臀部球内。
    for c in &quadrupeds {
        for heading in [-PI / 2.0, 0.0, PI] {
            let s = State::still(Act::Idle, 0.6, heading, 1.6);
            let (diff, _, _) = butt_mark_diff(gpu, c, &Outfit::default(), &s, 1.0);
            assert_eq!(diff, 0, "{} 朝向 {heading} 不应露出屁股小「x」", c.id);
        }
        for scale in [1.0f32, 0.72] {
            let s = State::still(Act::Idle, 0.6, PI / 2.0, 1.6);
            let (diff, bounds, rig) = butt_mark_diff(gpu, c, &Outfit::default(), &s, scale);
            assert!(diff >= 10, "{} scale={scale} 背面应看得到清晰的小「x」，仅 {diff} 像素", c.id);
            let (x0, y0, x1, y1) = bounds.unwrap();
            assert!(
                x1 - x0 >= 3 && y1 - y0 >= 3,
                "{} scale={scale} 小「x」过扁或被截断：{}x{}",
                c.id,
                x1 - x0 + 1,
                y1 - y0 + 1
            );
            let hip = rig.prims[0].a;
            let h = (cat_core::CANVAS.1 * scale).round();
            let (cx, cy) = ((x0 + x1) as f32 * 0.5 / scale, (h - (y0 + y1) as f32 * 0.5) / scale);
            assert!(
                (cx - hip[0]).hypot(cy - hip[1]) <= hip[3] + 1.5,
                "{} scale={scale} 小「x」漂移出臀部：({cx:.1},{cy:.1}) vs hip ({:.1},{:.1}) r={:.1}",
                c.id,
                hip[0],
                hip[1],
                hip[3]
            );
        }
    }

    // 2. 各动作背面：走、跑、坐、趴、扑、伸懒腰、喂食、玩玩具、转圈都紧贴臀部不漂移。
    let cat = quadrupeds.iter().find(|c| c.id == "marmalade").unwrap();
    let moves = cat_core::MoveLibrary::builtin();
    let idle_pounce = State::still_idle_move(moves.get("pounce").unwrap().clone(), 0.6, PI / 2.0);
    let idle_loaf = State::still_idle_move(moves.get("loaf").unwrap().clone(), 2.0, PI / 2.0);
    let idle_spin = State::still_idle_move(moves.get("spin").unwrap().clone(), 0.8, -PI / 2.0);
    let poses = [
        ("walk", State::still(Act::Walk, 0.3, PI / 2.0, 1.6)),
        ("run", State::still(Act::Run, 0.3, PI / 2.0, 1.6)),
        ("sit", State::still(Act::Sit, 0.6, PI / 2.0, 1.6)),
        ("sleep", State::still(Act::Sleep, 1.2, PI / 2.0, 1.6)),
        ("stretch", State::still(Act::Stretch, 0.5, PI / 2.0, 1.6)),
        ("eat", State::still(Act::Eat, 0.5, PI / 2.0, 1.6)),
        ("pounce", State::still(Act::Pounce, 0.15, PI / 2.0, 1.6)),
        ("play_mouse", State::still_play(Toy::Mouse, 0.4, PI / 2.0)),
        ("idle_pounce", idle_pounce),
        ("idle_loaf", idle_loaf),
        ("idle_spin_back", idle_spin),
    ];
    for (name, s) in poses {
        let (diff, bounds, rig) = butt_mark_diff(gpu, cat, &Outfit::default(), &s, 1.0);
        assert!(diff >= 8, "{name} 背面应看得到小「x」，仅 {diff} 像素");
        let (x0, y0, x1, y1) = bounds.unwrap();
        let hip = rig.prims[0].a;
        let (cx, cy) = ((x0 + x1) as f32 * 0.5, cat_core::CANVAS.1 - (y0 + y1) as f32 * 0.5);
        assert!(
            (cx - hip[0]).hypot(cy - hip[1]) <= hip[3] + 1.5,
            "{name} 小「x」漂移：({cx:.1},{cy:.1}) vs hip ({:.1},{:.1}) r={:.1}",
            hip[0],
            hip[1],
            hip[3]
        );
    }
    // 尾巴垂到臀部正中（玩毛线球 t=0 时 tail_side=0、tail_base.z=-4）时，小「x」被尾巴遮挡。
    let (tail_blocked, _, _) =
        butt_mark_diff(gpu, cat, &Outfit::default(), &State::still_play(Toy::Yarn, 0.0, PI / 2.0), 1.0);
    assert_eq!(tail_blocked, 0, "尾巴挡在臀部正中时小「x」应被尾巴遮挡");

    // 3. 服装遮挡：背带裤盖住臀部时不显示；披风在坐姿下垂盖住臀部时显著遮挡；毛衣不盖臀部时正常显示。
    let back = State::still(Act::Idle, 0.6, PI / 2.0, 1.6);
    let sit_back = State::still(Act::Sit, 0.6, PI / 2.0, 1.6);
    let (bare_sit, _, _) = butt_mark_diff(gpu, cat, &Outfit::default(), &sit_back, 1.0);
    let mut overalls = Outfit::default();
    overalls.set(Slot::Body, Some(Worn::new("overalls")));
    assert_eq!(butt_mark_diff(gpu, cat, &overalls, &back, 1.0).0, 0, "穿背带裤时屁股小「x」应被完全遮挡");

    let mut cape = Outfit::default();
    cape.set(Slot::Back, Some(Worn::new("cape")));
    let (cape_sit, _, _) = butt_mark_diff(gpu, cat, &cape, &sit_back, 1.0);
    assert!(cape_sit < bare_sit / 2, "坐姿穿披风时应遮挡掉大部分小「x」：{cape_sit} vs {bare_sit}");

    let mut sweater = Outfit::default();
    sweater.set(Slot::Body, Some(Worn::new("sweater")));
    assert!(butt_mark_diff(gpu, cat, &sweater, &back, 1.0).0 >= 8, "穿毛衣时臀部下方小「x」应仍可见");

    // 披风与背包绝不穿模到服装像素上：改变服装颜色时，小「x」的可见像素集合不变。
    for (item, state) in [("cape", &back), ("cape", &sit_back), ("backpack", &back)] {
        let mut o1 = Outfit::default();
        o1.set(Slot::Back, Some(Worn { item: item.into(), colors: vec![[1.0, 0.0, 1.0], [0.0, 1.0, 1.0]] }));
        let mut o2 = Outfit::default();
        o2.set(Slot::Back, Some(Worn { item: item.into(), colors: vec![[0.1, 0.2, 0.3], [0.4, 0.5, 0.6]] }));
        let (diff1, bounds1, _) = butt_mark_diff(gpu, cat, &o1, state, 1.0);
        let (diff2, bounds2, _) = butt_mark_diff(gpu, cat, &o2, state, 1.0);
        assert_eq!((diff1, bounds1), (diff2, bounds2), "{item} 换色不应改变被遮挡/露出区域");
    }
}

#[test]
fn outline_width_zero_max_and_custom_color() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let rigged: Vec<_> = builtins().into_iter().filter(|c| !matches!(c.look, Look::Picture(_))).collect();

    // 1. 描边粗细为 0 时，不同描边颜色应产生逐像素完全相同的画面（证明完全无描边残留）。
    let midnight = rigged.iter().find(|c| c.id == "midnight").unwrap();
    let skin = gpu.load(midnight).unwrap();
    let s = State::still(Act::Idle, 0.6, -0.85, 1.6);
    let mut p_white = cat_core::Puppet::new(midnight);
    p_white.set_outline(0.0, Some([1.0, 1.0, 1.0]));
    p_white.snap(&s);
    let mut p_magenta = cat_core::Puppet::new(midnight);
    p_magenta.set_outline(0.0, Some([1.0, 0.0, 1.0]));
    p_magenta.snap(&s);
    let img_w = gpu.image(&p_white.draw(&s), &skin, 1.0).unwrap();
    let img_m = gpu.image(&p_magenta.draw(&s), &skin, 1.0).unwrap();
    assert!(img_w == img_m, "描边粗细为 0 时不应残留任何描边颜色");

    // 2. 自定义描边颜色在描边区域生效。
    let mut p_cyan = cat_core::Puppet::new(midnight);
    p_cyan.set_outline(1.0, Some([0.0, 0.9, 0.9]));
    p_cyan.snap(&s);
    let img_c = gpu.image(&p_cyan.draw(&s), &skin, 1.0).unwrap();
    let cyan_pixels = img_c.pixels().filter(|p| p[3] > 200 && p[0] < 30 && p[1] > 200 && p[2] > 200).count();
    assert!(cyan_pixels > 200, "自定义描边颜色未生效，仅 {cyan_pixels} 像素");

    // 3. 描边调到最粗（2.0）时，全部四足角色在全动作、闲置小动作、四种玩具（小鱼按 0.1 秒取样）及穿满搭配下仍完整且不出 240×220 画布。
    let check_bounds = |img: &RgbaImage, what: &str| {
        let (w, h) = img.dimensions();
        for (x, y, p) in img.enumerate_pixels() {
            let border = x == 0 || y == 0 || x == w - 1 || y == h - 1;
            assert!(!border || p[3] < 128, "{what} 最粗描边超出画布 ({x},{y})");
        }
        assert_eq!(pieces(img), 1, "{what} 最粗描边身体断开");
    };
    let outfits = full_outfits();
    let toy_samples: [(Toy, &[f32]); 3] = [
        (Toy::Yarn, &[0.15, 0.55, 3.25, 3.55]),
        (Toy::Mouse, &[0.8, 2.95, 3.8, 5.1]),
        (Toy::Feather, &[0.3, 1.1, 2.25, 2.55]),
    ];
    for c in &rigged {
        let skin = gpu.load(c).unwrap();
        let mut puppet = cat_core::Puppet::new(c);
        puppet.set_outline(2.0, None);
        for act in Act::ALL {
            for (t, heading) in [(0.1, -2.3), (0.6, -0.85), (1.4, PI / 2.0)] {
                let s = State::still(act, t, heading, 1.6);
                puppet.snap(&s);
                let img = gpu.image(&puppet.draw(&s), &skin, 1.0).unwrap();
                check_bounds(&img, &format!("{} {act:?} t={t} h={heading}", c.id));
            }
        }
        for m in cat_core::MoveLibrary::builtin().items() {
            for (u, heading) in [(0.38, -0.8), (0.63, PI / 2.0)] {
                let s = State::still_idle_move(m.clone(), m.duration() * u, heading);
                puppet.snap(&s);
                let img = gpu.image(&puppet.draw(&s), &skin, 1.0).unwrap();
                check_bounds(&img, &format!("{} {m:?} u={u} h={heading}", c.id));
            }
        }
        for (toy, times) in toy_samples {
            for &t in times {
                for heading in [-2.35f32, -0.8] {
                    let s = State::still_play(toy, t, heading);
                    puppet.snap(&s);
                    let img = gpu.image(&puppet.draw(&s), &skin, 1.0).unwrap();
                    check_bounds(&img, &format!("{} {toy:?} t={t} h={heading}", c.id));
                }
            }
        }
        // 小鱼周期（代表体型 0.1 秒密采，其余 0.2 秒采样，覆盖仰面蹬腿阶段）。
        let fish_step = if matches!(
            c.id.as_str(),
            "midnight"
                | "bunny"
                | "fox"
                | "bear"
                | "puppy"
                | "hamster"
                | "corgi"
                | "frenchie"
                | "samoyed"
                | "husky"
                | "duck"
        ) {
            1
        } else {
            2
        };
        for step in (0..=64).step_by(fish_step) {
            let t = step as f32 * 0.1;
            let heading = if (step / fish_step) % 2 == 0 { -2.35 } else { -0.8 };
            let s = State::still_play(Toy::Fish, t, heading);
            puppet.snap(&s);
            let img = gpu.image(&puppet.draw(&s), &skin, 1.0).unwrap();
            check_bounds(&img, &format!("{} Fish t={t:.1} h={heading}", c.id));
        }
    }
    // 穿满衣服的代表体型（含兔子长耳、狐狸蓬尾、熊/仓鼠胖体型及柯基/法斗/萨摩耶/泰迪等代表新狗）在最粗描边下也不出画布。
    for id in ["midnight", "bunny", "fox", "bear", "puppy", "hamster", "corgi", "frenchie", "samoyed", "poodle", "duck"]
    {
        let c = rigged.iter().find(|c| c.id == id).unwrap();
        let skin = gpu.load(c).unwrap();
        for (oi, outfit) in outfits.iter().enumerate() {
            let mut puppet = cat_core::Puppet::new(c);
            puppet.set_outline(2.0, None);
            assert!(puppet.wear(outfit, Wardrobe::builtin()).is_empty());
            for (label, s) in [
                ("idle", State::still(Act::Idle, 0.6, -0.85, 1.6)),
                ("run", State::still(Act::Run, 0.3, -2.3, 1.6)),
                ("sit", State::still(Act::Sit, 0.6, PI / 2.0, 1.6)),
                ("fall", State::still(Act::Fall, 1.4, PI / 2.0, 1.6)),
                ("yarn", State::still_play(Toy::Yarn, 0.55, -0.8)),
                ("mouse", State::still_play(Toy::Mouse, 2.95, -2.35)),
                ("fish_roll", State::still_play(Toy::Fish, 3.2, -2.35)),
                ("fish_roll2", State::still_play(Toy::Fish, 4.1, -0.8)),
                ("feather", State::still_play(Toy::Feather, 2.25, -0.8)),
            ] {
                puppet.snap(&s);
                let img = gpu.image(&puppet.draw(&s), &skin, 1.0).unwrap();
                check_bounds(&img, &format!("{id} outfit#{oi} {label}"));
            }
        }
    }
}

/// 桌宠抬头看上方：各种服装都不断开、不出画布，脸也看得见。可用 GAZE_PREVIEW 存图。
#[test]
fn looking_up_stays_whole_and_in_bounds() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let mut outfits = vec![Outfit::default()];
    outfits.extend(full_outfits());
    let all = builtins();
    let mut sheet = RgbaImage::from_pixel(240 * 4, 220 * all.len() as u32, image::Rgba([244, 244, 242, 255]));
    for (row, c) in all.iter().enumerate() {
        let skin = gpu.load(c).unwrap();
        for (i, outfit) in outfits.iter().enumerate() {
            let mut puppet = cat_core::Puppet::new(c);
            puppet.wear(outfit, Wardrobe::builtin());
            for (j, (act, side)) in [(Act::Idle, 1.), (Act::Sit, -1.)].into_iter().enumerate() {
                let mut s = State::still(act, 1., -PI / 2. + side * 0.85, 1.6);
                s.gaze = cat_core::Gaze { yaw: 0.5 * side, up: 0.45, weight: 1. };
                puppet.snap(&s);
                let img = gpu.image(&puppet.draw(&s), &skin, 1.).unwrap();
                let what = format!("{} {act:?} 第 {i} 套", c.id);
                assert_eq!(pieces(&img), 1, "{what}");
                for (x, y, p) in img.enumerate_pixels() {
                    if x == 0 || y == 0 || x + 1 == img.width() || y + 1 == img.height() {
                        assert!(p[3] < 128, "{what} {x},{y}");
                    }
                }
                if i < 2 {
                    image::imageops::overlay(&mut sheet, &img, ((i * 2 + j) * 240) as i64, row as i64 * 220);
                }
            }
        }
    }
    if let Some(path) = std::env::var_os("GAZE_PREVIEW") {
        sheet.save(path).unwrap();
    }
}

/// 柯尔鸭像素级外观回归测试：
/// 1) 斜侧面近侧眼睛圆润清晰（不横向拉扁、不发糊）且闭眼线无大面积灰拖影；
/// 2) 斜侧面鸭嘴单一连通、无散落橙色碎点；
/// 3) 正侧/背斜侧/背面戴三种眼镜不翘出头部轮廓，正面与斜侧爱心镜完整盖住黑眼睛。
#[test]
fn call_duck_eyes_beak_and_glasses_pixel_quality() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let duck = builtins().into_iter().find(|c| c.id == "duck").expect("内置应有柯尔鸭");
    let skin = gpu.load(&duck).unwrap();
    let bare = Outfit::default();

    let render_duck = |outfit: &Outfit, state: &State, scale: f32| -> (RgbaImage, cat_core::quadruped::RigFrame) {
        let mut puppet = cat_core::Puppet::new(&duck);
        assert!(puppet.wear(outfit, Wardrobe::builtin()).is_empty());
        puppet.snap(state);
        let drawing = puppet.draw(state);
        let Drawing::Rig(rig) = &drawing else { unreachable!() };
        let img = gpu.image(&drawing, &skin, scale).unwrap();
        (img, (**rig).clone())
    };

    // 4-连通分量统计工具：返回每个连通块的面积与外接框 (area, x0, y0, x1, y1)
    let components = |img: &RgbaImage, pred: &dyn Fn(u32, u32, image::Rgba<u8>) -> bool| -> Vec<(usize, u32, u32, u32, u32)> {
        let (w, h) = img.dimensions();
        let mut seen = vec![false; (w * h) as usize];
        let mut out = Vec::new();
        for sy in 0..h {
            for sx in 0..w {
                let idx = (sy * w + sx) as usize;
                if seen[idx] || !pred(sx, sy, *img.get_pixel(sx, sy)) {
                    continue;
                }
                let mut stack = vec![(sx, sy)];
                seen[idx] = true;
                let (mut area, mut x0, mut y0, mut x1, mut y1) = (0usize, sx, sy, sx, sy);
                while let Some((x, y)) = stack.pop() {
                    area += 1;
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                    for (nx, ny) in [
                        (x.saturating_sub(1), y),
                        ((x + 1).min(w - 1), y),
                        (x, y.saturating_sub(1)),
                        (x, (y + 1).min(h - 1)),
                    ] {
                        let ni = (ny * w + nx) as usize;
                        if !seen[ni] && pred(nx, ny, *img.get_pixel(nx, ny)) {
                            seen[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
                out.push((area, x0, y0, x1, y1));
            }
        }
        out
    };

    // 1. 斜侧面（静止/走/跑/拖动/打字/左右扭动）近侧睁眼应保持圆润豆豆眼，宽高比接近 1:1 且核心像素清晰深黑
    let sway_mv = cat_core::MoveLibrary::builtin().get("sway").unwrap().clone();
    let sway = State::still_idle_move(sway_mv.clone(), sway_mv.duration() * 0.35, -0.85);
    let mut typing_s = State::still(Act::Type, 0.4, -0.85, 1.6);
    typing_s.key_show = 1.0;
    let eye_cases = [
        ("front_idle", State::still(Act::Idle, 0.5, -PI / 2.0, 1.6)),
        ("3/4_idle", State::still(Act::Idle, 0.5, -0.85, 1.6)),
        ("3/4_walk", State::still(Act::Walk, 0.25, -0.75, 1.6)),
        ("3/4_run", State::still(Act::Run, 0.25, -0.75, 1.6)),
        ("3/4_drag", State::still(Act::Drag, 0.3, -0.85, 1.6)),
        ("3/4_type", typing_s),
        ("3/4_sway", sway),
    ];
    for (name, s) in &eye_cases {
        let (img, rig) = render_duck(&bare, s, 2.0);
        let (_, h) = img.dimensions();
        let hy = h as f32 - rig.head.y * 2.0;
        let comps = components(&img, &|_x, y, p| {
            (y as f32) < hy + 36.0
                && p[3] > 220
                && p[0] < 110
                && p[1] < 110
                && p[2] < 110
        });
        // 近侧眼睛为面积最大的黑色连通块
        let near = comps.iter().copied().max_by_key(|c| c.0).unwrap_or_else(|| panic!("{name} 未检测到眼睛"));
        let ew = (near.3 - near.1 + 1) as f32;
        let eh = (near.4 - near.2 + 1) as f32;
        let ratio = ew / eh;
        eprintln!("eye[{name}]: area={} box={ew:.0}x{eh:.0} ratio={ratio:.2}", near.0);
        assert!(
            (0.76..=1.28).contains(&ratio) && near.0 >= 40,
            "{name} 近侧眼睛拉扁或过糊: area={} box={ew:.0}x{eh:.0} ratio={ratio:.2}",
            near.0
        );
    }

    // 1.5 正侧面站立、走路、奔跑全循环：近侧眼睛必须清晰可见（面积不低于静态正侧面的 65%）且不与嘴重叠
    let side_eye_and_beak = |s: &State| -> (usize, (u32, u32, u32, u32), (u32, u32, u32, u32)) {
        let (img, rig) = render_duck(&bare, s, 2.0);
        let (_, h) = img.dimensions();
        let hy = h as f32 - rig.head.y * 2.0;
        let neck_y = (h as f32 - (rig.head.y - 24.0) * 2.0) as u32;
        let eyes = components(&img, &|_x, y, p| {
            (y as f32) < hy + 36.0 && p[3] > 220 && p[0] < 110 && p[1] < 110 && p[2] < 110
        });
        let near_eye = eyes.iter().copied().max_by_key(|c| c.0).unwrap_or((0, 0, 0, 0, 0));
        let orange = components(&img, &|_x, y, p| {
            y < neck_y && p[3] > 200 && p[0] > 185 && p[1] > 95 && p[2] < 115 && (p[0] as i32 - p[2] as i32) > 95
        });
        let beak = orange.iter().copied().max_by_key(|c| c.0).unwrap_or((0, 0, 0, 0, 0));
        (near_eye.0, (near_eye.1, near_eye.2, near_eye.3, near_eye.4), (beak.1, beak.2, beak.3, beak.4))
    };
    let (static_side_area, static_eye_box, static_beak_box) =
        side_eye_and_beak(&State::still(Act::Idle, 0.5, 0.0, 1.6));
    eprintln!(
        "side_static: eye_area={static_side_area} eye_box={static_eye_box:?} beak_box={static_beak_box:?}"
    );
    assert!(static_side_area >= 65, "正侧面静态近侧眼睛面积过小: {static_side_area}");
    let boxes_overlap = |a: (u32, u32, u32, u32), b: (u32, u32, u32, u32)| {
        a.0 <= b.2 && a.2 >= b.0 && a.1 <= b.3 && a.3 >= b.1
    };
    assert!(
        !boxes_overlap(static_eye_box, static_beak_box),
        "正侧面静态眼睛与嘴重叠: eye={static_eye_box:?} beak={static_beak_box:?}"
    );
    let min_cycle_area = (static_side_area * 65) / 100;
    for (act_name, act) in [("walk", Act::Walk), ("run", Act::Run)] {
        let mut worst = usize::MAX;
        for step in 0..12 {
            let phase = step as f32 / 12.0;
            let mut s = State::still(act, 0.4, 0.0, 1.6);
            s.phase = phase;
            let (area, ebox, bbox) = side_eye_and_beak(&s);
            worst = worst.min(area);
            assert!(
                area >= min_cycle_area,
                "正侧面 {act_name} phase={phase:.2} 眼睛面积过小: {area} < {min_cycle_area}（静态 {static_side_area}）"
            );
            assert!(
                !boxes_overlap(ebox, bbox),
                "正侧面 {act_name} phase={phase:.2} 眼睛与嘴重叠: eye={ebox:?} beak={bbox:?}"
            );
        }
        eprintln!("side_{act_name}_cycle: min_eye_area={worst} (static={static_side_area}, floor={min_cycle_area})");
    }

    // 1.6 睡姿：嘴必须完全藏进翅膀（头部区域 0 个橙色嘴像素），且闭眼线清晰可见
    for (sname, heading) in [("sleep-R", -0.85f32), ("sleep-L", -2.29)] {
        let s = State::still(Act::Sleep, 1.2, heading, 1.6);
        let (img, rig) = render_duck(&bare, &s, 2.0);
        let (_, h) = img.dimensions();
        let neck_y = (h as f32 - (rig.head.y - 24.0) * 2.0) as u32;
        let exposed_beak: usize = img
            .enumerate_pixels()
            .filter(|&(_x, y, p)| {
                y < neck_y && p[3] > 200 && p[0] > 185 && p[1] > 95 && p[2] < 115 && (p[0] as i32 - p[2] as i32) > 95
            })
            .count();
        let closed_arc: usize = img
            .enumerate_pixels()
            .filter(|&(_x, y, p)| y < neck_y && p[3] > 200 && p[0] < 130 && p[1] < 130 && p[2] < 130)
            .count();
        eprintln!("{sname}: exposed_beak={exposed_beak} closed_arc={closed_arc}");
        assert_eq!(exposed_beak, 0, "{sname} 睡姿仍露出 {exposed_beak} 个橙色嘴像素");
        assert!(closed_arc >= 18, "{sname} 睡姿闭眼线不清晰，仅 {closed_arc} 像素");
    }

    // 2. 多个朝向（正面、-1.2、-0.85、-0.5、左斜侧、正侧面）鸭嘴：橙色像素必须为单一连通块（零散落橙点）
    for (name, heading) in
        [("front", -PI / 2.0), ("-1.2", -1.2), ("-0.85", -0.85), ("-0.5", -0.5), ("-2.29", -2.29), ("side", 0.0)]
    {
        let s = State::still(Act::Idle, 0.5, heading, 1.6);
        let (img, rig) = render_duck(&bare, &s, 2.0);
        let (_, h) = img.dimensions();
        // 头部下缘以上的橙色像素全部属于鸭嘴（排除下方橙色鸭脚）
        let neck_y = (h as f32 - (rig.head.y - 24.0) * 2.0) as u32;
        let orange = components(&img, &|_x, y, p| {
            y < neck_y && p[3] > 200 && p[0] > 185 && p[1] > 95 && p[2] < 115 && (p[0] as i32 - p[2] as i32) > 95
        });
        assert_eq!(
            orange.len(),
            1,
            "鸭嘴 {name} 存在碎点或分裂（连通块 {} 个）: {orange:?}",
            orange.len()
        );
        assert!(orange[0].0 >= 120, "鸭嘴 {name} 面积过小: {}", orange[0].0);

        // 正侧扁嘴一体化检查：从根到尖每一列橙色应为单一连续竖段，不存在上下两瓣分叉造成的 V 形凹口
        if name == "side" {
            let (bx0, _by0, bx1, _by1) = (orange[0].1, orange[0].2, orange[0].3, orange[0].4);
            let mut heights: Vec<(u32, u32)> = Vec::new();
            for x in bx0..=bx1 {
                let mut runs = 0usize;
                let mut in_run = false;
                let mut count = 0u32;
                for y in 0..neck_y {
                    let p = img.get_pixel(x, y);
                    let is_orange = p[3] > 200
                        && p[0] > 185
                        && p[1] > 95
                        && p[2] < 115
                        && (p[0] as i32 - p[2] as i32) > 95;
                    if is_orange {
                        if !in_run {
                            runs += 1;
                            in_run = true;
                        }
                        count += 1;
                    } else {
                        in_run = false;
                    }
                }
                assert_eq!(runs, 1, "正侧扁嘴 x={x} 竖向分裂成 {runs} 段（上下分叉）");
                heights.push((x, count));
            }
            for i in 2..heights.len().saturating_sub(2) {
                let h_mid = heights[i].1;
                let h_neighbor_min = heights[i - 2].1.min(heights[i + 2].1);
                assert!(
                    h_mid + 1 >= h_neighbor_min,
                    "正侧扁嘴 x={} 出现上下分叉凹口（高度 {h_mid} < 两侧最小 {h_neighbor_min}）: {heights:?}",
                    heights[i].0
                );
            }
        }
    }

    // 3. 三种眼镜转身（0..=π/2）检查：
    //    - 任意朝向均不得翘出额头上方轮廓，背面（1.35 / π/2）整体轮廓外 0 像素突出；
    //    - 从 0 到 1.57 逐步转动时，只要裸身近侧眼睛可见，镜片像素就必须保留在眼区附近（不提前消失）。
    for item in ["round-glasses", "sunglasses", "heart-glasses"] {
        let mut o = Outfit::default();
        o.set(Slot::Eyes, Some(Worn::new(item)));

        for &heading in &[0.0f32, 0.2, 0.35, 0.5, 0.6, 0.75, 0.85, 0.9, 1.0, 1.15, 1.35, PI / 2.0] {
            let s = State::still(Act::Idle, 0.5, heading, 1.6);
            let (bare_img, rig) = render_duck(&bare, &s, 1.0);
            let (worn_img, _) = render_duck(&o, &s, 1.0);
            let (w, h) = bare_img.dimensions();
            // 背面（>= 1.25）：整个头部轮廓外 0 像素突出；侧面/背斜侧：头顶上方（高于头顶向下 6px）0 像素翘出
            let head_min_y = bare_img
                .enumerate_pixels()
                .filter(|&(_x, _y, p)| p[3] > 180)
                .map(|(_x, y, _p)| y)
                .min()
                .unwrap_or(0);
            let eye_top_y = head_min_y + 6;
            let hy = h as f32 - rig.head.y;
            let full_back = heading >= 1.25;
            let mut extra = 0usize;
            let mut min_y = h;
            for y in 0..h {
                for x in 0..w {
                    let wp = worn_img.get_pixel(x, y);
                    let bp = bare_img.get_pixel(x, y);
                    if wp[3] > 180 && bp[3] < 40 && (full_back || y < eye_top_y) {
                        extra += 1;
                        min_y = min_y.min(y);
                    }
                }
            }
            assert_eq!(
                extra, 0,
                "{item} 在朝向 {heading:.2} 超出头部轮廓（多出 {extra} 像素，最高 y={min_y} vs eye_top_y={eye_top_y}）"
            );

            // 检查裸身在头部区域是否仍看得到近侧眼睛，若是则镜片必须仍可见
            let eye_pts: Vec<(u32, u32)> = bare_img
                .enumerate_pixels()
                .filter(|&(_x, y, p)| {
                    (y as f32) < hy + 18.0 && p[3] > 220 && p[0] < 110 && p[1] < 110 && p[2] < 110
                })
                .map(|(x, y, _)| (x, y))
                .collect();
            if eye_pts.len() >= 4 {
                let x0 = eye_pts.iter().map(|p| p.0).min().unwrap().saturating_sub(5);
                let x1 = (eye_pts.iter().map(|p| p.0).max().unwrap() + 5).min(w - 1);
                let y0 = eye_pts.iter().map(|p| p.1).min().unwrap().saturating_sub(5);
                let y1 = (eye_pts.iter().map(|p| p.1).max().unwrap() + 5).min(h - 1);
                let mut lens_diff = 0usize;
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let a = bare_img.get_pixel(x, y);
                        let b = worn_img.get_pixel(x, y);
                        let d = (a[0] as i32 - b[0] as i32).abs()
                            + (a[1] as i32 - b[1] as i32).abs()
                            + (a[2] as i32 - b[2] as i32).abs();
                        if d > 45 {
                            lens_diff += 1;
                        }
                    }
                }
                eprintln!(
                    "glasses_turn[{item} h={heading:.2}]: bare_eye_px={} lens_diff_near_eye={lens_diff}",
                    eye_pts.len()
                );
                assert!(
                    lens_diff >= 4,
                    "{item} 在朝向 {heading:.2} 眼睛仍可见（{} px），但镜片已提前消失（差异仅 {lens_diff} px）",
                    eye_pts.len()
                );
            }
        }
    }

    // 4. 毛衣与条纹衫短袖单调变色测试 + 毛衣正背面领口无米色缺口
    //    覆盖 6 个朝向 × 5 个动作（待机、伸懒腰、走、跑、吃东西）：
    //    - 整只翅膀只允许在翅根（Foreleg）画短袖与单一袖口，外段翅尖（Forelow）绝不着色；
    //    - 沿翅根到翅尖采样，颜色只能按“衣服 -> 袖口 -> 羽毛”变化一次，离开衣服后不能再出现衣服色；
    //    - 外段翅尖区域零绿色/深蓝飞块；毛衣正面领口下与背面领口零米色缺口。
    {
        let mut sweater = Outfit::default();
        sweater.set(Slot::Body, Some(Worn::new("sweater")));
        let mut striped = Outfit::default();
        striped.set(Slot::Body, Some(Worn::new("striped-shirt")));

        let is_green = |p: &image::Rgba<u8>| {
            p[3] > 200 && p[1] as i32 > p[0] as i32 + 15 && p[1] as i32 > p[2] as i32 + 15
        };
        let is_navy = |p: &image::Rgba<u8>| {
            p[3] > 200 && p[2] as i32 > p[0] as i32 + 25 && p[2] as i32 > p[1] as i32 + 12
        };
        let pixel_diff = |a: &image::Rgba<u8>, b: &image::Rgba<u8>| {
            (a[0] as i32 - b[0] as i32)
                .abs()
                .max((a[1] as i32 - b[1] as i32).abs())
                .max((a[2] as i32 - b[2] as i32).abs())
        };

        let poses: [(&str, Act, f32, f32); 5] = [
            ("idle", Act::Idle, 0.5, 0.0),
            ("stretch", Act::Stretch, 0.55, 0.0),
            ("walk", Act::Walk, 0.4, 0.25),
            ("run", Act::Run, 0.4, 0.25),
            ("eat", Act::Eat, 0.45, 0.0),
        ];
        let headings = [-PI / 2.0, -0.85, 0.0, 0.7, 1.2, PI / 2.0];

        for (act_name, act, t, phase) in poses {
            for &heading in &headings {
                let mut s = State::still(act, t, heading, 1.6);
                s.phase = phase;
                let (bare_img, _) = render_duck(&bare, &s, 2.0);
                let (sw_img, rig_sw) = render_duck(&sweater, &s, 2.0);
                let (st_img, rig_st) = render_duck(&striped, &s, 2.0);
                let (w, h) = bare_img.dimensions();

                // 短袖布局：仅 Foreleg（3）与单一袖口层（10）着色，Forelow（4）绝不着色
                assert!(rig_sw.uniforms.paint[3].color[3] > 0.5 && rig_sw.uniforms.paint[3].range[1] < 0.6);
                assert!(rig_sw.uniforms.paint[10].color[3] > 0.5 && rig_sw.uniforms.paint[10].range[1] < 0.75);
                assert_eq!(rig_sw.uniforms.paint[4].color[3], 0.0, "毛衣翅尖 Forelow 不应着色");
                assert!(rig_st.uniforms.paint[3].color[3] > 0.5 && rig_st.uniforms.paint[3].range[1] < 0.65);
                assert_eq!(rig_st.uniforms.paint[4].color[3], 0.0, "条纹衫翅尖 Forelow 不应着色");

                // 沿每只翅膀（Foreleg + Forelow）从翅根到翅尖采样，验证单调变色：衣服 -> 袖口 -> 羽毛
                let forelegs: Vec<_> = rig_sw.prims.iter().filter(|p| p.info[0] == 3.0).collect();
                let forelows: Vec<_> = rig_sw.prims.iter().filter(|p| p.info[0] == 4.0).collect();
                assert_eq!(forelegs.len(), 2);
                assert_eq!(forelows.len(), 2);

                let cone = |px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, ra: f32, rb: f32| -> f32 {
                    let (bax, bay) = (bx - ax, by - ay);
                    let l2 = bax * bax + bay * bay;
                    let dr = ra - rb;
                    if l2 <= dr * dr + 1e-4 {
                        return ((px - ax).hypot(py - ay) - ra).min((px - bx).hypot(py - by) - rb);
                    }
                    let l = l2.sqrt();
                    let (dx, dy) = (bax / l, bay / l);
                    let (qx, qy) = (px - ax, py - ay);
                    let (wx, wy) = ((dx * qy - dy * qx).abs(), dx * qx + dy * qy);
                    let s = dr / l;
                    let c = (1.0 - s * s).sqrt();
                    let k = -s * wx + c * wy;
                    if k < 0.0 {
                        wx.hypot(wy) - ra
                    } else if k > c * l {
                        wx.hypot(wy - l) - rb
                    } else {
                        c * wx + s * wy - ra
                    }
                };
                // 用与 cat.wgsl 完全一致的 cone + 深度胜出规则判定某 2D 点是否真正落在可见翅膀（Foreleg=3 / Forelow=4）上
                let winner_part = |rig: &cat_core::quadruped::RigFrame, sx: f32, sy: f32| -> i32 {
                    let (mut best, mut win) = (-1e4f32, -1i32);
                    for q in &rig.prims {
                        let (ax, ay, az, ra) = (q.a[0], q.a[1], q.a[2], q.a[3]);
                        let (bx, by, bz, rb) = (q.b[0], q.b[1], q.b[2], q.b[3]);
                        if cone(sx, sy, ax, ay, bx, by, ra, rb) < 0.0 {
                            let (bax, bay) = (bx - ax, by - ay);
                            let l2 = bax * bax + bay * bay;
                            let t = if l2 > 1e-3 {
                                (((sx - ax) * bax + (sy - ay) * bay) / l2).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let (cx, cy, cz, cr) =
                                (ax + bax * t, ay + bay * t, az + (bz - az) * t, ra + (rb - ra) * t);
                            let d2 = (sx - cx).powi(2) + (sy - cy).powi(2);
                            let z = cz + (cr * cr - d2).max(0.0).sqrt();
                            if z > best {
                                best = z;
                                win = q.info[0] as i32;
                            }
                        }
                    }
                    win
                };

                for side_idx in 0..2 {
                    let fl = forelegs[side_idx];
                    let fw = forelows[side_idx];
                    let wing_pts: Vec<(u32, u32, i32)> = (0..24)
                        .filter_map(|k| {
                            let u = k as f32 / 23.0;
                            let sx = fl.a[0] + (fl.b[0] - fl.a[0]) * u;
                            let sy = fl.a[1] + (fl.b[1] - fl.a[1]) * u;
                            let wp = winner_part(&rig_sw, sx, sy);
                            if wp != 3 {
                                return None;
                            }
                            let px = (sx * 2.0).round().clamp(0.0, (w - 1) as f32) as u32;
                            let py = (h as f32 - sy * 2.0).round().clamp(0.0, (h - 1) as f32) as u32;
                            Some((px, py, wp))
                        })
                        .chain((1..=20).filter_map(|k| {
                            let u = k as f32 / 20.0;
                            let sx = fw.a[0] + (fw.b[0] - fw.a[0]) * u;
                            let sy = fw.a[1] + (fw.b[1] - fw.a[1]) * u;
                            let wp = winner_part(&rig_sw, sx, sy);
                            if wp != 4 {
                                return None;
                            }
                            let px = (sx * 2.0).round().clamp(0.0, (w - 1) as f32) as u32;
                            let py = (h as f32 - sy * 2.0).round().clamp(0.0, (h - 1) as f32) as u32;
                            Some((px, py, wp))
                        }))
                        .collect();

                    // 毛衣状态机：0=衣服阶段, 1=袖口阶段, 2=羽毛阶段；进入 1 或 2 后绝不能再出现绿色衣服
                    let mut sw_stage = 0u8;
                    let mut st_seen_feather = false;
                    for &(px, py, wp) in &wing_pts {
                        let bp = bare_img.get_pixel(px, py);
                        if bp[3] < 200 {
                            continue;
                        }
                        let sp = sw_img.get_pixel(px, py);
                        let sdiff = pixel_diff(sp, bp);
                        if is_green(sp) {
                            assert!(
                                sw_stage == 0,
                                "毛衣 {act_name} h={heading:.2} 翅{side_idx} 在离开衣服后 ({px},{py}) 再次出现绿色"
                            );
                        } else if sdiff > 14 && sp[0] as i32 > sp[2] as i32 + 12 {
                            assert!(
                                sw_stage <= 1,
                                "毛衣 {act_name} h={heading:.2} 翅{side_idx} 在进入羽毛后 ({px},{py}) 再次出现袖口色"
                            );
                            sw_stage = 1;
                        } else if sdiff <= 14 {
                            sw_stage = 2;
                        }

                        // 条纹衫：进入翅尖羽毛后绝不能再出现深蓝条纹
                        let tp = st_img.get_pixel(px, py);
                        let tdiff = pixel_diff(tp, bp);
                        if is_navy(tp) {
                            assert!(
                                !st_seen_feather,
                                "条纹衫 {act_name} h={heading:.2} 翅{side_idx} 在进入羽毛后 ({px},{py}) 再次出现深蓝飞块"
                            );
                        } else if wp == 4 && tdiff <= 12 {
                            st_seen_feather = true;
                        }
                    }

                    // 全面扫描整段可见 Forelow（翅尖）及其周边，确保 0 像素毛衣绿 / 条纹深蓝碎片
                    for k in 0..=20 {
                        let u = k as f32 / 20.0;
                        let sx = fw.a[0] + (fw.b[0] - fw.a[0]) * u;
                        let sy = fw.a[1] + (fw.b[1] - fw.a[1]) * u;
                        let sr = fw.a[3] + (fw.b[3] - fw.a[3]) * u;
                        let step_r = (sr * 0.5).max(1.0);
                        for ox in [-step_r, 0.0, step_r] {
                            for oy in [-step_r, 0.0, step_r] {
                                let (qx, qy) = (sx + ox, sy + oy);
                                if winner_part(&rig_sw, qx, qy) != 4 {
                                    continue;
                                }
                                let px = (qx * 2.0).round().clamp(0.0, (w - 1) as f32) as u32;
                                let py = (h as f32 - qy * 2.0).round().clamp(0.0, (h - 1) as f32) as u32;
                                // 避开与躯干/上臂紧挨的 1px 抗锯齿边界
                                if winner_part(&rig_sw, qx + 1.0, qy) != 4
                                    || winner_part(&rig_sw, qx - 1.0, qy) != 4
                                    || winner_part(&rig_sw, qx, qy + 1.0) != 4
                                    || winner_part(&rig_sw, qx, qy - 1.0) != 4
                                {
                                    continue;
                                }
                                let sp = sw_img.get_pixel(px, py);
                                let tp = st_img.get_pixel(px, py);
                                assert!(
                                    !is_green(sp),
                                    "毛衣 {act_name} h={heading:.2} 可见翅尖 ({px},{py}) 出现绿色碎片: {sp:?}"
                                );
                                assert!(
                                    !is_navy(tp),
                                    "条纹衫 {act_name} h={heading:.2} 可见翅尖 ({px},{py}) 出现深蓝碎片: {tp:?}"
                                );
                            }
                        }
                    }
                }

                // 毛衣正面领口下无缺口 & 背面领口无露出的米色补丁
                if matches!(act, Act::Idle | Act::Stretch) && (heading + PI / 2.0).abs() < 0.05 {
                    let cx = w / 2;
                    for x in (cx - 5)..=(cx + 5) {
                        let green_ys: Vec<u32> = (0..h).filter(|&y| is_green(sw_img.get_pixel(x, y))).collect();
                        assert!(green_ys.len() >= 20, "毛衣正面 {act_name} 中线绿色过少");
                        let (y0, y1) = (*green_ys.first().unwrap(), *green_ys.last().unwrap());
                        let hole_px = (y0..=y1).filter(|&y| !is_green(sw_img.get_pixel(x, y))).count();
                        assert_eq!(hole_px, 0, "毛衣正面 {act_name} 领口下方 x={x} 仍有 {hole_px} 像素缺口");
                    }
                }
                if matches!(act, Act::Idle | Act::Stretch) && (heading - PI / 2.0).abs() < 0.05 {
                    // 背面头颈交界区：中线 ±16px 范围内不得出现米色（#FBE6C8）领口补丁
                    let cx = w / 2;
                    let hy = (h as f32 - rig_sw.head.y * 2.0) as u32;
                    let beige_back_neck = ((cx - 16)..=(cx + 16))
                        .flat_map(|x| (hy..(hy + 65).min(h)).map(move |y| (x, y)))
                        .filter(|&(x, y)| {
                            let sp = sw_img.get_pixel(x, y);
                            let bp = bare_img.get_pixel(x, y);
                            !is_green(sp) && pixel_diff(sp, bp) > 12 && sp[0] as i32 > sp[2] as i32 + 15
                        })
                        .count();
                    assert_eq!(
                        beige_back_neck, 0,
                        "毛衣背面 {act_name} 领口仍露出 {beige_back_neck} 像素米色补丁"
                    );

                    // 条纹衫背面下臀白羽外轮廓不得出现由 best=-1e4 引起的断续蓝色杂点
                    let body = rig_sw.prims[0];
                    let hip_y = (h as f32 - body.a[1] * 2.0) as u32;
                    let stray_blue_outline = (0..w)
                        .flat_map(|x| (hip_y..h).map(move |y| (x, y)))
                        .filter(|&(x, y)| {
                            let bp = bare_img.get_pixel(x, y);
                            let tp = st_img.get_pixel(x, y);
                            bp[3] > 200
                                && bp[0] > 195
                                && bp[1] > 195
                                && bp[2] > 190
                                && tp[2] as i32 > tp[0] as i32 + 22
                                && tp[2] as i32 > tp[1] as i32 + 12
                        })
                        .count();
                    assert_eq!(
                        stray_blue_outline, 0,
                        "条纹衫背面 {act_name} 下臀轮廓仍出现 {stray_blue_outline} 个蓝色杂点"
                    );
                }
            }
        }
    }

    // 5. 围巾、领结、项圈在低头吃东西时的可见面积比例与嘴不穿模测试
    {
        let pixel_diff = |a: &image::Rgba<u8>, b: &image::Rgba<u8>| {
            (a[0] as i32 - b[0] as i32).abs()
                + (a[1] as i32 - b[1] as i32).abs()
                + (a[2] as i32 - b[2] as i32).abs()
        };
        let is_beak = |p: &image::Rgba<u8>| {
            p[3] > 200 && p[0] > 185 && p[1] > 95 && p[2] < 115 && (p[0] as i32 - p[2] as i32) > 95
        };
        // 明确写进测试的最低可见面积比例（相对待机同朝向）：围巾 >= 60%，领结 >= 55%，项圈 >= 55%
        for (item, min_ratio) in [("scarf", 0.60f32), ("bow", 0.55), ("collar", 0.55)] {
            let mut o = Outfit::default();
            o.set(Slot::Neck, Some(Worn::new(item)));
            for &heading in &[-0.85f32, 0.0] {
                let s_idle = State::still(Act::Idle, 0.5, heading, 1.6);
                let s_eat = State::still(Act::Eat, 0.45, heading, 1.6);
                let (bare_idle, _) = render_duck(&bare, &s_idle, 2.0);
                let (worn_idle, _) = render_duck(&o, &s_idle, 2.0);
                let (bare_eat, bare_eat_rig) = render_duck(&bare, &s_eat, 2.0);
                let (worn_eat, _) = render_duck(&o, &s_eat, 2.0);

                let count_visible = |b: &image::RgbaImage, w_img: &image::RgbaImage| {
                    b.enumerate_pixels()
                        .filter(|&(x, y, bp)| {
                            let wp = w_img.get_pixel(x, y);
                            wp[3] > 180 && pixel_diff(bp, wp) > 45
                        })
                        .count()
                };
                let idle_px = count_visible(&bare_idle, &worn_idle);
                let eat_px = count_visible(&bare_eat, &worn_eat);
                let ratio = eat_px as f32 / idle_px.max(1) as f32;
                eprintln!(
                    "neck_eat[{item} h={heading:.2}]: idle_px={idle_px} eat_px={eat_px} ratio={ratio:.2} (min={min_ratio:.2})"
                );
                assert!(idle_px >= 120, "{item} 待机可见面积过小: {idle_px}");
                assert!(
                    ratio >= min_ratio,
                    "{item} 朝向 {heading:.2} 吃东西时可见面积比例 {ratio:.2} 低于下限 {min_ratio:.2}（eat={eat_px}, idle={idle_px}）"
                );

                // 按裸身鸭嘴图元（Part::Trim = 11）计算精确嘴部区域（避免把橙色脚蹼算进嘴部），验证嘴不被颈饰穿透遮挡
                let (w, h) = bare_eat.dimensions();
                let mut bx0 = w;
                let mut by0 = h;
                let mut bx1 = 0u32;
                let mut by1 = 0u32;
                for p in bare_eat_rig.prims.iter().filter(|p| p.info[0] == 11.0) {
                    for pt in [(p.a[0], p.a[1], p.a[3]), (p.b[0], p.b[1], p.b[3])] {
                        let px = pt.0 * 2.0;
                        let py = h as f32 - pt.1 * 2.0;
                        let r = pt.2 * 2.0 + 1.0;
                        bx0 = bx0.min((px - r).max(0.0) as u32);
                        by0 = by0.min((py - r).max(0.0) as u32);
                        bx1 = bx1.max((px + r).min((w - 1) as f32) as u32);
                        by1 = by1.max((py + r).min((h - 1) as f32) as u32);
                    }
                }
                let bare_beak = (by0..=by1)
                    .flat_map(|y| (bx0..=bx1).map(move |x| (x, y)))
                    .filter(|&(x, y)| is_beak(bare_eat.get_pixel(x, y)))
                    .count();
                let worn_beak = (by0..=by1)
                    .flat_map(|y| (bx0..=bx1).map(move |x| (x, y)))
                    .filter(|&(x, y)| is_beak(worn_eat.get_pixel(x, y)))
                    .count();
                assert!(bare_beak >= 60, "{item} 朝向 {heading:.2} 裸嘴像素异常少: {bare_beak}");
                assert!(
                    worn_beak * 100 >= bare_beak * 90,
                    "{item} 朝向 {heading:.2} 吃东西时嘴被颈饰遮挡穿透（裸嘴 {bare_beak} px vs 穿戴 {worn_beak} px）"
                );
            }
        }
    }

    // 背斜侧 1.2 不应出现紧贴头轮廓边缘的黑色眼睛残线
    {
        let s12 = State::still(Act::Idle, 0.5, 1.2, 1.6);
        let (img12, rig12) = render_duck(&bare, &s12, 2.0);
        let (_, h) = img12.dimensions();
        let hy = h as f32 - rig12.head.y * 2.0;
        let rim_dark = img12
            .enumerate_pixels()
            .filter(|&(_x, y, p)| (y as f32) < hy + 30.0 && p[3] > 200 && p[0] < 110 && p[1] < 110 && p[2] < 110)
            .count();
        assert_eq!(rim_dark, 0, "背斜侧 1.2 头边缘仍残留 {rim_dark} 个黑色眼睛残线像素");
    }

    // 爱心眼镜在正面与斜侧面应完全盖住黑眼珠（不露黑眼）
    let mut heart = Outfit::default();
    heart.set(Slot::Eyes, Some(Worn::new("heart-glasses")));
    for (vname, heading) in [("front", -PI / 2.0), ("3/4-R", -0.85), ("3/4-L", -2.29)] {
        let s = State::still(Act::Idle, 0.5, heading, 1.6);
        let (img, rig) = render_duck(&heart, &s, 2.0);
        let (_, h) = img.dimensions();
        let hy = h as f32 - rig.head.y * 2.0;
        let exposed_dark = img
            .enumerate_pixels()
            .filter(|&(_x, y, p)| (y as f32) < hy + 36.0 && p[3] > 220 && p[0] < 75 && p[1] < 75 && p[2] < 75)
            .count();
        assert_eq!(
            exposed_dark, 0,
            "爱心眼镜在 {vname} 视角仍有 {exposed_dark} 个黑眼珠像素露出"
        );
    }
}

/// 回归测试 1：困困鸭（B 版）嘴部正面保持圆厚圆角长方形（无顶凹口、无心形收窄），
/// 斜侧/侧面/走/跑/坐/张嘴均单一连通且轮廓光滑凸弧（无锯齿、无三处小鼓包）。
#[test]
fn sleepy_duck_bill_shape_and_smoothness_across_motions() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let sleepy = builtins().into_iter().find(|c| c.id == "sleepy-duck").unwrap();
    let wdb = Wardrobe::builtin();
    let bare = Outfit::default();

    let bill_mask = |img: &RgbaImage, st: &State, scale: f32| -> (Vec<bool>, u32, u32) {
        let (iw, ih) = img.dimensions();
        let mut p = cat_core::Puppet::new(&sleepy);
        p.snap(st);
        let Drawing::Rig(rig) = p.draw(st) else { panic!() };
        let (mut bx0, mut bx1, mut by0, mut by1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for pr in &rig.prims {
            if (pr.info[0] - 11.0).abs() < 0.1 || (pr.info[0] - 10.0).abs() < 0.1 {
                for pt in [pr.a, pr.b] {
                    let r = pt[3] + 2.0;
                    bx0 = bx0.min((pt[0] - r) * scale);
                    bx1 = bx1.max((pt[0] + r) * scale);
                    by0 = by0.min((220.0 - (pt[1] + r)) * scale);
                    by1 = by1.max((220.0 - (pt[1] - r)) * scale);
                }
            }
        }
        let x_lo = (bx0.floor() as i32).clamp(0, iw as i32) as u32;
        let x_hi = (bx1.ceil() as i32).clamp(0, iw as i32) as u32;
        let y_lo = (by0.floor() as i32).clamp(0, ih as i32) as u32;
        let y_hi = (by1.ceil() as i32).clamp(0, ih as i32) as u32;
        let mut mask = vec![false; (iw * y_hi) as usize];
        for y in y_lo..y_hi {
            for x in x_lo..x_hi {
                let px = img.get_pixel(x, y);
                if px[3] > 220 && px[0] > 160 && px[1] > 50 && px[1] < 165 && px[2] < 85 && px[0] > px[1].saturating_add(50) {
                    mask[(y * iw + x) as usize] = true;
                }
            }
        }
        (mask, iw, y_hi)
    };

    let check_single_component = |label: &str, mask: &[bool], iw: u32, ih: u32| -> (u32, u32, u32, u32) {
        let mut vis = vec![false; mask.len()];
        let mut comps = Vec::new();
        let (mut x0, mut x1, mut y0, mut y1) = (iw, 0u32, ih, 0u32);
        for s in 0..mask.len() {
            if !mask[s] || vis[s] {
                continue;
            }
            let mut st = vec![s];
            vis[s] = true;
            let mut cnt = 0usize;
            while let Some(i) = st.pop() {
                cnt += 1;
                let x = i as u32 % iw;
                let y = i as u32 / iw;
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
                for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx >= 0 && ny >= 0 && (nx as u32) < iw && (ny as u32) < ih {
                        let ni = (ny as u32 * iw + nx as u32) as usize;
                        if mask[ni] && !vis[ni] {
                            vis[ni] = true;
                            st.push(ni);
                        }
                    }
                }
            }
            comps.push(cnt);
        }
        comps.sort_unstable_by(|a, b| b.cmp(a));
        assert!(!comps.is_empty() && comps[0] > 180, "{label} 嘴部未渲染：{comps:?}");
        let stray: usize = comps.iter().skip(1).sum();
        assert!(stray <= 2, "{label} 嘴部出现零碎橙点：{comps:?}");
        (x0, x1, y0, y1)
    };

    // 正面（站立/坐姿/走路/跑步）：圆角长方形（顶边平直无凹口、下边饱满不收成心形）
    for (label, act, ph) in [
        ("front-idle", Act::Idle, 0.0f32),
        ("front-sit", Act::Sit, 0.0),
        ("front-walk", Act::Walk, 0.25),
        ("front-run", Act::Run, 0.35),
    ] {
        let mut st = State::still(act, 0.5, -PI / 2.0, 1.6);
        st.phase = ph;
        let img = gpu.dressed(&sleepy, &bare, wdb, &st, 2.5).unwrap().0;
        let (mask, iw, ih) = bill_mask(&img, &st, 2.5);
        let (x0, x1, y0, y1) = check_single_component(label, &mask, iw, ih);
        let bw = (x1 - x0 + 1) as f32;
        let bh = (y1 - y0 + 1) as f32;
        let aspect = bw / bh;
        assert!(
            (1.40..=1.82).contains(&aspect),
            "{label} 嘴部宽高比偏离圆角长方形：{bw:.0}x{bh:.0} ({aspect:.2})"
        );
        // 顶边中段（25%..75% 宽度）高度差 <= 2px，杜绝心形顶凹口
        let mid_l = x0 + (bw * 0.25) as u32;
        let mid_r = x1 - (bw * 0.25) as u32;
        let mut top_min = ih;
        let mut top_max = 0u32;
        for x in mid_l..=mid_r {
            if let Some(ty) = (y0..=y1).find(|&y| mask[(y * iw + x) as usize]) {
                top_min = top_min.min(ty);
                top_max = top_max.max(ty);
            }
        }
        assert!(
            top_max.saturating_sub(top_min) <= 2,
            "{label} 嘴部顶边中段出现凹口：top_y ∈ [{top_min}, {top_max}]"
        );
        // 距底 25% 处宽度 >= 最大宽度的 85%，杜绝下窄心形
        let bot_y = y1 - (bh * 0.25) as u32;
        let row_xs: Vec<u32> = (x0..=x1).filter(|&x| mask[(bot_y * iw + x) as usize]).collect();
        let bot_w = (*row_xs.last().unwrap() - *row_xs.first().unwrap() + 1) as f32;
        assert!(
            bot_w >= bw * 0.85,
            "{label} 嘴部下方收窄过尖像心形：bot_w={bot_w:.0} vs bw={bw:.0}"
        );
    }

    // 2. 五朝向（-1.57, -1.2, -0.8, -0.3, 0.3）× 站/走/跑/坐/吃/张嘴：
    //    在 4.0× 直接渲染上同时检验水平扫描、垂直顶/底轮廓单峰凸性与局部二阶曲率（能直接抓到斜侧尖角、靠脸台阶与侧面波浪）
    for (alabel, act, t, ph) in [
        ("idle", Act::Idle, 0.6f32, 0.0f32),
        ("walk", Act::Walk, 0.3, 0.25),
        ("run", Act::Run, 0.3, 0.35),
        ("sit", Act::Sit, 0.5, 0.0),
        ("eat", Act::Eat, 0.45, 0.0),
        ("meow", Act::Meow, 0.45, 0.0),
    ] {
        for heading in [-1.57f32, -1.2, -0.8, -0.3, 0.3] {
            let label = format!("{alabel}@h={heading:.2}");
            let mut st = State::still(act, t, heading, 1.6);
            st.phase = ph;
            let img = gpu.dressed(&sleepy, &bare, wdb, &st, 4.0).unwrap().0;
        let (mask, iw, ih) = bill_mask(&img, &st, 4.0);
        if act == Act::Eat {
            // 进食低头时橙色鸭蹼紧贴嘴部外侧，仅校验主嘴块完整存在，其余姿态严格校验单连通无零碎橙点
            assert!(mask.iter().filter(|&&b| b).count() > 200, "{label} 嘴部未渲染");
            continue;
        }
        let (x0, x1, y0, y1) = check_single_component(&label, &mask, iw, ih);

        if act == Act::Meow {
            continue;
        }

            // (a) 水平扫描（排除最顶/最底 4px 脸颊圆弧交界）：每行单一连续区间，左右轮廓无多次凹凸震荡
            let mut lefts = Vec::new();
            let mut rights = Vec::new();
            for y in (y0 + 4)..=(y1.saturating_sub(5)) {
                let mut runs = 0usize;
                let mut in_run = false;
                let (mut rl, mut rr) = (iw, 0u32);
                for x in x0..=x1 {
                    let on = mask[(y * iw + x) as usize];
                    if on {
                        rl = rl.min(x);
                        rr = rr.max(x);
                    }
                    if on && !in_run {
                        runs += 1;
                        in_run = true;
                    } else if !on {
                        in_run = false;
                    }
                }
                if runs > 0 {
                    assert_eq!(runs, 1, "{label} y={y} 嘴部水平扫描出现断裂/凹口");
                    lefts.push(rl as i32);
                    rights.push(rr as i32);
                }
            }

            // (b) 垂直扫描（列方向顶边 top_y(x) 与底边 bot_y(x)）：
            //     严格检验无顶凹口/底凹口（每列单一连续区间）、无侧面波浪（反转次数 <= 1）且无斜侧尖角/靠脸台阶（二阶差分受限）
            let mut tops = Vec::new();
            let mut bots = Vec::new();
            for x in (x0 + 4)..=(x1.saturating_sub(4)) {
                let mut runs = 0usize;
                let mut in_run = false;
                let (mut yt, mut yb) = (ih, 0u32);
                for y in y0..=y1 {
                    let on = mask[(y * iw + x) as usize];
                    if on {
                        yt = yt.min(y);
                        yb = yb.max(y);
                    }
                    if on && !in_run {
                        runs += 1;
                        in_run = true;
                    } else if !on {
                        in_run = false;
                    }
                }
                if runs > 0 {
                    assert_eq!(runs, 1, "{label} x={x} 嘴部垂直扫描出现凹口/分叉");
                    tops.push(yt as i32);
                    bots.push(yb as i32);
                }
            }

            let count_reversals = |vals: &[i32]| -> usize {
                let mut dir = 0i32;
                let mut rev = 0usize;
                let mut prev = vals[0];
                for &v in vals.iter().skip(1) {
                    let d = v - prev;
                    if d.abs() >= 2 {
                        let s = d.signum();
                        if dir != 0 && s != dir {
                            rev += 1;
                        }
                        dir = s;
                        prev = v;
                    }
                }
                rev
            };
            assert!(
                count_reversals(&lefts) <= 1 && count_reversals(&rights) <= 1,
                "{label} 嘴部左右外轮廓出现多处鼓包/台阶：left={lefts:?} right={rights:?}"
            );
            assert!(
                count_reversals(&tops) <= 1 && count_reversals(&bots) <= 1,
                "{label} 嘴部上下外轮廓出现波浪/折角/凹口：tops={tops:?} bots={bots:?}"
            );

            // 顶边与底边局部二阶差分检验（步长 k=5px，避开最靠脸颊交界圆弧 6px）：
            // 若顶/底边中段存在尖角、折角或小台阶，局部斜率突变会产生 >= 6px 的二阶尖峰
            let k = 5usize;
            if tops.len() > 2 * k + 12 {
                let max_kink = |vals: &[i32]| -> i32 {
                    ((k + 6)..(vals.len() - k - 6))
                        .map(|i| (vals[i + k] - 2 * vals[i] + vals[i - k]).abs())
                        .max()
                        .unwrap_or(0)
                };
                let tk = max_kink(&tops);
                let bk = max_kink(&bots);
                assert!(
                    tk <= 5 && bk <= 5,
                    "{label} 嘴部顶/底轮廓出现尖角或台阶：top_kink={tk} bot_kink={bk} tops={tops:?}"
                );
            }
        }
    }
}
