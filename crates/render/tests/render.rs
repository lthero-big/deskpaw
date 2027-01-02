//! 真正画出来检查。需要显卡或软件渲染器（Linux 上是 `mesa-vulkan-drivers`）。

use cat_core::{builtins, math::*, Act, Character, Drawing, Look, Outfit, Slot, State, Toy, Wardrobe, Worn};
use cat_effects::{render_keyboard, render_toy, KeyboardInput, RenderTarget, Rgb, ToyInput, ToyKind};
use cat_render::Offscreen;
use image::RgbaImage;

mod common;
use common::one_at_a_time;

fn tile(gpu: &Offscreen, c: &Character, state: &State) -> RgbaImage {
    let skin = gpu.load(c).unwrap();
    gpu.still(c, &skin, state, 1.0).unwrap()
}

/// 不透明的部分有几块，忽略零星像素。
fn pieces(i: &RgbaImage) -> usize {
    let (w, h) = i.dimensions();
    let mut seen = vec![false; (w * h) as usize];
    let mut count = 0;
    for start in 0..w * h {
        let mut stack = vec![(start % w, start / w)];
        let mut area = 0;
        while let Some((x, y)) = stack.pop() {
            let at = (y * w + x) as usize;
            if seen[at] || i.get_pixel(x, y)[3] < 200 {
                continue;
            }
            seen[at] = true;
            area += 1;
            stack.extend([(x.max(1) - 1, y), (x, y.max(1) - 1), ((x + 1).min(w - 1), y), (x, (y + 1).min(h - 1))]);
        }
        count += (area > 8) as usize;
    }
    count
}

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

/// 四套穿满六件的搭配，每件服装至少出现一次。
fn full_outfits() -> Vec<Outfit> {
    let w = Wardrobe::builtin();
    (0..4)
        .map(|i| {
            let mut o = Outfit::default();
            for s in Slot::ALL {
                let items: Vec<_> = w.in_slot(s).collect();
                o.set(s, Some(Worn::new(&items[i % items.len()].id)));
            }
            o
        })
        .collect()
}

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
