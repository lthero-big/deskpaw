//! 真正画出来检查（换装、套装、毛色与通用身体部件）。需要显卡或软件渲染器（Linux 上是 `mesa-vulkan-drivers`）。

use cat_core::{builtins, math::*, Act, Character, Drawing, Look, Outfit, Slot, State, Toy, Wardrobe, Worn};
use cat_render::Offscreen;
use image::RgbaImage;

mod common;
use common::{full_outfits, one_at_a_time, pieces};

#[test]
fn dressed_animals_are_whole_and_inside_the_canvas() {
    let mut lock = one_at_a_time();
    let (outfits, all) = (full_outfits(), builtins());
    let check_frame = |gpu: &Offscreen, c: &Character, outfit: &Outfit, act: Act, t: f32, heading: f32| {
        let what = format!("{} {act:?} {t} {heading} {outfit:?}", c.id);
        let s = State::still(act, t, heading, 1.6);
        let (i, _) = gpu.dressed(c, outfit, Wardrobe::builtin(), &s, 1.0).unwrap();
        let (w, h) = i.dimensions();
        let edge = |x, y| x == 0 || y == 0 || x == w - 1 || y == h - 1;
        let cut = i.enumerate_pixels().any(|(x, y, p)| edge(x, y) && p[3] >= 128);
        assert!(!cut, "{what}：被画布切掉");
        assert_eq!(pieces(&i), 1, "{what}：有东西脱落");
    };
    let gpu = lock.fast();
    // 七种代表体型（含两足柯尔鸭）全 4 套 × 全 22 动作
    for id in ["marmalade", "fox", "bunny", "bear", "puppy", "hamster", "duck"] {
        let c = all.iter().find(|c| c.id == id).unwrap();
        for outfit in &outfits {
            for act in Act::ALL {
                for (t, heading) in [(0.1, -2.3), (0.6, -0.85), (1.4, PI / 2.0)] {
                    check_frame(gpu, c, outfit, act, t, heading);
                }
            }
        }
    }
    // 8 只新狗：每只穿满 1 套轮换服装跑全 22 动作，其余 3 套跑关键大跨度动作
    for (idx, id) in
        ["shiba", "corgi", "golden", "husky", "border-collie", "samoyed", "frenchie", "poodle"].into_iter().enumerate()
    {
        let c = all.iter().find(|c| c.id == id).unwrap();
        let primary = idx % outfits.len();
        for act in Act::ALL {
            for (t, heading) in [(0.1, -2.3), (0.6, -0.85), (1.4, PI / 2.0)] {
                check_frame(gpu, c, &outfits[primary], act, t, heading);
            }
        }
        for (oi, outfit) in outfits.iter().enumerate() {
            if oi == primary {
                continue;
            }
            for (act, t, heading) in
                [(Act::Idle, 0.6, -0.85), (Act::Run, 0.1, -2.3), (Act::Sit, 0.6, PI / 2.0), (Act::Fall, 1.4, PI / 2.0)]
            {
                check_frame(gpu, c, outfit, act, t, heading);
            }
        }
    }
}

/// 真正画出来：六个部位各用一种颜色，每种都看得到；改一个部位只影响它自己的像素。
#[test]
fn colours_do_not_leak_between_slots() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let cat = &builtins()[0];
    let s = State::still(Act::Walk, 0.3, -2.3, 1.6);
    let picture = |paint: Option<Slot>| {
        let mut o = Outfit::default();
        for (slot, item) in
            Slot::ALL.into_iter().zip(["cap", "sunglasses", "headphones", "scarf", "sweater", "cape", "sneakers"])
        {
            let c = if paint == Some(slot) { [1.0, 0.0, 1.0] } else { [0.5; 3] };
            o.set(slot, Some(Worn { item: item.into(), colors: vec![c, c] }));
        }
        gpu.dressed(cat, &o, Wardrobe::builtin(), &s, 1.0).unwrap().0
    };
    let gray = picture(None);
    let mut owner = vec![None; (gray.width() * gray.height()) as usize];
    for slot in Slot::ALL {
        let mut count = 0;
        for (i, (a, b)) in gray.pixels().zip(picture(Some(slot)).pixels()).enumerate() {
            // 完全变成品红的像素归这个部位；交界处的抗锯齿像素不算
            if a != b && b[1] < 8 && b[0] > 150 {
                assert_eq!(owner[i].replace(slot), None, "同一个像素被两个部位染色");
                count += 1;
            }
        }
        assert!(count > 25, "{slot:?} 只有 {count} 个像素");
    }
}

/// 可用 BAT_PREVIEW 指定验收图路径，每行依次是收爪、左爪、右爪。
#[test]
fn bat_cursor_fits_canvas_with_shoes() {
    use cat_core::{Puppet, ORIGIN};
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let all = builtins();
    let mut sheet = RgbaImage::from_pixel(1200, all.len().div_ceil(2) as u32 * 170, image::Rgba([244, 244, 242, 255]));
    for (row, c) in all.iter().enumerate() {
        let skin = gpu.load(c).unwrap();
        let mut puppet = Puppet::new(c);
        if !matches!(c.look, Look::Picture(_)) {
            let mut outfit = Outfit::default();
            outfit.set(Slot::Feet, Some(Worn::new("sneakers")));
            assert!(puppet.wear(&outfit, Wardrobe::builtin()).is_empty());
        }
        let mut state = State::still(Act::Sit, 1., -0.8, 1.1);
        let mut dot = project_ground(cos(state.heading) * c.anchor.reach, sin(state.heading) * c.anchor.reach);
        dot.y -= 1.;
        for col in 0..3 {
            state.bat = Some((dot, col == 1, if col == 0 { 0. } else { 1. }));
            puppet.snap(&state);
            let mut frame = gpu.image(&puppet.draw(&state), &skin, 1.).unwrap();
            for (x, y, p) in frame.enumerate_pixels_mut() {
                if x == 0 || y == 0 || x == 239 || y == 219 {
                    assert!(p[3] < 128, "{}", c.id);
                }
                if (x as f32 - ORIGIN.0 - dot.x).hypot(220. - y as f32 - ORIGIN.1 - dot.y) < 3. {
                    *p = image::Rgba([232, 64, 78, 255]);
                }
            }
            let tile = image::imageops::crop_imm(&frame, 20, 30, 200, 170).to_image();
            image::imageops::overlay(&mut sheet, &tile, (row % 2 * 600 + col * 200) as i64, (row / 2 * 170) as i64);
        }
    }
    if let Some(path) = std::env::var_os("BAT_PREVIEW") {
        sheet.save(path).unwrap();
    }
}

#[test]
fn batch2_sets_and_garments_stay_whole_and_in_bounds() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let all = builtins();
    let wdb = Wardrobe::builtin();
    let check = |c: &Character, o: &Outfit, s: &State, label: &str| {
        let (img, problems) = gpu.dressed(c, o, wdb, s, 1.0).unwrap();
        assert!(problems.is_empty(), "{label}: {problems:?}");
        let (w, h) = img.dimensions();
        for (x, y, p) in img.enumerate_pixels() {
            if (x == 0 || y == 0 || x + 1 == w || y + 1 == h) && p[3] >= 128 {
                panic!("{label} 超出画布 ({x},{y})");
            }
        }
        assert_eq!(pieces(&img), 1, "{label} 身体或服装断开");
    };

    let poses = [
        ("idle_front", State::still(Act::Idle, 0.6, -PI / 2.0, 1.6)),
        ("walk", State::still(Act::Walk, 0.3, -0.4, 1.6)),
        ("run", State::still(Act::Run, 0.2, -2.3, 1.6)),
        ("sit", State::still(Act::Sit, 0.8, -0.95, 1.6)),
        ("sleep", State::still(Act::Sleep, 1.5, -0.8, 1.6)),
        ("pounce", State::still(Act::Pounce, 0.25, -0.5, 1.6)),
        ("stretch", State::still(Act::Stretch, 0.6, -0.3, 1.6)),
        ("eat", State::still(Act::Eat, 0.55, -0.8, 1.6)),
        ("fall", State::still(Act::Fall, 1.4, PI / 2.0, 1.6)),
        ("roll", State::still(Act::Roll, 1.05, -2.3, 1.6)),
        ("yarn", State::still_play(Toy::Yarn, 0.55, -0.8)),
        ("spin", {
            let spin_mv = cat_core::MoveLibrary::builtin().get("spin").unwrap().clone();
            State::still_idle_move(spin_mv.clone(), spin_mv.duration() * 0.45, -PI / 2.0)
        }),
    ];

    // 全部 6 套主题套装在猫、兔、柯基、法斗、萨摩耶、泰迪、金毛与柯尔鸭上覆盖走跑坐趴睡转圈扑伸懒腰喂食追球
    for id in ["marmalade", "bunny", "corgi", "frenchie", "samoyed", "poodle", "golden", "duck"] {
        let c = all.iter().find(|c| c.id == id).unwrap();
        for set in cat_core::builtin_sets() {
            for (pname, state) in &poses {
                check(c, &set.outfit, state, &format!("{id} set:{} {pname}", set.id));
            }
        }
    }

    // 全部第二批单品（含 5 款动物头套、大披风、耳包、少女头巾、贝雷帽等）在代表体型与柯尔鸭上覆盖关键动作
    let batch2_ids = [
        "beret",
        "pearl-turban",
        "maid-headband",
        "bear-hood",
        "bunny-hood",
        "shark-hood",
        "dino-hood",
        "frog-hood",
        "wizard-hat",
        "pirate-hat",
        "musketeer-hat",
        "knight-helm",
        "merchant-cap",
        "eyepatch",
        "earmuffs",
        "maid-collar",
        "maid-dress",
        "pirate-coat",
        "musketeer-tabard",
        "knight-armor",
        "merchant-vest",
        "grand-cloak",
        "wizard-cloak",
        "maid-apron",
        "merchant-pack",
        "maid-shoes",
    ];
    for id in batch2_ids {
        let g = wdb.get(id).unwrap();
        let mut o = Outfit::default();
        o.wear_slot(g.slot, Some(Worn::new(&g.id)), wdb);
        for pid in ["marmalade", "bunny", "corgi", "frenchie", "samoyed", "poodle", "duck"] {
            let c = all.iter().find(|c| c.id == pid).unwrap();
            for (pname, state) in [
                ("front", &poses[0].1),
                ("run", &poses[2].1),
                ("sit", &poses[3].1),
                ("sleep", &poses[4].1),
                ("fall", &poses[8].1),
            ] {
                check(c, &o, state, &format!("{pid} item:{id} {pname}"));
            }
        }
    }
}

/// 改毛色验证：未改过及恢复默认逐像素一致；极端深浅毛色下眼睛、闭眼线、张嘴和微笑嘴角仍看得清；
/// 设置 COAT_PREVIEW=<dir> 可输出猫、狗、仓鼠改前改后对比图与深浅毛色对比度检查图。
#[test]
fn coat_customization_pixel_identity_and_extreme_contrast() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let all = builtins();
    let by_id = |id: &str| all.iter().find(|c| c.id == id).unwrap();

    let render_coat = |c: &Character, coat: &[(&str, [f32; 3])], state: &State, scale: f32| {
        let mut puppet = cat_core::Puppet::new(c);
        puppet.set_coat(coat.iter().copied());
        puppet.snap(state);
        let skin = gpu.load(c).unwrap();
        gpu.image(&puppet.draw(state), &skin, scale).unwrap()
    };

    // 1. 未改过毛色以及改后再恢复默认，与直接 still 渲染逐像素完全一致（含两足柯尔鸭）
    let idle = State::still(Act::Idle, 0.6, -0.85, 1.6);
    for id in ["marmalade", "shiba", "hamster", "midnight", "duck"] {
        let c = by_id(id);
        let skin = gpu.load(c).unwrap();
        let baseline = gpu.still(c, &skin, &idle, 1.0).unwrap();
        let untouched = render_coat(c, &[], &idle, 1.0);
        assert!(baseline == untouched, "{id} 未改毛色必须与原画面逐像素一致");

        let mut puppet = cat_core::Puppet::new(c);
        puppet.set_coat([("fur", [0.2, 0.4, 0.9]), ("bill", [0.9, 0.2, 0.3])]);
        puppet.set_coat(std::iter::empty());
        puppet.snap(&idle);
        let restored = gpu.image(&puppet.draw(&idle), &skin, 1.0).unwrap();
        assert!(baseline == restored, "{id} 恢复默认后必须与原画面逐像素一致");
    }

    // 2. 极端纯黑与纯白毛色下，面部区域像素与纯底毛色之间有足够多的高对比度五官像素（睁眼/闭眼/开心/晕倒/张嘴）
    let hex_rgb = |h: u32| [((h >> 16) & 255) as f32 / 255., ((h >> 8) & 255) as f32 / 255., (h & 255) as f32 / 255.];
    for (id, coat_hex) in [
        ("marmalade", 0x050505u32),
        ("marmalade", 0xffffffu32),
        ("shiba", 0x050505u32),
        ("shiba", 0xffffffu32),
        ("hamster", 0x050505u32),
        ("hamster", 0xffffffu32),
        ("duck", 0x050505u32),
        ("duck", 0xffffffu32),
        ("sleepy-duck", 0x050505u32),
        ("sleepy-duck", 0xffffffu32),
    ] {
        let c = by_id(id);
        let bg = hex_rgb(coat_hex);
        let overrides = [("fur", bg), ("fur2", bg), ("inner", bg)];
        let is_duck = matches!(id, "duck" | "sleepy-duck");
        for (act_name, act, t) in [
            ("open", Act::Idle, 0.6),
            ("closed", if is_duck { Act::Stretch } else { Act::Sleep }, if is_duck { 0.65 } else { 1.4 }),
            ("happy", Act::Purr, 0.5),
            ("dizzy", Act::Fall, 1.2),
            ("meow", Act::Meow, 0.45),
        ] {
            let st = State::still(act, t, -PI / 2.0, 1.6);
            let img = render_coat(c, &overrides, &st, 1.0);
            let fur_px = [
                (bg[0] * 255.).round() as i32,
                (bg[1] * 255.).round() as i32,
                (bg[2] * 255.).round() as i32,
            ];
            let mut puppet = cat_core::Puppet::new(c);
            puppet.set_coat(overrides.iter().copied());
            puppet.snap(&st);
            let Drawing::Rig(rig) = puppet.draw(&st) else { panic!() };
            let cx = rig.head.x.round() as i32;
            let cy = (220.0 - rig.head.y).round() as i32;
            let r = (rig.uniforms.head_c[3] * 0.78).round() as i32;
            let mut contrast_px = 0usize;
            for y in (cy - r).max(0)..(cy + r).min(img.height() as i32) {
                for x in (cx - r).max(0)..(cx + r).min(img.width() as i32) {
                    if (x - cx).pow(2) + (y - cy).pow(2) > r * r {
                        continue;
                    }
                    let p = img.get_pixel(x as u32, y as u32);
                    if p[3] < 240 {
                        continue;
                    }
                    let diff = (p[0] as i32 - fur_px[0]).abs()
                        + (p[1] as i32 - fur_px[1]).abs()
                        + (p[2] as i32 - fur_px[2]).abs();
                    if diff > 140 {
                        contrast_px += 1;
                    }
                }
            }
            assert!(
                contrast_px >= 25,
                "{id} 毛色 #{coat_hex:06X} {act_name} 面部高对比像素过少：{contrast_px}"
            );
        }
    }

    // 3. 可选导出高清真实对比图（猫、狗、仓鼠改前改后 + 极深/极浅毛色面部对比度）
    if let Some(dir) = std::env::var_os("COAT_PREVIEW") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bg_tile = |w: u32, h: u32| RgbaImage::from_pixel(w, h, image::Rgba([250, 245, 238, 255]));
        let scale = 2.0f32;
        let cell_w = (240. * scale) as u32;
        let cell_h = (220. * scale) as u32;

        // 改前改后对比：猫（橘猫->蓝灰美短）、狗（柴犬->黑柴、柯基->奶油柯基）、仓鼠（仓鼠->银狐奶茶）
        let pairs: [(&str, &str, Vec<(&str, u32)>); 4] = [
            ("cat-marmalade", "marmalade", vec![("fur", 0x8F99A6), ("fur2", 0x3F444F), ("inner", 0xF2B3B8)]),
            ("dog-shiba", "shiba", vec![("fur", 0x262930), ("fur2", 0xF2DFC4), ("inner", 0xD9A396)]),
            ("dog-corgi", "corgi", vec![("fur", 0xD9B48C), ("fur2", 0xFBF8F2), ("inner", 0xF6B8BE)]),
            ("hamster", "hamster", vec![("fur", 0xC8B8A8), ("fur2", 0xFBF8F2), ("socks", 0xF6B8BE), ("inner", 0xED808C)]),
        ];
        let mut overview = bg_tile(cell_w * 2, cell_h * pairs.len() as u32);
        let front_pose = State::still(Act::Idle, 0.6, -0.95, 1.6);
        for (row, (tag, id, overrides_hex)) in pairs.iter().enumerate() {
            let c = by_id(id);
            let before = render_coat(c, &[], &front_pose, scale);
            let overrides: Vec<(&str, [f32; 3])> = overrides_hex.iter().map(|&(k, h)| (k, hex_rgb(h))).collect();
            let after = render_coat(c, &overrides, &front_pose, scale);

            let mut pair_img = bg_tile(cell_w * 2, cell_h);
            image::imageops::overlay(&mut pair_img, &before, 0, 0);
            image::imageops::overlay(&mut pair_img, &after, cell_w as i64, 0);
            pair_img.save(dir.join(format!("compare-{tag}.png"))).unwrap();

            image::imageops::overlay(&mut overview, &before, 0, (row as u32 * cell_h) as i64);
            image::imageops::overlay(&mut overview, &after, cell_w as i64, (row as u32 * cell_h) as i64);
        }
        overview.save(dir.join("compare-all.png")).unwrap();

        // 极黑与极白毛色下：睁眼、闭眼、开心、张嘴 4x4 检查图（猫/狗/仓鼠）
        let cases: [(&str, u32); 4] = [
            ("shiba", 0x08080A),
            ("shiba", 0xFFFFFF),
            ("hamster", 0x08080A),
            ("marmalade", 0xFFFFFF),
        ];
        let poses = [
            State::still(Act::Idle, 0.6, -PI / 2.0, 1.6),
            State::still(Act::Sleep, 1.4, -PI / 2.0, 1.6),
            State::still(Act::Purr, 0.5, -PI / 2.0, 1.6),
            State::still(Act::Meow, 0.45, -PI / 2.0, 1.6),
        ];
        let mut contrast_sheet = bg_tile(cell_w * 4, cell_h * cases.len() as u32);
        for (row, &(id, col_hex)) in cases.iter().enumerate() {
            let c = by_id(id);
            let col = hex_rgb(col_hex);
            let ov = [("fur", col), ("fur2", col)];
            for (col_i, st) in poses.iter().enumerate() {
                let tile = render_coat(c, &ov, st, scale);
                image::imageops::overlay(
                    &mut contrast_sheet,
                    &tile,
                    (col_i as u32 * cell_w) as i64,
                    (row as u32 * cell_h) as i64,
                );
            }
        }
        contrast_sheet.save(dir.join("extreme-contrast.png")).unwrap();
    }
}

/// 角色改毛色后，新服装（头套、大披风、女仆裙、围裙、骑士板甲、贝雷帽）自身颜色不跟着变化，
/// 仅露出的毛发部分随之变化。
#[test]
fn custom_coat_color_does_not_tint_batch2_garments() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let cat = builtins().into_iter().find(|c| c.id == "marmalade").unwrap();
    let skin = gpu.load(&cat).unwrap();
    let wdb = Wardrobe::builtin();
    let st = State::still(Act::Idle, 0.6, -0.55, 1.6);
    let render_with = |o: &Outfit, coat: &[(&str, [f32; 3])]| {
        let mut p = cat_core::Puppet::new(&cat);
        p.set_coat(coat.iter().copied());
        assert!(p.wear(o, wdb).is_empty());
        p.snap(&st);
        gpu.image(&p.draw(&st), &skin, 1.5).unwrap()
    };
    let cyan = [("fur", [0.05, 0.85, 0.95]), ("fur2", [0.02, 0.55, 0.75])];
    let mut outfit = Outfit::default();
    outfit.set(Slot::Head, Some(Worn::new("bear-hood")));
    outfit.set(Slot::Body, Some(Worn::new("maid-dress")));
    outfit.set(Slot::Back, Some(Worn::new("grand-cloak")));
    let base = render_with(&outfit, &[]);
    let tinted = render_with(&outfit, &cyan);
    // 深红大披风像素（高红低蓝）与深棕头套像素在改毛色前后应完全一致；而脸部露出的毛发应明显变青。
    let (mut cloak_same, mut cloak_total, mut fur_changed) = (0usize, 0usize, 0usize);
    for (a, b) in base.pixels().zip(tinted.pixels()) {
        if a[3] < 240 || b[3] < 240 {
            continue;
        }
        // 大披风深红（R>110, G<45, B<45）
        if a[0] > 110 && a[1] < 45 && a[2] < 45 {
            cloak_total += 1;
            if a == b {
                cloak_same += 1;
            }
        }
        // 橘毛变青（原 R>200, B<70 -> 现 B>160）
        if a[0] > 200 && a[2] < 70 && b[2] > 160 {
            fur_changed += 1;
        }
    }
    assert!(cloak_total > 200, "未采样到大披风像素：{cloak_total}");
    assert!(
        cloak_same * 100 >= cloak_total * 99,
        "改毛色后新服装自身颜色发生变化：{cloak_same}/{cloak_total}"
    );
    assert!(fur_changed > 200, "改毛色后露出的毛发未变化：{fur_changed}");
}

#[test]
fn long_cloaks_cover_rump_and_seated_tail() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let cat = builtins().into_iter().find(|c| c.id == "marmalade").unwrap();
    // 橘猫正侧面、原尺寸。按区域统计毛色，容许不同显卡的抗锯齿差异。
    let fur = |img: &RgbaImage, x, y, w, h| {
        image::imageops::crop_imm(img, x, y, w, h)
            .to_image()
            .pixels()
            .filter(|p| {
                let [r, g, b, a] = p.0;
                a > 235 && r > 155 && (66..165).contains(&g) && b < 72 && r > g + 70
            })
            .count()
    };
    for cloak in ["wizard-cloak", "grand-cloak"] {
        let mut outfit = Outfit::default();
        outfit.set(Slot::Back, Some(Worn::new(cloak)));
        let render = |act, t| {
            let state = State::still(act, t, 0., 1.6);
            gpu.dressed(&cat, &outfit, Wardrobe::builtin(), &state, 1.).unwrap().0
        };
        let run = render(Act::Run, 3. / 16. / 1.6);
        assert!(fur(&run, 45, 60, 45, 45) > 150, "{cloak} 应保留竖尾");
        assert!(fur(&run, 93, 108, 17, 17) < 10, "{cloak} 臀部露出");
        for act in [Act::Sit, Act::Type] {
            assert!(fur(&render(act, 0.6), 82, 150, 25, 22) < 20, "{cloak} {act:?} 尾尖穿出");
        }
    }
}

#[test]
fn call_duck_cloaks_and_eyepatch_stay_clean_in_motion() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let duck = builtins().into_iter().find(|c| c.id == "duck").unwrap();
    let wdb = Wardrobe::builtin();

    // 1. 海盗眼罩：睁眼/开心/闭眼/晕倒四个状态下，正面与右侧视角均完整盖住右眼；背面可见连续绕脑后绑带。
    let bare = Outfit::default();
    let mut red_ep = Outfit::default();
    red_ep.set(
        Slot::Eyes,
        Some(Worn { item: "eyepatch".into(), colors: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] }),
    );
    for (label, act, t) in [
        ("open", Act::Idle, 0.0),
        ("happy", Act::Purr, 0.3),
        ("closed", Act::Stretch, 0.6),
        ("dizzy", Act::Fall, 0.3),
    ] {
        for (hlabel, h) in [("front", -PI / 2.0), ("right34", -0.85), ("rightside", 0.0)] {
            let mut st = State::still(act, t, h, 1.6);
            if act == Act::Fall && t < 0.8 {
                let spin = st.spin();
                st.heading -= spin;
            }
            let img_bare = gpu.dressed(&duck, &bare, wdb, &st, 1.5).unwrap().0;
            let img_red = gpu.dressed(&duck, &red_ep, wdb, &st, 1.5).unwrap().0;
            let (iw, _ih) = img_bare.dimensions();
            let dark: Vec<(u32, u32)> = img_bare
                .enumerate_pixels()
                .filter(|(_, _, p)| p[3] > 200 && p[0] < 95 && p[1] < 95 && p[2] < 95)
                .map(|(x, y, _)| (x, y))
                .collect();
            assert!(!dark.is_empty(), "柯尔鸭裸眼未渲染：{label} {hlabel}");
            let x_cut = if hlabel == "rightside" {
                iw
            } else {
                let lo = dark.iter().map(|&(x, _)| x).min().unwrap();
                let hi = dark.iter().map(|&(x, _)| x).max().unwrap();
                (lo + hi) / 2
            };
            let (mut total, mut uncovered) = (0usize, 0usize);
            for &(x, y) in &dark {
                if x > x_cut {
                    continue;
                }
                total += 1;
                let pr = img_red.get_pixel(x, y);
                if pr[0] < 130 && pr[1] < 130 {
                    uncovered += 1;
                }
            }
            assert!(total > 0, "未采样到右眼：{label} {hlabel}");
            assert!(
                uncovered <= 3,
                "海盗眼罩未盖住右眼（{label} {hlabel}）：漏出 {uncovered}/{total} 像素"
            );
        }
    }
    let back_st = State::still(Act::Idle, 0.0, PI / 2.0, 1.6);
    let back_red = gpu.dressed(&duck, &red_ep, wdb, &back_st, 1.5).unwrap().0;
    let strap_xs: Vec<u32> = back_red
        .enumerate_pixels()
        .filter(|(_, _, p)| p[3] > 200 && p[1] > 150 && p[0] < 90 && p[2] < 90)
        .map(|(x, _, _)| x)
        .collect();
    assert!(strap_xs.len() > 60, "海盗眼罩背面绑带像素过少：{}", strap_xs.len());
    let span = strap_xs.iter().max().unwrap() - strap_xs.iter().min().unwrap();
    assert!(span >= 35, "海盗眼罩背面绑带未连续绕过脑后：横跨仅 {span}px");

    // 2. 巫师斗篷与大披风：走/跑（6 相位）、坐、睡、伸懒腰、打滚、晕倒、拖起、进食、打字各朝向不穿帮；
    //    尤其检查跑/走侧面与背面披风体内不穿出大块白羽（翅膀），以及睡姿披风内不漏橙色嘴尖。
    for cloak in ["wizard-cloak", "grand-cloak"] {
        let mut outfit = Outfit::default();
        outfit.set(Slot::Back, Some(Worn::new(cloak)));
        let is_cloak_px = |p: [u8; 4]| {
            if p[3] < 220 {
                return false;
            }
            if cloak == "grand-cloak" {
                p[0] > 95 && p[2] < 80 && p[0] > p[1].saturating_add(45)
            } else {
                p[2] > 70 && p[2] > p[1].saturating_add(20) && p[0] < 130
            }
        };
        let is_white_fur = |p: [u8; 4]| p[3] > 220 && p[0] > 225 && p[1] > 220 && p[2] > 210;

        // 走路与奔跑各 6 个时刻 × 正侧/背面：披风中下区域内部不应夹杂大块白色翅膀穿模
        for act in [Act::Walk, Act::Run] {
            for phase_i in 0..6 {
                let ph = phase_i as f32 / 6.0;
                for heading in [0.0f32, PI / 2.0, -0.85] {
                    let mut st = State::still(act, 0.35, heading, 1.6);
                    st.phase = ph;
                    let img = gpu.dressed(&duck, &outfit, wdb, &st, 1.0).unwrap().0;
                    assert_eq!(pieces(&img), 1, "{cloak} {act:?} ph={ph:.2} h={heading:.2} 断开");
                    if heading == 0.0 || heading == PI / 2.0 {
                        // 在披风主体高度（跳过顶部 35% 头部坐在领口内的行）按每行左右包络统计穿出白羽
                        let (iw, ih) = img.dimensions();
                        let mut y_min = ih;
                        let mut y_max = 0u32;
                        for y in 0..ih {
                            for x in 0..iw {
                                if is_cloak_px(img.get_pixel(x, y).0) {
                                    y_min = y_min.min(y);
                                    y_max = y_max.max(y);
                                }
                            }
                        }
                        let y_body = y_min
                            + (y_max.saturating_sub(y_min)) * if heading == PI / 2.0 { 20 } else { 42 } / 100;
                        let mut enclosed_white = 0usize;
                        for y in y_body..=y_max {
                            let mut xs = (iw, 0u32);
                            for x in 0..iw {
                                if is_cloak_px(img.get_pixel(x, y).0) {
                                    xs.0 = xs.0.min(x);
                                    xs.1 = xs.1.max(x);
                                }
                            }
                            if xs.1 > xs.0 + 10 {
                                let x_end = if heading == PI / 2.0 {
                                    xs.1 - 3
                                } else {
                                    xs.0 + (xs.1 - xs.0) * 72 / 100
                                };
                                for x in (xs.0 + 3)..x_end {
                                    if is_white_fur(img.get_pixel(x, y).0) {
                                        enclosed_white += 1;
                                    }
                                }
                            }
                        }
                        assert!(
                            enclosed_white <= 4,
                            "{cloak} {act:?} ph={ph:.2} h={heading:.2} 披风内部穿出白色羽毛：{enclosed_white}px"
                        );
                    }
                }
            }
        }

        // 其余关键动作（坐/睡/伸懒腰/打滚/晕倒/拖起/进食/打字）多朝向完整渲染且不越界
        for (act, t) in [
            (Act::Sit, 0.5),
            (Act::Sleep, 1.2),
            (Act::Stretch, 0.6),
            (Act::Roll, 0.4),
            (Act::Fall, 1.4),
            (Act::Lift, 0.3),
            (Act::Eat, 0.5),
            (Act::Type, 0.4),
        ] {
            for heading in [-PI / 2.0, -0.85, 0.0, PI / 2.0] {
                let mut st = State::still(act, t, heading, 1.6);
                if act == Act::Roll {
                    st.roll_angle = 2.2;
                }
                let img = gpu.dressed(&duck, &outfit, wdb, &st, 1.0).unwrap().0;
                let (iw, ih) = img.dimensions();
                for (x, y, p) in img.enumerate_pixels() {
                    let border = x == 0 || y == 0 || x + 1 == iw || y + 1 == ih;
                    assert!(!border || p[3] < 128, "{cloak} {act:?} h={heading:.2} 被画布切掉");
                }
                assert_eq!(pieces(&img), 1, "{cloak} {act:?} h={heading:.2} 断开");
            }
        }
    }
}

#[test]
fn sleepy_duck_beak_eyepatch_outfits_and_cloaks_stay_clean_in_motion() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let duck = builtins().into_iter().find(|c| c.id == "sleepy-duck").unwrap();
    let wdb = Wardrobe::builtin();

    // 1. 斜侧面嘴边缘干净（嘴部橙色区域为单一连通块，无嘴角零碎橙点）
    let bare = Outfit::default();
    for heading in [-0.55f32, -0.85, 0.0, 0.55] {
        let st = State::still(Act::Idle, 0.6, heading, 1.6);
        let img = gpu.dressed(&duck, &bare, wdb, &st, 2.0).unwrap().0;
        let (iw, ih) = img.dimensions();
        // 仅统计头部区域（上半身）内的橙色嘴部像素，排除脚蹼
        let head_y_max = (ih as f32 * 0.62) as u32;
        let mut mask = vec![false; (iw * head_y_max) as usize];
        for y in 0..head_y_max {
            for x in 0..iw {
                let p = img.get_pixel(x, y);
                if p[3] > 220 && p[0] > 180 && p[1] > 65 && p[1] < 165 && p[2] < 85 && p[0] > p[1].saturating_add(55) {
                    mask[(y * iw + x) as usize] = true;
                }
            }
        }
        let mut visited = vec![false; mask.len()];
        let mut comps = Vec::new();
        for start in 0..mask.len() {
            if !mask[start] || visited[start] {
                continue;
            }
            let mut stack = vec![start];
            visited[start] = true;
            let mut count = 0usize;
            while let Some(idx) = stack.pop() {
                count += 1;
                let x = idx as u32 % iw;
                let y = idx as u32 / iw;
                for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx >= 0 && ny >= 0 && (nx as u32) < iw && (ny as u32) < head_y_max {
                        let ni = (ny as u32 * iw + nx as u32) as usize;
                        if mask[ni] && !visited[ni] {
                            visited[ni] = true;
                            stack.push(ni);
                        }
                    }
                }
            }
            comps.push(count);
        }
        comps.sort_unstable_by(|a, b| b.cmp(a));
        assert!(!comps.is_empty() && comps[0] > 120, "困困鸭 h={heading:.2} 嘴部未渲染");
        let stray: usize = comps.iter().skip(1).sum();
        assert!(stray <= 2, "困困鸭 h={heading:.2} 嘴角出现零碎橙点：{comps:?}");
    }

    // 2. 海盗眼罩：睁眼/开心/闭眼/晕倒四态完整盖住右眼 + 背面绕脑后连续绑带
    let mut red_ep = Outfit::default();
    red_ep.set(
        Slot::Eyes,
        Some(Worn { item: "eyepatch".into(), colors: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] }),
    );
    for (label, act, t) in [
        ("open", Act::Idle, 0.0),
        ("happy", Act::Purr, 0.3),
        ("closed", Act::Stretch, 0.6),
        ("dizzy", Act::Fall, 0.3),
    ] {
        for (hlabel, h) in [("front", -PI / 2.0), ("right34", -0.85), ("rightside", 0.0)] {
            let mut st = State::still(act, t, h, 1.6);
            if act == Act::Fall && t < 0.8 {
                let spin = st.spin();
                st.heading -= spin;
            }
            let img_bare = gpu.dressed(&duck, &bare, wdb, &st, 1.5).unwrap().0;
            let img_red = gpu.dressed(&duck, &red_ep, wdb, &st, 1.5).unwrap().0;
            let (iw, _ih) = img_bare.dimensions();
            let dark: Vec<(u32, u32)> = img_bare
                .enumerate_pixels()
                .filter(|(_, _, p)| p[3] > 200 && p[0] < 95 && p[1] < 95 && p[2] < 95)
                .map(|(x, y, _)| (x, y))
                .collect();
            assert!(!dark.is_empty(), "困困鸭裸眼未渲染：{label} {hlabel}");
            let x_cut = if hlabel == "rightside" {
                iw
            } else {
                let lo = dark.iter().map(|&(x, _)| x).min().unwrap();
                let hi = dark.iter().map(|&(x, _)| x).max().unwrap();
                (lo + hi) / 2
            };
            let (mut total, mut uncovered) = (0usize, 0usize);
            for &(x, y) in &dark {
                if x > x_cut {
                    continue;
                }
                total += 1;
                let pr = img_red.get_pixel(x, y);
                if pr[0] < 130 && pr[1] < 130 {
                    uncovered += 1;
                }
            }
            assert!(total > 0, "未采样到困困鸭右眼：{label} {hlabel}");
            assert!(
                uncovered <= 3,
                "困困鸭海盗眼罩未盖住右眼（{label} {hlabel}）：漏出 {uncovered}/{total} 像素"
            );
        }
    }
    let back_st = State::still(Act::Idle, 0.0, PI / 2.0, 1.6);
    let back_red = gpu.dressed(&duck, &red_ep, wdb, &back_st, 1.5).unwrap().0;
    let strap_xs: Vec<u32> = back_red
        .enumerate_pixels()
        .filter(|(_, _, p)| p[3] > 200 && p[1] > 150 && p[0] < 90 && p[2] < 90)
        .map(|(x, _, _)| x)
        .collect();
    assert!(strap_xs.len() > 60, "困困鸭海盗眼罩背面绑带像素过少：{}", strap_xs.len());
    let span = strap_xs.iter().max().unwrap() - strap_xs.iter().min().unwrap();
    assert!(span >= 35, "困困鸭海盗眼罩背面绑带未连续绕过脑后：横跨仅 {span}px");

    // 3. 巫师斗篷与大披风：走/跑（6 个时刻）+ 坐/睡/伸懒腰/打滚/晕倒/拖起/进食/打字 × 8 个朝向不越界不穿模
    let headings8: [f32; 8] = std::array::from_fn(|i| -PI + i as f32 * PI / 4.0);
    for cloak in ["wizard-cloak", "grand-cloak"] {
        let mut outfit = Outfit::default();
        // 使用非黄色滚边色以区分斗篷金边（#F2C53D）与困困鸭黄毛（#F6CE4B），确保只检测真实羽毛穿模
        let body_col = if cloak == "grand-cloak" { [0.65, 0.08, 0.10] } else { [0.22, 0.19, 0.45] };
        outfit.set(Slot::Back, Some(Worn { item: cloak.into(), colors: vec![body_col, [0.0, 0.85, 0.95]] }));
        let is_cloak_px = |p: [u8; 4]| {
            if p[3] < 220 {
                return false;
            }
            if cloak == "grand-cloak" {
                p[0] > 95 && p[2] < 80 && p[0] > p[1].saturating_add(45)
            } else {
                p[2] > 70 && p[2] > p[1].saturating_add(20) && p[0] < 130
            }
        };
        let is_yellow_fur = |p: [u8; 4]| p[3] > 220 && p[0] > 200 && p[1] > 165 && p[2] < 120;

        for act in [Act::Walk, Act::Run] {
            for phase_i in 0..6 {
                let ph = phase_i as f32 / 6.0;
                for heading in headings8 {
                    let mut st = State::still(act, 0.35, heading, 1.6);
                    st.phase = ph;
                    let img = gpu.dressed(&duck, &outfit, wdb, &st, 1.0).unwrap().0;
                    assert_eq!(pieces(&img), 1, "困困鸭 {cloak} {act:?} ph={ph:.2} h={heading:.2} 断开");
                    if heading.abs() < 0.01 || (heading - PI / 2.0).abs() < 0.01 {
                        let (iw, ih) = img.dimensions();
                        let mut y_min = ih;
                        let mut y_max = 0u32;
                        for y in 0..ih {
                            for x in 0..iw {
                                if is_cloak_px(img.get_pixel(x, y).0) {
                                    y_min = y_min.min(y);
                                    y_max = y_max.max(y);
                                }
                            }
                        }
                        let y_body = y_min
                            + (y_max.saturating_sub(y_min))
                                * if (heading - PI / 2.0).abs() < 0.01 { 22 } else { 44 }
                                / 100;
                        let mut enclosed_yellow = 0usize;
                        for y in y_body..=y_max {
                            let mut xs = (iw, 0u32);
                            for x in 0..iw {
                                if is_cloak_px(img.get_pixel(x, y).0) {
                                    xs.0 = xs.0.min(x);
                                    xs.1 = xs.1.max(x);
                                }
                            }
                            if xs.1 > xs.0 + 10 {
                                let x_end = if (heading - PI / 2.0).abs() < 0.01 {
                                    xs.1 - 3
                                } else {
                                    xs.0 + (xs.1 - xs.0) * 72 / 100
                                };
                                for x in (xs.0 + 3)..x_end {
                                    if is_yellow_fur(img.get_pixel(x, y).0) {
                                        enclosed_yellow += 1;
                                    }
                                }
                            }
                        }
                        assert!(
                            enclosed_yellow <= 4,
                            "困困鸭 {cloak} {act:?} ph={ph:.2} h={heading:.2} 披风内部穿出黄色羽毛：{enclosed_yellow}px"
                        );
                    }
                }
            }
        }

        for (act, t) in [
            (Act::Sit, 0.5),
            (Act::Sleep, 1.2),
            (Act::Stretch, 0.6),
            (Act::Roll, 0.4),
            (Act::Fall, 1.4),
            (Act::Lift, 0.3),
            (Act::Eat, 0.5),
            (Act::Type, 0.4),
        ] {
            for heading in headings8 {
                let mut st = State::still(act, t, heading, 1.6);
                if act == Act::Roll {
                    st.roll_angle = 2.2;
                }
                let img = gpu.dressed(&duck, &outfit, wdb, &st, 1.0).unwrap().0;
                let (iw, ih) = img.dimensions();
                for (x, y, p) in img.enumerate_pixels() {
                    let border = x == 0 || y == 0 || x + 1 == iw || y + 1 == ih;
                    assert!(!border || p[3] < 128, "困困鸭 {cloak} {act:?} h={heading:.2} 被画布切掉");
                }
                assert_eq!(pieces(&img), 1, "困困鸭 {cloak} {act:?} h={heading:.2} 断开");
            }
        }
    }

    // 4. 全部单品和套装均可正常穿戴渲染且不越界
    let pose = State::still(Act::Idle, 0.6, -0.85, 1.6);
    for item in wdb.items() {
        let mut o = Outfit::default();
        if let Some(req) = &item.requires {
            if let Some(def) = &req.default {
                o.set(req.slot, Some(Worn::new(def)));
            }
        }
        o.set(item.slot, Some(Worn::new(&item.id)));
        let img = gpu.dressed(&duck, &o, wdb, &pose, 1.0).unwrap().0;
        let (iw, ih) = img.dimensions();
        for (x, y, p) in img.enumerate_pixels() {
            let border = x == 0 || y == 0 || x + 1 == iw || y + 1 == ih;
            assert!(!border || p[3] < 128, "困困鸭单品 {} 越界", item.id);
        }
    }
    for set in cat_core::builtin_sets() {
        let img = gpu.dressed(&duck, &set.outfit, wdb, &pose, 1.0).unwrap().0;
        let (iw, ih) = img.dimensions();
        for (x, y, p) in img.enumerate_pixels() {
            let border = x == 0 || y == 0 || x + 1 == iw || y + 1 == ih;
            assert!(!border || p[3] < 128, "困困鸭套装 {} 越界", set.id);
        }
    }
}

/// 回归测试 2：条纹短袖在正面走路与跑步完整周期（含 phase 1.6 与 3.1）下，
/// 两只鸭子均无竖直接缝、无错位条纹，也无肚左下大块无条纹白块。
#[test]
fn biped_striped_shirt_has_no_vertical_seam_or_blank_patch_in_walk_and_run() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let wdb = Wardrobe::builtin();
    let mut outfit = Outfit::default();
    outfit.set(Slot::Body, Some(Worn::new("striped-shirt")));
    outfit.set(Slot::Eyes, Some(Worn::new("round-glasses")));
    outfit.set(Slot::Feet, Some(Worn::new("sneakers")));

    let is_stripe_blue = |p: [u8; 4]| p[3] > 220 && p[2] > 95 && p[2] > p[0].saturating_add(30);

    for duck_id in ["sleepy-duck", "duck"] {
        let ch = builtins().into_iter().find(|c| c.id == duck_id).unwrap();
        let mut cases: Vec<(Act, f32)> = (0..12).map(|i| (Act::Run, i as f32 / 12.0)).collect();
        cases.push((Act::Run, 1.6));
        cases.push((Act::Run, 3.1));
        cases.push((Act::Run, 4.7));
        for i in 0..8 {
            cases.push((Act::Walk, i as f32 / 8.0));
        }
        for (act, phase) in cases {
            let mut st = State::still(act, 0.35, -1.57, 1.6);
            st.phase = phase;
            let img = gpu.dressed(&ch, &outfit, wdb, &st, 1.5).unwrap().0;
            let (iw, ih) = img.dimensions();

            // 定位条纹衫蓝色像素包围盒（躯干区，排除头部下方以上和鞋）
            let mut bx0 = iw;
            let mut bx1 = 0u32;
            let mut by0 = ih;
            let mut by1 = 0u32;
            let mut blue_cnt = 0usize;
            for y in (ih * 42 / 100)..(ih * 78 / 100) {
                for x in (iw * 30 / 100)..(iw * 70 / 100) {
                    if is_stripe_blue(img.get_pixel(x, y).0) {
                        bx0 = bx0.min(x);
                        bx1 = bx1.max(x);
                        by0 = by0.min(y);
                        by1 = by1.max(y);
                        blue_cnt += 1;
                    }
                }
            }
            assert!(blue_cnt > 120, "{duck_id} {act:?} ph={phase:.2} 未采样到条纹衫");
            let cx = (bx0 + bx1) / 2;
            let cy = (by0 + by1) / 2;

            // 1) 下半区左右蓝色条纹像素应对称均衡，不能出现左下角大块无条纹白块
            let (mut bl_left, mut bl_right) = (0usize, 0usize);
            for y in cy..=by1 {
                for x in bx0..cx {
                    if is_stripe_blue(img.get_pixel(x, y).0) {
                        bl_left += 1;
                    }
                }
                for x in cx..=bx1 {
                    if is_stripe_blue(img.get_pixel(x, y).0) {
                        bl_right += 1;
                    }
                }
            }
            let lo = bl_left.min(bl_right);
            let hi = bl_left.max(bl_right).max(1);
            assert!(
                lo * 100 >= hi * 55,
                "{duck_id} {act:?} ph={phase:.2} 下半躯干条纹左右严重失衡（疑似无条纹白块）：left={bl_left} right={bl_right}"
            );

            // 2) 中线附近相邻列不得存在贯穿上下的竖直条纹错位接缝（尖峰突变检测 + 中线梯度上限）
            let y_top = by0 + (by1 - by0) / 5;
            let y_bot = by1.saturating_sub((by1 - by0) / 6);
            let x_lo = cx.saturating_sub(8);
            let x_hi = (cx + 8).min(iw - 2);
            let mut diffs = Vec::new();
            for x in x_lo..=x_hi {
                let mut sum = 0u32;
                let mut n = 0u32;
                for y in y_top..=y_bot {
                    let a = img.get_pixel(x, y);
                    let b = img.get_pixel(x + 1, y);
                    if a[3] > 230 && b[3] > 230 {
                        sum += (a[0] as i32 - b[0] as i32).unsigned_abs()
                            + (a[1] as i32 - b[1] as i32).unsigned_abs()
                            + (a[2] as i32 - b[2] as i32).unsigned_abs();
                        n += 1;
                    }
                }
                diffs.push(if n >= 8 { sum as f32 / n as f32 } else { 0.0 });
            }
            for i in 2..diffs.len().saturating_sub(2) {
                let d = diffs[i];
                let neigh = 0.5 * (diffs[i - 2] + diffs[i + 2]);
                let x_abs = x_lo + i as u32;
                let near_mid = x_abs.abs_diff(cx) <= 3;
                assert!(
                    d < if near_mid { 55.0 } else { 85.0 } && (d - neigh) < 35.0,
                    "{duck_id} {act:?} ph={phase:.2} 躯干中部 x={x_abs} 出现竖直条纹接缝：diff={d:.1} neigh={neigh:.1}"
                );
            }

            // 3) 1.0× 原分辨率下检验肚子下缘过密条纹已平滑过渡为中间色，不得出现孤立纯白噪点（抓 phase=3.1 / 4.7 摩尔白点）
            if act == Act::Run && (phase == 3.1 || phase == 4.7 || phase == 1.6 || phase == 0.0) {
                let mut shirt_only = Outfit::default();
                shirt_only.set(Slot::Body, Some(Worn::new("striped-shirt")));
                let img1 = gpu.dressed(&ch, &shirt_only, wdb, &st, 1.0).unwrap().0;
                let (w1, h1) = img1.dimensions();
                let mut y_bot_shirt = 0u32;
                let (mut sx0, mut sx1) = (w1, 0u32);
                for y in (h1 * 42 / 100)..(h1 * 78 / 100) {
                    for x in (w1 * 38 / 100)..(w1 * 62 / 100) {
                        if is_stripe_blue(img1.get_pixel(x, y).0) {
                            y_bot_shirt = y_bot_shirt.max(y);
                            sx0 = sx0.min(x);
                            sx1 = sx1.max(x);
                        }
                    }
                }
                assert!(y_bot_shirt > 0 && sx1 > sx0 + 6, "{duck_id} ph={phase:.2} 1× 未采样到短袖下缘");
                // 逐列在肚皮下缘 4 行内（严格位于蓝色衣身内部，避开圆弧外侧白描边）检查：
                // 过密条纹应已淡化为中间蓝灰，不得出现 >220 的孤立白点噪点
                let mut white_specks = 0usize;
                let mid_x = (sx0 + sx1) / 2;
                for x in mid_x.saturating_sub(10)..=(mid_x + 10).min(w1 - 1) {
                    if let Some(yb) = ((h1 * 42 / 100)..=(h1 * 78 / 100))
                        .rev()
                        .find(|&y| is_stripe_blue(img1.get_pixel(x, y).0))
                    {
                        for y in yb.saturating_sub(4)..=yb.saturating_sub(1) {
                            let p = img1.get_pixel(x, y);
                            if p[3] > 235 && p[0] > 220 && p[1] > 220 && p[2] > 220 {
                                white_specks += 1;
                            }
                        }
                    }
                }
                assert!(
                    white_specks == 0,
                    "{duck_id} Run ph={phase:.2} 1× 短袖下缘出现过密条纹白点噪点：{white_specks}px"
                );
            }
        }
    }
}

/// 回归测试 3：两只鸭子戴巫师帽及其他高帽/头套在晕倒（Fall）多时刻、多朝向下均完整留在画布内，不被底边切平。
#[test]
fn biped_fall_with_tall_hats_and_hoods_stays_inside_canvas() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let wdb = Wardrobe::builtin();
    let hats = [
        "wizard-hat",
        "top-hat",
        "santa-hat",
        "bunny-hood",
        "musketeer-hat",
        "pirate-hat",
        "knight-helm",
        "dino-hood",
        "shark-hood",
        "pearl-turban",
        "maid-headband",
        "bear-hood",
        "frog-hood",
    ];
    let headings = [-0.8f32, -0.3, 0.3, -PI / 2.0, 0.0, PI / 2.0, PI, -2.35];

    for duck_id in ["sleepy-duck", "duck"] {
        let ch = builtins().into_iter().find(|c| c.id == duck_id).unwrap();
        for hat in hats {
            let mut o = Outfit::default();
            o.set(Slot::Head, Some(Worn::new(hat)));
            if hat == "wizard-hat" {
                o.set(Slot::Back, Some(Worn::new("wizard-cloak")));
            }
            for t in [0.8f32, 1.2, 1.8] {
                for heading in headings {
                    let st = State::still(Act::Fall, t, heading, 1.6);
                    let img = gpu.dressed(&ch, &o, wdb, &st, 1.0).unwrap().0;
                    let (iw, ih) = img.dimensions();
                    for (x, y, p) in img.enumerate_pixels() {
                        let border = x == 0 || y == 0 || x + 1 == iw || y + 1 == ih;
                        assert!(
                            !border || p[3] < 40,
                            "{duck_id} 戴 {hat} Fall t={t:.1} h={heading:.2} 在 ({x},{y}) 被画布裁切（alpha={}）",
                            p[3]
                        );
                    }
                    assert_eq!(
                        pieces(&img),
                        1,
                        "{duck_id} 戴 {hat} Fall t={t:.1} h={heading:.2} 画面断开"
                    );
                }
            }
        }
    }
}

fn generic_part_test_characters() -> Vec<Character> {
    let raw = [
        r#"{
          "schema_version": 1, "kind": "quadruped", "id": "test-beaver", "name": "测试海狸",
          "word": "GNAW!", "accent": "C47A3C", "anchor": { "reach": 33, "scale": 1 },
          "body": { "chub": 1.24, "head": 1.04, "body_length": 0.96, "leg_length": 0.68, "head_width": 1.12 },
          "coat": { "pattern": "belly", "fur": "7F4C2B", "fur2": "E8CEAE", "socks": "583520" },
          "eyes": { "color": "24160F", "pupil": "140B07", "pupil_size": 0.88, "size": 0.92 },
          "ears": { "shape": "round", "size": 0.66, "inner": "58351E" },
          "muzzle": { "base_radius": 10.4, "length": 13.5, "tip_radius": 8.0, "drop": 6.0, "blend": 5.2, "color": "E8CEAE", "jowls": 0.42 },
          "nose": { "reach": 1.12, "drop": 0.20, "width": 0.14, "height": 0.10, "color": "2B1A12" },
          "tail": { "shape": "paddle", "length": 1.02, "width": 1.08, "thickness": 0.95, "color": "57463D" },
          "outline": { "color": "FAFAF7", "width": 1 },
          "extras": [
            { "on": "head", "from": [19.4, -3.2, -6.3], "to": [19.4, 3.2, -6.3], "radii": [1.05, 1.05], "color": "3B2012" },
            { "on": "head", "from": [20.0, 1.48, -6.5], "to": [19.8, 1.48, -11.4], "radii": [1.45, 1.40], "mirror": true, "color": "FFFFFF", "trim": true }
          ]
        }"#,
        r#"{
          "schema_version": 1, "kind": "quadruped", "id": "test-shark", "name": "测试鲨鱼",
          "word": "CHOMP!", "accent": "6786A0", "anchor": { "reach": 33, "scale": 1 },
          "body": { "chub": 1.28, "head": 1.06, "body_length": 1.04, "leg_length": 0.54, "head_width": 1.0 },
          "coat": { "pattern": "belly", "fur": "6786A0", "fur2": "F0F4F8" },
          "eyes": { "color": "1E2833", "pupil": "10161D", "pupil_size": 0.88, "size": 0.82 },
          "ears": { "shape": "none", "size": 1 },
          "muzzle": { "base_radius": 10.6, "length": 16.5, "tip_radius": 7.6, "drop": 4.6, "blend": 5.8 },
          "tail": { "shape": "fin", "length": 0.84, "fin_size": 0.94 },
          "outline": { "color": "FAFAF7", "width": 1 },
          "extras": [
            { "on": "body", "from": [2.8, 0.0, -5.2], "to": [-8.8, 0.0, 14.5], "radii": [5.6, 2.0], "blend": 5.5, "color": "6786A0" },
            { "on": "head", "from": [22.4, 0.0, -10.2], "to": [15.4, 7.8, -8.0], "radii": [2.1, 1.35], "blend": 1.4, "mirror": true, "color": "2F4052" },
            { "on": "head", "from": [22.2, 2.9, -7.6], "to": [21.9, 3.0, -9.2], "radii": [1.05, 0.62], "mirror": true, "color": "FFFFFF", "trim": true },
            { "on": "head", "from": [23.3, 0.0, -7.5], "to": [23.0, 0.0, -9.2], "radii": [1.1, 0.62], "color": "FFFFFF", "trim": true }
          ]
        }"#,
        r#"{
          "schema_version": 1, "kind": "quadruped", "id": "test-croc", "name": "测试鳄鱼",
          "word": "SNAP!", "accent": "487A62", "anchor": { "reach": 33, "scale": 1 },
          "body": { "chub": 1.10, "head": 0.90, "body_length": 1.32, "leg_length": 0.46, "head_width": 1.04 },
          "coat": { "pattern": "belly", "fur": "42725B", "fur2": "DDE6CC" },
          "eyes": { "color": "F2E39C", "pupil": "1A2921", "pupil_size": 0.72, "size": 1.02 },
          "ears": { "shape": "none", "size": 1 },
          "muzzle": { "base_radius": 9.8, "length": 32.5, "tip_radius": 6.6, "drop": 7.2, "blend": 3.0, "color": "538A6F" },
          "tail": { "shape": "thick", "length": 0.88, "base_radius": 10.4, "tip_radius": 3.4 },
          "outline": { "color": "FAFAF7", "width": 1 },
          "extras": [
            { "on": "head", "from": [31.5, -5.8, -7.2], "to": [31.5, 5.8, -7.2], "radii": [6.5, 6.5], "blend": 4.2, "as_muzzle": true },
            { "on": "head", "from": [32.8, 4.4, -1.6], "to": [34.0, 4.4, -1.0], "radii": [1.45, 1.2], "blend": 0.6, "mirror": true, "color": "244335" },
            { "on": "head", "from": [30.2, 9.2, -10.0], "to": [29.9, 9.4, -13.0], "radii": [1.5, 0.95], "mirror": true, "color": "FFFFFF", "trim": true },
            { "on": "body", "from": [11.0, 0.0, -1.5], "to": [10.4, 0.0, 2.5], "radii": [2.4, 1.5], "blend": 0.6, "color": "2A4E3E" },
            { "on": "body", "from": [0.0, 0.0, -1.4], "to": [-0.6, 0.0, 3.0], "radii": [2.6, 1.6], "blend": 0.6, "color": "2A4E3E" },
            { "on": "body", "from": [-11.0, 0.0, -1.5], "to": [-11.6, 0.0, 2.6], "radii": [2.4, 1.5], "blend": 0.6, "color": "2A4E3E" },
            { "on": "tail", "from": [6.5, 0.0, 7.6], "to": [7.5, 0.0, 10.8], "radii": [2.2, 1.4], "blend": 0.6, "color": "2A4E3E" }
          ]
        }"#,
        r#"{
          "schema_version": 1, "kind": "quadruped", "id": "test-panda", "name": "测试熊猫",
          "word": "MUNCH!", "accent": "67A85E", "anchor": { "reach": 33, "scale": 1 },
          "body": { "chub": 1.26, "head": 1.08, "body_length": 0.94, "leg_length": 0.84, "head_width": 1.14 },
          "coat": { "pattern": "panda", "fur": "FAF7F0", "fur2": "22242A" },
          "eyes": { "color": "F6F8FC", "pupil": "121419", "pupil_size": 0.72, "size": 0.84 },
          "ears": { "shape": "round", "size": 0.92 },
          "muzzle": { "base_radius": 9.5, "length": 12.0, "tip_radius": 6.8, "drop": 5.8, "blend": 5.0, "color": "FAF7F0" },
          "nose": { "reach": 1.08, "drop": 0.24, "width": 0.14, "height": 0.10, "color": "1E2026", "smile": true },
          "tail": { "shape": "puff", "size": 0.72, "white": false },
          "outline": { "color": "FAFAF7", "width": 1 }
        }"#,
        r#"{
          "schema_version": 1, "kind": "quadruped", "id": "test-cabbage", "name": "测试菜叶",
          "word": "WOOF!", "accent": "6EC44A", "anchor": { "reach": 33, "scale": 1 },
          "body": { "chub": 1.14, "head": 1.04, "body_length": 0.96, "leg_length": 0.78, "head_width": 1.06 },
          "coat": { "pattern": "solid", "fur": "FBF6EB", "fur2": "F7FBF0" },
          "eyes": { "color": "2A1B12", "pupil": "180F09", "pupil_size": 0.88, "size": 0.98 },
          "ears": { "shape": "floppy", "size": 0.86, "inner": "F3DEC6" },
          "muzzle": { "base_radius": 9.4, "length": 13.8, "tip_radius": 6.6, "drop": 6.2, "blend": 5.0 },
          "nose": { "reach": 1.12, "drop": 0.24, "width": 0.135, "height": 0.095, "color": "3A2820", "smile": true },
          "tail": { "shape": "puff", "size": 0.72, "white": false },
          "outline": { "color": "FAFAF7", "width": 1 },
          "extras": [
            { "on": "body", "from": [7.5, 12.6, -22.0], "to": [11.5, 18.6, 3.2], "radii": [8.2, 13.4], "blend": 0.4, "mirror": true, "color": "6EC84B", "style": "leaf", "t": [0.05, 1.0] },
            { "on": "body", "from": [-2.0, 14.0, -22.5], "to": [-3.5, 17.0, 2.2], "radii": [8.6, 13.8], "blend": 0.4, "mirror": true, "color": "5CB83D", "style": "leaf", "t": [0.06, 1.0] },
            { "on": "body", "from": [-11.5, 9.2, -20.0], "to": [-14.2, 12.6, 3.5], "radii": [8.2, 12.8], "blend": 0.4, "mirror": true, "color": "6BC449", "style": "leaf", "t": [0.08, 1.0] },
            { "on": "body", "from": [-12.2, 0.0, -16.8], "to": [-9.2, 0.0, 8.2], "radii": [9.8, 14.0], "blend": 0.4, "color": "78CE54", "style": "leaf", "t": [0.10, 1.0] }
          ]
        }"#,
    ];
    raw.iter()
        .map(|s| Character::parse("fixture.json", s.as_bytes(), |_| Err("no img".into())).unwrap())
        .collect()
}

/// 全部新增通用身体部件跑完整动作、闲置小动作、四种玩具、最粗描边和全套/第二批服装边界测试。
#[test]
fn generic_body_parts_full_actions_toys_outline_and_outfits() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let wdb = Wardrobe::builtin();
    let outfits = full_outfits();
    let sets = cat_core::builtin_sets();
    let check_bounds = |img: &RgbaImage, what: &str| {
        let (w, h) = img.dimensions();
        for (x, y, p) in img.enumerate_pixels() {
            let border = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            assert!(!border || p[3] < 128, "{what} 超出画布 ({x},{y})");
        }
        assert_eq!(pieces(img), 1, "{what} 身体或部件断开");
    };
    let toys: [(Toy, &[f32]); 4] = [
        (Toy::Yarn, &[0.15, 0.55, 3.25]),
        (Toy::Mouse, &[0.8, 2.95, 5.1]),
        (Toy::Feather, &[0.3, 1.1, 2.25]),
        (Toy::Fish, &[0.35, 2.3, 3.4, 4.2, 5.7]),
    ];

    for ch in generic_part_test_characters() {
        let skin = gpu.load(&ch).unwrap();
        let mut bare = cat_core::Puppet::new(&ch);
        let mut thick = cat_core::Puppet::new(&ch);
        thick.set_outline(2.0, None);

        // 1. 全 22 动作（默认描边与最粗描边）
        for act in Act::ALL {
            for (t, h) in [(0.1, -2.3), (0.6, -0.85), (1.4, PI / 2.0)] {
                let s = State::still(act, t, h, 1.6);
                bare.snap(&s);
                check_bounds(&gpu.image(&bare.draw(&s), &skin, 1.0).unwrap(), &format!("{} {act:?} bare", ch.id));
                thick.snap(&s);
                check_bounds(&gpu.image(&thick.draw(&s), &skin, 1.0).unwrap(), &format!("{} {act:?} outline=2", ch.id));
            }
        }
        // 2. 全 6 种闲置小动作（最粗描边）
        for m in cat_core::MoveLibrary::builtin().items() {
            for (u, h) in [(0.38, -0.8), (0.63, PI / 2.0)] {
                let s = State::still_idle_move(m.clone(), m.duration() * u, h);
                thick.snap(&s);
                check_bounds(&gpu.image(&thick.draw(&s), &skin, 1.0).unwrap(), &format!("{} {m:?} outline=2", ch.id));
            }
        }
        // 3. 四种玩具（最粗描边）
        for (toy, times) in toys {
            for &t in times {
                for h in [-2.35f32, -0.8] {
                    let s = State::still_play(toy, t, h);
                    thick.snap(&s);
                    check_bounds(&gpu.image(&thick.draw(&s), &skin, 1.0).unwrap(), &format!("{} {toy:?} t={t}", ch.id));
                }
            }
        }
        // 4. 穿满 7 部位全套服装 + 全部 6 套第二批主题套装（最粗描边）
        for (oi, outfit) in outfits.iter().enumerate() {
            let mut p = cat_core::Puppet::new(&ch);
            p.set_outline(2.0, None);
            assert!(p.wear(outfit, wdb).is_empty());
            for (lbl, s) in [
                ("idle", State::still(Act::Idle, 0.6, -0.85, 1.6)),
                ("run", State::still(Act::Run, 0.3, -2.3, 1.6)),
                ("sit", State::still(Act::Sit, 0.6, PI / 2.0, 1.6)),
                ("sleep", State::still(Act::Sleep, 1.4, -0.85, 1.6)),
                ("fall", State::still(Act::Fall, 1.4, PI / 2.0, 1.6)),
            ] {
                p.snap(&s);
                check_bounds(&gpu.image(&p.draw(&s), &skin, 1.0).unwrap(), &format!("{} full#{oi} {lbl}", ch.id));
            }
        }
        for set in sets {
            let mut p = cat_core::Puppet::new(&ch);
            p.set_outline(2.0, None);
            assert!(p.wear(&set.outfit, wdb).is_empty());
            for (lbl, s) in [
                ("idle", State::still(Act::Idle, 0.6, -0.85, 1.6)),
                ("sit", State::still(Act::Sit, 0.6, -0.85, 1.6)),
                ("sleep", State::still(Act::Sleep, 1.4, -0.85, 1.6)),
                ("run", State::still(Act::Run, 0.3, -2.3, 1.6)),
            ] {
                p.snap(&s);
                check_bounds(&gpu.image(&p.draw(&s), &skin, 1.0).unwrap(), &format!("{} set:{} {lbl}", ch.id, set.id));
            }
        }
    }
}

/// 肚皮与腿交界处碎色回归测试：鲨鱼睡姿白肚皮中无孤立深蓝碎斑。
#[test]
fn belly_leg_junction_has_no_stray_specks() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let fixtures = generic_part_test_characters();
    let shark = fixtures.iter().find(|c| c.id == "test-shark").unwrap();
    let skin = gpu.load(shark).unwrap();
    for h in [-0.85f32, -2.30] {
        let s = State::still(Act::Sleep, 1.4, h, 1.6);
        let mut puppet = cat_core::Puppet::new(shark);
        puppet.snap(&s);
        let drawing = puppet.draw(&s);
        let Drawing::Rig(rig) = &drawing else { unreachable!() };
        let img = gpu.image(&drawing, &skin, 2.0).unwrap();
        let (w, hh) = img.dimensions();
        let hc = rig.uniforms.head_c;
        // 统计躯干白肚皮区域内（排除头部嘴线与牙齿）被白肚皮四向包围的孤立深色像素，应为 0
        let is_white_belly = |p: &image::Rgba<u8>| p[3] > 230 && p[0] > 205 && p[1] > 210 && p[2] > 215;
        let is_dark_blue = |p: &image::Rgba<u8>| p[3] > 230 && p[0] < 145 && p[1] < 165 && p[2] > 120;
        let mut isolated = 0usize;
        for y in 6..hh - 6 {
            for x in 6..w - 6 {
                let px = x as f32 * 0.5;
                let py = 220.0 - y as f32 * 0.5;
                if (px - hc[0]).hypot(py - hc[1]) <= hc[3] + 4.0 {
                    continue;
                }
                if !is_dark_blue(img.get_pixel(x, y)) {
                    continue;
                }
                let up_white = (1..=6).any(|d| is_white_belly(img.get_pixel(x, y - d)));
                let dn_white = (1..=6).any(|d| is_white_belly(img.get_pixel(x, y + d)));
                let lt_white = (1..=8).any(|d| is_white_belly(img.get_pixel(x - d, y)));
                let rt_white = (1..=8).any(|d| is_white_belly(img.get_pixel(x + d, y)));
                if up_white && dn_white && lt_white && rt_white {
                    isolated += 1;
                }
            }
        }
        assert_eq!(isolated, 0, "鲨鱼睡姿 h={h} 白肚皮内仍存在 {isolated} 个孤立深蓝碎斑像素");
    }
}

/// 四足角色戴眼镜在侧面、背斜和背面时，远侧镜框/镜片不得翘出头部轮廓；正面与斜前保持清晰可见。
#[test]
fn quadruped_glasses_do_not_protrude_in_side_and_back_views() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let all = builtins();
    let wdb = Wardrobe::builtin();
    let bare = Outfit::default();

    for id in ["marmalade", "shiba", "corgi", "frenchie", "hamster"] {
        let ch = all.iter().find(|c| c.id == id).unwrap();
        for item in ["round-glasses", "sunglasses", "heart-glasses"] {
            let mut worn = Outfit::default();
            worn.set(Slot::Eyes, Some(Worn::new(item)));

            // 1. 背面（PI/2）和背斜（0.85）：镜框完全收进头内，相对裸身 0 像素超出头部轮廓
            for h in [0.85f32, PI / 2.0] {
                let s = State::still(Act::Idle, 0.6, h, 1.6);
                let b = gpu.dressed(ch, &bare, wdb, &s, 1.0).unwrap().0;
                let w_img = gpu.dressed(ch, &worn, wdb, &s, 1.0).unwrap().0;
                let extra = b
                    .pixels()
                    .zip(w_img.pixels())
                    .filter(|(bp, wp)| wp[3] > 180 && bp[3] < 40)
                    .count();
                assert_eq!(extra, 0, "{id} 戴 {item} h={h:.2} 在背面/背斜翘出头部轮廓 {extra} 像素");
            }

            // 2. 正侧面（0.0 与 PI）：远侧镜框完全收进头内，轮廓外不得多出大块突兀镜框（容许近侧镜框边缘极少抗锯齿像素）
            for h in [0.0f32, PI] {
                let s = State::still(Act::Idle, 0.6, h, 1.6);
                let b = gpu.dressed(ch, &bare, wdb, &s, 1.0).unwrap().0;
                let w_img = gpu.dressed(ch, &worn, wdb, &s, 1.0).unwrap().0;
                let extra = b
                    .pixels()
                    .zip(w_img.pixels())
                    .filter(|(bp, wp)| wp[3] > 180 && bp[3] < 40)
                    .count();
                assert!(extra <= 4, "{id} 戴 {item} 正侧面 h={h:.2} 远侧镜框翘出头部轮廓 {extra} 像素");
            }

            // 3. 正面与斜前：眼镜像素清晰可见
            for h in [-PI / 2.0, -0.85] {
                let s = State::still(Act::Idle, 0.6, h, 1.6);
                let b = gpu.dressed(ch, &bare, wdb, &s, 1.0).unwrap().0;
                let w_img = gpu.dressed(ch, &worn, wdb, &s, 1.0).unwrap().0;
                let changed = b
                    .pixels()
                    .zip(w_img.pixels())
                    .filter(|(bp, wp)| {
                        wp[3] > 180
                            && (0..3).map(|k| (bp[k] as i32 - wp[k] as i32).abs()).sum::<i32>() > 60
                    })
                    .count();
                assert!(changed >= 40, "{id} 戴 {item} 前视角 h={h:.2} 眼镜像素过少：{changed}");
            }
        }
    }
}

/// 鳄鱼（无耳宽头）戴头戴耳机与毛绒耳包在侧面与背面时，头梁与头顶之间不应出现背景透空；
/// 同时验证 `content/characters/` 五角色在全套服装下不触画布边界，且不改变橘猫、法斗等内置角色画面。
#[test]
fn crocodile_ear_accessories_sit_flush_and_pack5_stay_in_bounds() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let wdb = Wardrobe::builtin();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/characters");
    let (pack, bad) = cat_core::load_dir(&dir).unwrap();
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(pack.len(), 5);

    let croc = pack.iter().find(|c| c.id == "crocodile").unwrap();
    let bare_back = gpu.dressed(croc, &Outfit::default(), wdb, &State::still(Act::Idle, 0.6, PI / 2.0, 1.6), 2.0).unwrap().0;
    let bare_side = gpu.dressed(croc, &Outfit::default(), wdb, &State::still(Act::Idle, 0.6, -0.05, 1.6), 2.0).unwrap().0;

    for item in ["headphones", "earmuffs"] {
        let mut worn = Outfit::default();
        worn.set(Slot::Ears, Some(Worn::new(item)));
        for (label, heading, bare_img) in [("背面", PI / 2.0, &bare_back), ("侧面", -0.05, &bare_side)] {
            let st = State::still(Act::Idle, 0.6, heading, 1.6);
            let mut p = cat_core::Puppet::new(croc);
            p.wear(&worn, wdb);
            p.snap(&st);
            let Drawing::Rig(rig) = p.draw(&st) else { unreachable!() };
            let img = gpu.dressed(croc, &worn, wdb, &st, 2.0).unwrap().0;
            // 在头顶中线附近（head_c.x ± 6px）从上往下扫描：先遇到头梁像素，再遇到鳄鱼头顶像素，两者之间不应出现透明背景缝。
            let cx = (rig.uniforms.head_c[0] * 2.0).round() as u32;
            let cy = ((220.0 - rig.uniforms.head_c[1]) * 2.0).round() as u32;
            let mut gap_cols = 0usize;
            for x in cx.saturating_sub(6)..=(cx + 6).min(img.width() - 1) {
                let mut saw_top = false;
                let mut saw_transparent_after_top = false;
                for y in cy.saturating_sub(70)..cy {
                    let a = img.get_pixel(x, y)[3];
                    if a > 200 {
                        if saw_transparent_after_top {
                            gap_cols += 1;
                            break;
                        }
                        saw_top = true;
                    } else if saw_top && a < 40 {
                        saw_transparent_after_top = true;
                    }
                }
            }
            assert_eq!(gap_cols, 0, "鳄鱼戴 {item} {label} 头梁与头顶之间有 {gap_cols} 列透出背景");
            // 头梁在头顶以上高出幅度收敛（不悬空高起）：相对裸身头顶最高不透明行，高出不超过 16px（2x 尺度下约 8 单位，含头梁本身厚度与白边）
            let top_y = |im: &image::RgbaImage| -> u32 {
                for y in 0..im.height() {
                    if (cx.saturating_sub(8)..=(cx + 8).min(im.width() - 1)).any(|x| im.get_pixel(x, y)[3] > 200) {
                        return y;
                    }
                }
                im.height()
            };
            let rise = top_y(bare_img).saturating_sub(top_y(&img));
            assert!(rise <= 16, "鳄鱼戴 {item} {label} 头梁高出头顶过多：{rise}px (2x)");
        }
    }

    // 五角色裸身与满装均不触碰画布边界且整体连通
    let check_bounds = |img: &RgbaImage, what: &str| {
        let (w, h) = img.dimensions();
        for (x, y, p) in img.enumerate_pixels() {
            let border = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            assert!(!border || p[3] < 128, "{what} 超出画布 ({x},{y})");
        }
        assert_eq!(pieces(img), 1, "{what} 身体或部件断开");
    };
    let mut heavy = Outfit::default();
    for slot in Slot::ALL {
        let g = wdb.in_slot(slot).max_by_key(|g| g.cost());
        heavy.set(slot, g.map(|g| Worn::new(&g.id)));
    }
    heavy.sanitize(wdb);
    for ch in &pack {
        let skin = gpu.load(ch).unwrap();
        for (lbl, outfit) in [("bare", Outfit::default()), ("heavy", heavy.clone())] {
            let mut p = cat_core::Puppet::new(ch);
            assert!(p.wear(&outfit, wdb).is_empty());
            for act in [Act::Idle, Act::Sit, Act::Sleep, Act::Run, Act::Type] {
                let st = State::still(act, 0.6, -0.85, 1.6);
                p.snap(&st);
                check_bounds(&gpu.image(&p.draw(&st), &skin, 1.0).unwrap(), &format!("{} {lbl} {act:?}", ch.id));
            }
        }
    }
}
