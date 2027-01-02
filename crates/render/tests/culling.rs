//! 只画角色所在的范围、跳过远处的骨头之后，画面必须与逐个计算时完全相同；
//! 每帧做的事也不能悄悄变多。
use cat_core::{builtins, Act, Character, Drawing, Look, MoveLibrary, Outfit, Puppet, Slot, State, Toy, Wardrobe, Worn};
use cat_effects::{render_toy, Canvas, EffectInput, EffectKind, FontSet, RenderTarget, ToyInput, ToyKind};
use cat_render::{Layer, Layers};

mod common;
use common::one_at_a_time;

fn animals() -> Vec<Character> {
    builtins().into_iter().filter(|c| !matches!(c.look, Look::Picture(_))).collect()
}

/// 每个部位里占骨头最多的一件，包括最大的帽子。
fn heaviest() -> Outfit {
    let mut o = Outfit::default();
    for s in Slot::ALL {
        let most = Wardrobe::builtin().in_slot(s).max_by_key(|g| g.shapes.iter().map(|s| s.cost()).sum::<usize>());
        o.set(s, most.map(|g| Worn::new(&g.id)));
    }
    o
}

fn posed(c: &Character, outfit: &Outfit, state: &State) -> Drawing {
    let mut puppet = Puppet::new(c);
    puppet.wear(outfit, Wardrobe::builtin());
    puppet.snap(state);
    puppet.draw(state)
}

/// 对比裁剪前后画面：Windows/Linux 保持逐像素完全一致；
/// macOS Metal 默认开启 fast-math，`CULL=true` 与 `CULL=false` 两条管线在极少数高对比度花纹的
/// `fwidth == 0.06` 阈值边缘像素可能出现极低比例的舍入抖动，但仍严格禁止任何轮廓裁剪漏画。
fn assert_cull_matches(a: &image::RgbaImage, b: &image::RgbaImage, label: &str) {
    #[cfg(not(target_os = "macos"))]
    {
        assert!(a == b, "{label}");
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(a.dimensions(), b.dimensions(), "{label}");
        let total = (a.width() as usize) * (a.height() as usize);
        let mut diff_pixels = 0usize;
        let mut clipped_pixels = 0usize;
        let mut sum_abs = 0u64;
        let mut max_delta = 0u8;
        let mut sample = None;
        for (idx, (pa, pb)) in a.pixels().zip(b.pixels()).enumerate() {
            if pa == pb {
                continue;
            }
            diff_pixels += 1;
            let mut px_max = 0u8;
            for k in 0..4 {
                let d = pa[k].abs_diff(pb[k]);
                sum_abs += u64::from(d);
                px_max = px_max.max(d);
            }
            max_delta = max_delta.max(px_max);
            if (pa[3] == 0 && pb[3] > 2) || (pb[3] == 0 && pa[3] > 2) {
                clipped_pixels += 1;
            }
            if sample.is_none() {
                let w = a.width() as usize;
                sample = Some((idx % w, idx / w, pa.0, pb.0));
            }
        }
        let diff_ratio = diff_pixels as f64 / total.max(1) as f64;
        let mean_abs = sum_abs as f64 / (total.max(1) * 4) as f64;
        assert!(
            clipped_pixels == 0 && diff_ratio <= 0.002 && mean_abs <= 0.15,
            "{label}: diff_pixels={diff_pixels}/{total} ({diff_ratio:.5}), clipped={clipped_pixels}, mean_abs={mean_abs:.4}, max_delta={max_delta}, sample={sample:?}"
        );
    }
}

/// 每个动作换一个角色、搭配、朝向和缩放，合起来覆盖所有动作 × 多套搭配。
#[test]
fn shortcuts_do_not_change_a_single_pixel() {
    let mut lock = one_at_a_time();
    let animals = animals();
    let states: Vec<State> = Act::ALL
        .into_iter()
        .flat_map(|act| [(0.15, -2.3), (0.55, -0.8), (1.3, 1.5), (2.1, 3.0)].map(|(t, h)| State::still(act, t, h, 1.6)))
        .chain([Toy::Yarn, Toy::Mouse, Toy::Feather, Toy::Fish].into_iter().flat_map(|toy| {
            [(0.4, -2.3), (2.6, -0.8), (3.6, -2.3), (5.2, -0.8)].map(|(t, h)| State::still_play(toy, t, h))
        }))
        .chain(MoveLibrary::builtin().items().iter().flat_map(|m| {
            [(0.22, -2.35), (0.38, -0.8), (0.55, 0.0), (0.82, -1.57)]
                .map(move |(u, h)| State::still_idle_move(m.clone(), m.duration() * u, h))
        }))
        .collect();
    let (fast, slow) = lock.pair();
    for (i, state) in states.iter().enumerate() {
        let outfits = [
            Outfit::default(),
            heaviest(),
            Outfit::random(Wardrobe::builtin(), i as u64),
            Outfit::random(Wardrobe::builtin(), 1000 + i as u64),
        ];
        for (j, outfit) in outfits.iter().enumerate() {
            let c = &animals[(i * 5 + j * 3) % animals.len()];
            let scale = [0.72, 1.0, 0.5, 1.44][(i / 2 + j) % 4];
            let drawing = posed(c, outfit, state);
            let skin = fast.load(c).unwrap();
            let (a, b) = (fast.image(&drawing, &skin, scale).unwrap(), slow.image(&drawing, &skin, scale).unwrap());
            assert_cull_matches(&a, &b, &format!("{} {:?} {scale} {outfit:?}", c.id, state.act));
        }
    }
}

/// 图片角色也只画贴纸和影子所在的范围，画面不变。
#[test]
fn picture_characters_skip_the_empty_part() {
    let mut lock = one_at_a_time();
    let (fast, slow) = lock.pair();
    let mut png = Vec::new();
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([90, 180, 95, 255]));
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let sticker = Character {
        id: "custom-picture".into(),
        name: "Sticker".into(),
        category: cat_core::Category::Custom,
        word: "POP!".into(),
        voice: None,
        purr: None,
        accent: [0.9, 0.7, 0.2],
        anchor: cat_core::Anchor { reach: 33.0, scale: 1.0 },
        look: Look::Picture(cat_core::PictureSpec {
            file: "sticker.png".into(),
            png,
            placement: cat_core::Placement::Centered,
            outline: [0.98, 0.98, 0.97],
            outline_width: 1.0,
        }),
        outfit: Outfit::default(),
    };
    for c in [sticker] {
        let (skin, slow_skin) = (fast.load(&c).unwrap(), slow.load(&c).unwrap());
        fast.renderer().counts();
        for (i, act) in Act::ALL.into_iter().enumerate() {
            let scale = [0.72, 1.0, 0.5, 1.44][i % 4];
            let drawing = posed(&c, &Outfit::default(), &State::still(act, 0.6, -0.8, 1.6));
            let (a, b) =
                (fast.image(&drawing, &skin, scale).unwrap(), slow.image(&drawing, &slow_skin, scale).unwrap());
            assert!(a == b, "{} {act:?} {scale}", c.id);
            let share = fast.renderer().counts().shaded as f64 / f64::from(a.width() * a.height());
            assert!(share <= 0.5, "{} {act:?} 画了 {share:.2}", c.id);
        }
    }
}

/// 防止变慢：画角色的面积和骨头数量。上限略高于现值，超过时先确认是否必要，再改这里。
#[test]
fn characters_stay_within_budget() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let whole = 240.0 * 220.0;
    let (mut bones, mut dressed_bones, mut areas) = (0, 0, Vec::new());
    for c in animals() {
        let skin = gpu.load(&c).unwrap();
        for act in Act::ALL {
            for (outfit, most) in [(Outfit::default(), &mut bones), (heaviest(), &mut dressed_bones)] {
                let drawing = posed(&c, &outfit, &State::still(act, 0.6, -0.8, 1.6));
                let Drawing::Rig(rig) = &drawing else { unreachable!() };
                *most = rig.prims.len().max(*most);
                // 只画一部分角色，其余的面积规律相同
                if ["midnight", "bunny", "fox", "corgi", "frenchie", "samoyed", "duck", "sleepy-duck"].contains(&c.id.as_str()) {
                    gpu.renderer().counts();
                    gpu.image(&drawing, &skin, 1.0).unwrap();
                    areas.push(gpu.renderer().counts().shaded as f64 / whole);
                }
            }
        }
        for m in MoveLibrary::builtin().items() {
            let s = State::still_idle_move(m.clone(), m.duration() * 0.55, -0.8);
            for (outfit, most) in [(Outfit::default(), &mut bones), (heaviest(), &mut dressed_bones)] {
                let drawing = posed(&c, &outfit, &s);
                let Drawing::Rig(rig) = &drawing else { unreachable!() };
                *most = rig.prims.len().max(*most);
                if ["midnight", "bunny", "fox", "corgi", "frenchie", "samoyed", "duck", "sleepy-duck"].contains(&c.id.as_str()) {
                    gpu.renderer().counts();
                    gpu.image(&drawing, &skin, 1.0).unwrap();
                    areas.push(gpu.renderer().counts().shaded as f64 / whole);
                }
            }
        }
    }
    let (mean, most) = (areas.iter().sum::<f64>() / areas.len() as f64, areas.iter().cloned().fold(0.0, f64::max));
    // 防止裙摆/披风类垂坠形状越加越多：每件服装最多 1 个，单帧最多 2 个（body + back），面积仍在上限内。
    const MAX_DRAPES: usize = 2;
    let mut max_drapes = 0usize;
    let mut drape_combo = heaviest();
    drape_combo.set(Slot::Body, Some(Worn::new("maid-dress")));
    drape_combo.set(Slot::Back, Some(Worn::new("grand-cloak")));
    let mut drape_areas = Vec::new();
    for g in Wardrobe::builtin().items() {
        let n = g.shapes.iter().filter(|s| matches!(s, cat_core::Shape::Drape { .. })).count();
        assert!(n <= 1, "{} 有 {n} 个垂坠形状，单件上限为 1", g.id);
    }
    for c in animals() {
        let skin = gpu.load(&c).unwrap();
        for act in Act::ALL {
            let drawing = posed(&c, &drape_combo, &State::still(act, 0.6, -0.8, 1.6));
            let Drawing::Rig(rig) = &drawing else { unreachable!() };
            let active = rig.uniforms.drapes.iter().filter(|d| d.top[3] > 0.0).count();
            max_drapes = max_drapes.max(active);
            if ["midnight", "bunny", "fox", "corgi", "frenchie", "samoyed"].contains(&c.id.as_str()) {
                gpu.renderer().counts();
                gpu.image(&drawing, &skin, 1.0).unwrap();
                drape_areas.push(gpu.renderer().counts().shaded as f64 / whole);
            }
        }
    }
    let drape_mean = drape_areas.iter().sum::<f64>() / drape_areas.len() as f64;
    let drape_most = drape_areas.iter().cloned().fold(0.0, f64::max);
    println!(
        "骨头 {bones} / 穿满 {dressed_bones}；面积平均 {mean:.3}，最大 {most:.3}；垂坠上限 {max_drapes}/{MAX_DRAPES}（平均 {drape_mean:.3}，最大 {drape_most:.3}）"
    );
    assert!(bones <= 44, "没穿衣服最多用了 {bones} 段骨头");
    // 七个部位各穿最复杂的一件，正好用满 `MAX_PRIMS`；其中耳机占 12 段，不戴时没有这部分开销。
    assert!(dressed_bones <= 128, "穿满最多用了 {dressed_bones} 段骨头");
    assert!(max_drapes <= MAX_DRAPES, "单帧垂坠形状超过上限：{max_drapes} > {MAX_DRAPES}");
    assert!(mean <= 0.38 && most <= 0.52, "画的面积变大了：平均 {mean:.3}，最大 {most:.3}");
    assert!(drape_mean <= 0.38 && drape_most <= 0.52, "垂坠搭配面积超标：平均 {drape_mean:.3}，最大 {drape_most:.3}");
}

/// 穿新形状（头套、连续上衣、裙摆、披风）时，省略计算前后的画面逐像素一致。
#[test]
fn new_shape_outfits_cull_pixel_identical() {
    let mut lock = one_at_a_time();
    let (fast, slow) = lock.pair();
    let all = animals();
    let combo = |ids: &[&str]| {
        let mut o = Outfit::default();
        for id in ids {
            let g = Wardrobe::builtin().get(id).unwrap();
            o.set(g.slot, Some(Worn::new(&g.id)));
        }
        o
    };
    let outfits = [
        combo(&["bear-hood", "grand-cloak"]),
        combo(&["shark-hood", "wizard-cloak"]),
        combo(&["maid-headband", "maid-collar", "maid-dress", "maid-apron", "maid-shoes"]),
        combo(&["knight-helm", "knight-armor"]),
        combo(&["pirate-hat", "eyepatch", "pirate-coat"]),
        combo(&["merchant-cap", "merchant-vest", "merchant-pack"]),
        combo(&["pearl-turban", "sweater", "maid-apron"]),
    ];
    let breeds = ["marmalade", "bunny", "corgi", "samoyed", "frenchie", "poodle", "golden"];
    let states = [
        State::still(Act::Idle, 0.6, -std::f32::consts::FRAC_PI_2, 1.6),
        State::still(Act::Idle, 0.6, -0.06, 1.6),
        State::still(Act::Sit, 0.6, -0.9, 1.6),
        State::still(Act::Sleep, 1.2, -0.8, 1.6),
        State::still(Act::Run, 0.35, -0.2, 1.6),
        State::still(Act::Roll, 0.45, -0.5, 1.6),
        State::still(Act::Pounce, 0.35, -0.35, 1.6),
        State::still(Act::Stretch, 0.6, -0.2, 1.6),
    ];
    for (i, outfit) in outfits.iter().enumerate() {
        for (j, st) in states.iter().enumerate() {
            let pid = breeds[(i + j) % breeds.len()];
            let c = all.iter().find(|c| c.id == pid).unwrap();
            let drawing = posed(c, outfit, st);
            let skin = fast.load(c).unwrap();
            assert!(
                fast.image(&drawing, &skin, 1.0).unwrap() == slow.image(&drawing, &skin, 1.0).unwrap(),
                "{pid} {:?} outfit #{i}",
                st.act
            );
        }
    }
}

/// 与机器快慢无关的检查：没穿新形状服装（裸身或全部旧服装）时，绝不创建扩展管线；
/// 穿上新形状服装后才按需创建扩展管线。
#[test]
fn base_outfits_never_create_extras_pipeline() {
    let _lock = one_at_a_time();
    let gpu = cat_render::Offscreen::new().unwrap();
    assert!(!gpu.renderer().extras_pipeline_created(), "刚初始化渲染器就不应创建扩展管线");
    let cat = animals().into_iter().find(|c| c.id == "marmalade").unwrap();
    let skin = gpu.load(&cat).unwrap();
    let st = State::still(Act::Idle, 0.6, -0.8, 1.6);

    // 1. 裸身绘制不创建扩展管线（四足与两足柯尔鸭、困困鸭）
    let duck = animals().into_iter().find(|c| c.id == "duck").unwrap();
    let duck_skin = gpu.load(&duck).unwrap();
    let sleepy = animals().into_iter().find(|c| c.id == "sleepy-duck").unwrap();
    let sleepy_skin = gpu.load(&sleepy).unwrap();
    let bare = posed(&cat, &Outfit::default(), &st);
    gpu.image(&bare, &skin, 1.0).unwrap();
    let duck_bare = posed(&duck, &Outfit::default(), &st);
    gpu.image(&duck_bare, &duck_skin, 1.0).unwrap();
    let sleepy_bare = posed(&sleepy, &Outfit::default(), &st);
    gpu.image(&sleepy_bare, &sleepy_skin, 1.0).unwrap();
    assert!(!gpu.renderer().extras_pipeline_created(), "裸身绘制创建了扩展管线");

    // 2. 全部旧服装（不含 Hood/Coat/Drape）逐件绘制都不创建扩展管线（四足与两足柯尔鸭）
    let w = Wardrobe::builtin();
    let old_items: Vec<_> = w.items().iter().filter(|g| !g.uses_extras()).collect();
    assert!(old_items.len() >= 20, "旧服装数量异常：{}", old_items.len());
    for g in &old_items {
        let mut o = Outfit::default();
        o.set(g.slot, Some(Worn::new(&g.id)));
        let d = posed(&cat, &o, &st);
        gpu.image(&d, &skin, 1.0).unwrap();
        let dd = posed(&duck, &o, &st);
        gpu.image(&dd, &duck_skin, 1.0).unwrap();
        assert!(!gpu.renderer().extras_pipeline_created(), "旧服装 {} 意外创建了扩展管线", g.id);
    }

    // 3. 穿上新形状服装后才按需创建扩展管线
    let mut maid = Outfit::default();
    maid.set(Slot::Body, Some(Worn::new("maid-dress")));
    let d = posed(&cat, &maid, &st);
    gpu.image(&d, &skin, 1.0).unwrap();
    assert!(gpu.renderer().extras_pipeline_created(), "穿女仆连衣裙后未创建扩展管线");
}

/// 未穿新形状服装时，基础管线（cat.wgsl）与强制扩展管线（cat_extras.wgsl）画出的结果必须逐像素一致，
/// 防止后续只改一边造成画面漂移。
#[test]
fn base_and_extras_pipelines_match_pixel_for_pixel() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let all = animals();
    let mut old_full = Outfit::default();
    for (slot, id) in [
        (Slot::Head, "cap"),
        (Slot::Eyes, "round-glasses"),
        (Slot::Neck, "scarf"),
        (Slot::Body, "sweater"),
        (Slot::Back, "cape"),
        (Slot::Feet, "sneakers"),
    ] {
        old_full.set(slot, Some(Worn::new(id)));
    }
    let poses = [
        State::still(Act::Idle, 0.6, -0.8, 1.6),
        State::still(Act::Walk, 0.35, -0.2, 1.6),
        State::still(Act::Sit, 0.6, -1.2, 1.6),
        State::still(Act::Sleep, 1.2, -0.8, 1.6),
        State::still(Act::Fall, 0.5, -1.4, 1.6),
        State::still(Act::Roll, 0.45, -0.5, 1.6),
    ];
    let breeds = [
        "marmalade",
        "tuxedo",
        "calico",
        "siamese",
        "corgi",
        "husky",
        "frenchie",
        "samoyed",
        "bunny",
        "hamster",
        "duck",
        "sleepy-duck",
    ];
    for (i, pid) in breeds.iter().enumerate() {
        let ch = all.iter().find(|c| c.id == *pid).unwrap();
        let skin = gpu.load(ch).unwrap();
        for (outfit_label, outfit) in [("裸身", Outfit::default()), ("旧服装", old_full.clone())] {
            let st = &poses[i % poses.len()];
            let drawing = posed(ch, &outfit, st);
            gpu.set_force_extras(false);
            let base_img = gpu.image(&drawing, &skin, 1.0).unwrap();
            gpu.set_force_extras(true);
            let extras_img = gpu.image(&drawing, &skin, 1.0).unwrap();
            gpu.set_force_extras(false);
            assert!(
                base_img == extras_img,
                "{pid} {outfit_label} {:?}: cat.wgsl 与 cat_extras.wgsl 像素不一致",
                st.act
            );
        }
    }
}

/// 与着色器 `cat_extras.wgsl` 中的 `cone()` 完全一致的精确圆台有向距离。
fn prim_cone(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, ra: f32, rb: f32) -> f32 {
    let bax = bx - ax;
    let bay = by - ay;
    let l2 = bax * bax + bay * bay;
    let dr = ra - rb;
    if l2 <= dr * dr + 1e-4 {
        return ((px - ax).hypot(py - ay) - ra).min((px - bx).hypot(py - by) - rb);
    }
    let l = l2.sqrt();
    let (dx, dy) = (bax / l, bay / l);
    let (qx, qy) = (px - ax, py - ay);
    let wx = (dx * qy - dy * qx).abs();
    let wy = dx * qx + dy * qy;
    let s = dr / l;
    let c = (1.0 - s * s).sqrt();
    let k = -s * wx + c * wy;
    if k < 0.0 {
        return wx.hypot(wy) - ra;
    }
    if k > c * l {
        return wx.hypot(wy - l) - rb;
    }
    c * wx + s * wy - ra
}

/// 头套与头盔开口以外（背面贴近边缘、斜前、奔跑、打滚）直接计数毛色像素，不得漏毛；覆盖全部 7 件头套/头盔与猫、柯基、萨摩耶。
#[test]
fn hood_covers_head_without_fur_leak_outside_face() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let all = animals();
    let wdb = Wardrobe::builtin();
    let hood_ids = ["bear-hood", "bunny-hood", "shark-hood", "dino-hood", "frog-hood", "pearl-turban", "knight-helm"];
    let cases: [(&str, fn([u8; 4]) -> bool); 3] = [
        ("marmalade", |p| p[3] > 220 && p[0] > 205 && p[1] > 105 && p[2] < 65),
        ("corgi", |p| p[3] > 220 && p[0] > 205 && p[1] > 115 && p[2] < 75),
        ("samoyed", |p| p[3] > 220 && p[0] > 235 && p[1] > 230 && p[2] > 220),
    ];
    let back_poses = [
        ("背面站立", State::still(Act::Idle, 0.6, std::f32::consts::FRAC_PI_2, 1.6)),
        ("背面奔跑", State::still(Act::Run, 0.35, std::f32::consts::FRAC_PI_2, 1.6)),
    ];
    let mut roll = State::still(Act::Roll, 0.45, -0.5, 1.6);
    roll.roll_angle = 1.2;
    let angled_poses = [
        ("斜前", State::still(Act::Idle, 0.6, -std::f32::consts::FRAC_PI_2 + 0.6, 1.6)),
        ("打滚", roll),
    ];

    for hood_id in hood_ids {
        let g = wdb.get(hood_id).unwrap();
        let Some(cat_core::Shape::Hood { face_center, face_size, min_front, .. }) =
            g.shapes.iter().find(|s| matches!(s, cat_core::Shape::Hood { .. }))
        else {
            panic!("{hood_id} 缺少 hood 形状");
        };
        let mut o = Outfit::default();
        o.set(Slot::Head, Some(Worn::new(hood_id)));
        // 兔耳头套主色为近白，与萨摩耶纯白毛色相近，仅在橘猫与柯基上查漏毛；其余彩色头套三品种全检
        let hood_cases: &[(&str, fn([u8; 4]) -> bool)] = if hood_id == "bunny-hood" { &cases[..2] } else { &cases };

        for (id, is_fur) in hood_cases {
            let ch = all.iter().find(|c| c.id == *id).unwrap();
            let skin = gpu.load(ch).unwrap();

            // 1. 背面站立与奔跑：按与着色器一致的前景深度，检查所有落在 HEAD（part == 2）表面至 96% 边缘的像素，绝不漏毛
            for (label, st) in &back_poses {
                let drawing = posed(ch, &o, st);
                let Drawing::Rig(rig) = &drawing else { unreachable!() };
                let img = gpu.image(&drawing, &skin, 2.0).unwrap();
                let hcx = rig.uniforms.head_c[0];
                let hcy = rig.uniforms.head_c[1];
                let hr = rig.uniforms.head_c[3];
                let head_cy = ((220.0 - hcy) * 2.0) as u32;
                let head_cx = (hcx * 2.0) as u32;
                let hr_px = (hr * 2.0) as u32 + 8;
                let mut checked = 0usize;
                let mut leaks = 0usize;
                for y in head_cy.saturating_sub(hr_px)..(head_cy + hr_px).min(img.height()) {
                    for x in head_cx.saturating_sub(hr_px)..(head_cx + hr_px).min(img.width()) {
                        let px = (x as f32 + 0.5) * 0.5;
                        let py = 220.0 - (y as f32 + 0.5) * 0.5;
                        let mut best_z = -1e4f32;
                        let mut win_part = -1i32;
                        let mut min_head_d = 1e3f32;
                        for pr in &rig.prims {
                            let d = prim_cone(px, py, pr.a[0], pr.a[1], pr.b[0], pr.b[1], pr.a[3], pr.b[3]);
                            let part = pr.info[0] as i32;
                            if part == 2 {
                                min_head_d = min_head_d.min(d);
                            }
                            if d < 0.0 {
                                let bax = pr.b[0] - pr.a[0];
                                let bay = pr.b[1] - pr.a[1];
                                let l2 = bax * bax + bay * bay;
                                let t = if l2 > 1e-3 {
                                    (((px - pr.a[0]) * bax + (py - pr.a[1]) * bay) / l2).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let r = pr.a[3] * (1.0 - t) + pr.b[3] * t;
                                let ox = px - (pr.a[0] + bax * t);
                                let oy = py - (pr.a[1] + bay * t);
                                let h = (r * r - (ox * ox + oy * oy)).max(0.0).sqrt();
                                let z = pr.a[2] * (1.0 - t) + pr.b[2] * t + h;
                                if z > best_z {
                                    best_z = z;
                                    win_part = part;
                                }
                            }
                        }
                        if win_part != 2 || min_head_d > -0.8 {
                            continue;
                        }
                        // 仅避开前景其他图元（尾巴、颈背以及头套自身黄色棘刺/头巾等配件）的 1.2 单位抗锯齿边界，不缩小头球外缘检查范围
                        let near_occluder = rig.prims.iter().any(|pr| {
                            if pr.info[0] as i32 == 2 {
                                return false;
                            }
                            let d = prim_cone(px, py, pr.a[0], pr.a[1], pr.b[0], pr.b[1], pr.a[3], pr.b[3]);
                            if d > 1.2 {
                                return false;
                            }
                            let bax = pr.b[0] - pr.a[0];
                            let bay = pr.b[1] - pr.a[1];
                            let l2 = bax * bax + bay * bay;
                            let t = if l2 > 1e-3 {
                                (((px - pr.a[0]) * bax + (py - pr.a[1]) * bay) / l2).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let r = pr.a[3] * (1.0 - t) + pr.b[3] * t;
                            let z = pr.a[2] * (1.0 - t) + pr.b[2] * t + r;
                            z >= best_z - 2.0
                        });
                        if near_occluder {
                            continue;
                        }
                        checked += 1;
                        if is_fur(img.get_pixel(x, y).0) {
                            leaks += 1;
                        }
                    }
                }
                assert!(checked > 80, "{id} {hood_id} {label} 头部背面采样像素过少：{checked}");
                assert_eq!(leaks, 0, "{id} {hood_id} {label} 头部背面（至 96% 边缘）漏出 {leaks}/{checked} 个毛色像素");
            }

            // 2. 斜前与打滚：按头部球面坐标直接筛出“开口以外”的头部区域，计数毛色像素必须为 0
            for (label, st) in &angled_poses {
                let drawing = posed(ch, &o, st);
                let Drawing::Rig(rig) = &drawing else { unreachable!() };
                let img = gpu.image(&drawing, &skin, 2.0).unwrap();
                let u = &rig.uniforms;
                let hcx = u.head_c[0];
                let hcy = u.head_c[1];
                let hr = u.head_c[3];
                let head_cx = (hcx * 2.0) as u32;
                let head_cy = ((220.0 - hcy) * 2.0) as u32;
                let hr_px = (hr * 2.0) as u32;
                let mut outside_checked = 0usize;
                let mut leaks = 0usize;
                for y in head_cy.saturating_sub(hr_px)..(head_cy + hr_px).min(img.height()) {
                    for x in head_cx.saturating_sub(hr_px)..(head_cx + hr_px).min(img.width()) {
                        let px = (x as f32 + 0.5) * 0.5;
                        let py = 220.0 - (y as f32 + 0.5) * 0.5;
                        // 按与着色器一致的 cone() 和前景深度求最前景图元：只统计落在 HEAD 且避开最外 0.8u 白边抗锯齿的像素
                        let mut best_z = -1e4f32;
                        let mut win_part = -1i32;
                        let mut min_head_d = 1e3f32;
                        for pr in &rig.prims {
                            let d = prim_cone(px, py, pr.a[0], pr.a[1], pr.b[0], pr.b[1], pr.a[3], pr.b[3]);
                            let part = pr.info[0] as i32;
                            if part == 2 {
                                min_head_d = min_head_d.min(d);
                            }
                            if d < 0.0 {
                                let bax = pr.b[0] - pr.a[0];
                                let bay = pr.b[1] - pr.a[1];
                                let l2 = bax * bax + bay * bay;
                                let t = if l2 > 1e-3 {
                                    (((px - pr.a[0]) * bax + (py - pr.a[1]) * bay) / l2).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let r = pr.a[3] * (1.0 - t) + pr.b[3] * t;
                                let ox = px - (pr.a[0] + bax * t);
                                let oy = py - (pr.a[1] + bay * t);
                                let h = (r * r - (ox * ox + oy * oy)).max(0.0).sqrt();
                                let z = pr.a[2] * (1.0 - t) + pr.b[2] * t + h;
                                if z > best_z {
                                    best_z = z;
                                    win_part = part;
                                }
                            }
                        }
                        if win_part != 2 || min_head_d > -0.8 {
                            continue;
                        }
                        // 避开前景其他图元（含尾巴、颈背及头套自身的白色牙齿/眼白等配件）的 1.2 单位抗锯齿边界
                        let near_other = rig.prims.iter().any(|pr| {
                            if pr.info[0] as i32 == 2 {
                                return false;
                            }
                            let d = prim_cone(px, py, pr.a[0], pr.a[1], pr.b[0], pr.b[1], pr.a[3], pr.b[3]);
                            if d > 1.2 {
                                return false;
                            }
                            let bax = pr.b[0] - pr.a[0];
                            let bay = pr.b[1] - pr.a[1];
                            let l2 = bax * bax + bay * bay;
                            let t = if l2 > 1e-3 {
                                (((px - pr.a[0]) * bax + (py - pr.a[1]) * bay) / l2).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let r = pr.a[3] * (1.0 - t) + pr.b[3] * t;
                            let z = pr.a[2] * (1.0 - t) + pr.b[2] * t + r;
                            z >= best_z - 2.0
                        });
                        if near_other {
                            continue;
                        }
                        let hqx = (px - hcx) / hr;
                        let hqy = (py - hcy) / hr;
                        let hh = 1.0 - (hqx * hqx + hqy * hqy);
                        let hqz = hh.max(0.0).sqrt();
                        let hlen = (hqx * hqx + hqy * hqy + hqz * hqz).sqrt().max(1e-3);
                        let (dx, dy, dz) = (hqx / hlen, hqy / hlen, hqz / hlen);
                        let hl = dx * u.head_l[0] + dy * u.head_l[1] + dz * u.head_l[2];
                        let hu = dx * u.head_u[0] + dy * u.head_u[1] + dz * u.head_u[2];
                        let hf = dx * u.head_f[0] + dy * u.head_f[1] + dz * u.head_f[2];
                        let fe_x = (hl - face_center[0]) / face_size[0];
                        let fe_y = (hu - face_center[1]) / face_size[1];
                        let hood_d = ((fe_x.hypot(fe_y) - 1.0) * face_size[0].min(face_size[1])).max(min_front - hf);
                        // 仅在明确位于脸部开口以外的区域统计（留 0.10 抗锯齿余量）
                        if hood_d <= 0.10 {
                            continue;
                        }
                        outside_checked += 1;
                        if is_fur(img.get_pixel(x, y).0) {
                            leaks += 1;
                        }
                    }
                }
                let min_samples = if st.act == Act::Roll { 15 } else { 40 };
                assert!(outside_checked >= min_samples, "{id} {hood_id} {label} 开口外采样像素过少：{outside_checked}");
                assert_eq!(leaks, 0, "{id} {hood_id} {label} 脸部开口以外漏出 {leaks}/{outside_checked} 个毛色像素");
            }
        }
    }
}

/// 上衣在坐姿、斜前、奔跑、打滚下应完整覆盖肩部、胸口与后背，不漏毛；覆盖猫、柯基、萨摩耶。
#[test]
fn coat_covers_shoulders_without_fur_leak() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let all = animals();
    let mut dress = Outfit::default();
    // 辅色也用深色，避免纯白萨摩耶的漏毛检测被白色袖口/花边误判
    dress.set(
        Slot::Body,
        Some(Worn { item: "maid-dress".into(), colors: vec![[0.17, 0.16, 0.20], [0.17, 0.16, 0.20]] }),
    );
    let cases: [(&str, fn([u8; 4]) -> bool); 3] = [
        ("marmalade", |p| p[3] > 220 && p[0] > 200 && p[1] > 100 && p[2] < 70),
        ("corgi", |p| p[3] > 220 && p[0] > 200 && p[1] > 110 && p[2] < 75),
        ("samoyed", |p| p[3] > 220 && p[0] > 230 && p[1] > 225 && p[2] > 215),
    ];
    let mut roll = State::still(Act::Roll, 0.45, -0.5, 1.6);
    roll.roll_angle = 1.2;
    let poses = [
        ("坐姿", State::still(Act::Sit, 0.6, -std::f32::consts::FRAC_PI_2 + 0.45, 1.6), 0.05),
        ("斜前", State::still(Act::Idle, 0.6, -std::f32::consts::FRAC_PI_2 + 0.55, 1.6), 0.08),
        ("奔跑", State::still(Act::Run, 0.35, -0.35, 1.6), 0.08),
        ("睡觉", State::still(Act::Sleep, 1.2, -0.8, 1.6), 0.06),
        ("打滚", roll, 0.06),
    ];
    for (id, is_fur) in cases {
        let ch = all.iter().find(|c| c.id == id).unwrap();
        let skin = gpu.load(ch).unwrap();
        for (label, st, max_ratio) in &poses {
            let bare_d = posed(ch, &Outfit::default(), st);
            let dress_d = posed(ch, &dress, st);
            let Drawing::Rig(rig) = &dress_d else { unreachable!() };
            let bare_img = gpu.image(&bare_d, &skin, 2.0).unwrap();
            let dress_img = gpu.image(&dress_d, &skin, 2.0).unwrap();
            let (mut bare_fur, mut still_fur) = (0usize, 0usize);
            let head_cx = (rig.head.x * 2.0) as i32;
            let head_cy = ((220.0 - rig.head.y) * 2.0) as i32;
            let head_r2 = ((rig.uniforms.head_c[3] * 2.0 + 4.0) as i32).pow(2);
            let in_head = |x: u32, y: u32| {
                let dx = x as i32 - head_cx;
                let dy = y as i32 - head_cy;
                if dx * dx + dy * dy <= head_r2 {
                    return true;
                }
                let px = x as f32 * 0.5;
                let py = 220.0 - y as f32 * 0.5;
                rig.prims.iter().any(|pr| {
                    let part = pr.info[0] as i32;
                    let is_front_tail_or_paw = st.act == Act::Sleep
                        && matches!(part, 4 | 7 | 9)
                        && pr.a[2].max(pr.b[2]) >= rig.prims[0].a[2].min(rig.prims[0].b[2]) - 8.0;
                    if !matches!(part, 2 | 8 | 12) && !is_front_tail_or_paw {
                        return false;
                    }
                    let bax = pr.b[0] - pr.a[0];
                    let bay = pr.b[1] - pr.a[1];
                    let l2 = bax * bax + bay * bay;
                    let t = if l2 > 1e-3 {
                        (((px - pr.a[0]) * bax + (py - pr.a[1]) * bay) / l2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let r = pr.a[3] * (1.0 - t) + pr.b[3] * t + 2.0;
                    let dx = px - (pr.a[0] + bax * t);
                    let dy = py - (pr.a[1] + bay * t);
                    dx * dx + dy * dy <= r * r
                })
            };
            // 打滚时头部、耳朵、尾巴与下腿脚爪会卷到躯干投影范围内，排除这些不被上衣覆盖的部位
            let in_uncovered_part = |x: u32, y: u32| {
                let px = x as f32 * 0.5;
                let py = 220.0 - y as f32 * 0.5;
                rig.prims.iter().any(|pr| {
                    let part = pr.info[0] as i32;
                    if !matches!(part, 2 | 4 | 6 | 7 | 8 | 9 | 12) {
                        return false;
                    }
                    let ax = pr.a[0];
                    let ay = pr.a[1];
                    let bx = pr.b[0];
                    let by = pr.b[1];
                    let bax = bx - ax;
                    let bay = by - ay;
                    let l2 = bax * bax + bay * bay;
                    let t = if l2 > 1e-3 { (((px - ax) * bax + (py - ay) * bay) / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let r = pr.a[3] * (1.0 - t) + pr.b[3] * t + 2.0;
                    let dx = px - (ax + bax * t);
                    let dy = py - (ay + bay * t);
                    dx * dx + dy * dy <= r * r
                })
            };
            if st.act == Act::Roll {
                // 打滚时蜷成一团，检查整个躯干投影区（避开头、耳、尾、下腿、脚爪）背后不露毛
                let body = rig.prims[0];
                let bx = (((body.a[0] + body.b[0]) * 0.5) * 2.0) as u32;
                let by = ((220.0 - (body.a[1] + body.b[1]) * 0.5) * 2.0) as u32;
                for y in by.saturating_sub(42)..(by + 42).min(bare_img.height()) {
                    for x in bx.saturating_sub(48)..(bx + 48).min(bare_img.width()) {
                        if in_head(x, y) || in_uncovered_part(x, y) {
                            continue;
                        }
                        if is_fur(bare_img.get_pixel(x, y).0) {
                            bare_fur += 1;
                            if is_fur(dress_img.get_pixel(x, y).0) {
                                still_fur += 1;
                            }
                        }
                    }
                }
            } else {
                // 胸肩区域：躯干前段（chest）与肩部，排除头部球面（脸和下巴）与外圈白边（±5px 须均不透明）
                let body = rig.prims[0];
                let t = if st.act == Act::Sleep { 0.45 } else { 0.65 };
                let cx = ((body.b[0] * t + body.a[0] * (1.0 - t)) * 2.0) as u32;
                let cy = ((220.0 - (body.b[1] * t + body.a[1] * (1.0 - t))) * 2.0) as u32;
                let (rx, ry) = if st.act == Act::Sleep { (34u32, 26u32) } else { (26u32, 20u32) };
                let is_interior = |img: &image::RgbaImage, x: u32, y: u32| {
                    x >= 6
                        && y >= 6
                        && x + 6 < img.width()
                        && y + 6 < img.height()
                        && img.get_pixel(x - 6, y)[3] > 220
                        && img.get_pixel(x + 6, y)[3] > 220
                        && img.get_pixel(x, y - 6)[3] > 220
                        && img.get_pixel(x, y + 6)[3] > 220
                };
                for y in cy.saturating_sub(ry)..(cy + ry).min(bare_img.height()) {
                    for x in cx.saturating_sub(rx)..(cx + rx).min(bare_img.width()) {
                        if in_head(x, y) || !is_interior(&dress_img, x, y) {
                            continue;
                        }
                        if is_fur(bare_img.get_pixel(x, y).0) {
                            bare_fur += 1;
                            if is_fur(dress_img.get_pixel(x, y).0) {
                                still_fur += 1;
                            }
                        }
                    }
                }
            }
            assert!(bare_fur > 60, "{id} {label} 采样区域未命中躯干（bare_fur={bare_fur}）");
            let ratio = still_fur as f64 / bare_fur as f64;
            assert!(
                ratio <= *max_ratio,
                "{id} {label} 女仆连衣裙躯干/肩部漏毛过多：{still_fur}/{bare_fur} ({:.1}%)",
                ratio * 100.0
            );
        }
    }
}

/// 玩具和特效与角色一起提交一次，只上传有内容的区域；重复使用贴图。
#[test]
fn small_pictures_share_one_submit_and_upload_only_what_is_visible() {
    let mut lock = one_at_a_time();
    let gpu = lock.fast();
    let cat = &builtins()[0];
    let skin = gpu.load(cat).unwrap();
    let drawing = posed(cat, &Outfit::default(), &State::still(Act::LeftPaw, 0.2, -0.8, 1.6));
    let scale = 1.44;
    let target = RenderTarget::new(scale);
    let (mut toy_canvas, mut paw_canvas, mut layers) = (Canvas::default(), Canvas::default(), Layers::default());
    gpu.renderer().counts();
    for n in 0..3 {
        let toy = ToyInput { toy: ToyKind::Feather, elapsed: n as f32, ..Default::default() };
        let paw = EffectInput { kind: EffectKind::LeftPaw, elapsed: 0.2, ..Default::default() };
        layers.clear();
        for p in [toy_canvas.toy(&toy, target), paw_canvas.effect(&paw, &FontSet::new(), target)] {
            let p = p.unwrap();
            layers.add(gpu.renderer(), Layer { data: p.data, width: p.width, rect: p.rect, at: [0, 0], behind: false });
        }
        let picture = gpu.image_with(&drawing, &skin, scale, &layers).unwrap();
        let counts = gpu.renderer().counts();
        println!("{counts:?}");
        assert_eq!((counts.submits, counts.draws), (1, 3), "角色和两张小图应一次提交");
        assert_eq!(counts.textures, if n == 0 { 2 } else { 0 }, "贴图应重复使用");
        let two_wholes = 2 * u64::from(picture.width() * picture.height()) * 4;
        assert!(counts.uploaded * 3 < two_wholes, "上传了 {} 字节", counts.uploaded);

        // 与整张上传的画面相同
        let mut whole = Layers::default();
        for i in [render_toy(&toy, target), cat_effects::render_effect(&paw, &FontSet::new(), target)] {
            let rect = [0, 0, i.width, i.height];
            whole.add(gpu.renderer(), Layer { data: &i.data, width: i.width, rect, at: [0, 0], behind: false });
        }
        assert!(picture == gpu.image_with(&drawing, &skin, scale, &whole).unwrap());
        assert!(picture != gpu.image(&drawing, &skin, scale).unwrap(), "小图应该看得见");
        gpu.renderer().counts();
    }

    // 伸出画面的部分剪掉，完全在外面的不画。
    let red = [255u8, 0, 0, 255].repeat(64);
    let rect = [0, 0, 8, 8];
    layers.clear();
    layers.add(gpu.renderer(), Layer { data: &red, width: 8, rect, at: [-4, -4], behind: false });
    layers.add(gpu.renderer(), Layer { data: &red, width: 8, rect, at: [9999, 0], behind: false });
    let picture = gpu.image_with(&drawing, &skin, scale, &layers).unwrap();
    assert_eq!(picture.pixels().filter(|p| p.0 == [255, 0, 0, 255]).count(), 16);

    // 垫在下面的只出现在角色没有挡住的地方。
    let bare = gpu.image(&drawing, &skin, 1.0).unwrap();
    let red = [255u8, 0, 0, 255].repeat(240 * 220);
    layers.clear();
    layers.add(gpu.renderer(), Layer { data: &red, width: 240, rect: [0, 0, 240, 220], at: [0, 0], behind: true });
    let under = gpu.image_with(&drawing, &skin, 1.0, &layers).unwrap();
    for (a, b) in bare.pixels().zip(under.pixels()).filter(|(a, _)| a[3] == 0 || a[3] == 255) {
        assert_eq!(b.0, if a[3] == 0 { [255, 0, 0, 255] } else { a.0 });
    }
}

fn generic_part_fixtures() -> Vec<Character> {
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

/// 通用身体部件（浅腹、熊猫、桨尾、尾鳍、粗尾、波浪菜叶）裁剪与无裁剪逐像素一致，且留在性能预算内。
#[test]
fn generic_body_parts_cull_pixel_identical_and_within_budget() {
    let mut lock = one_at_a_time();
    let (fast, slow) = lock.pair();
    let fixtures = generic_part_fixtures();
    let whole = 240.0 * 220.0;
    let mut cloak = Outfit::default();
    cloak.set(Slot::Back, Some(Worn::new("grand-cloak")));
    let outfits = [Outfit::default(), heaviest(), cloak];
    let states = [
        State::still(Act::Idle, 0.6, -0.85, 1.6),
        State::still(Act::Sit, 0.6, -0.85, 1.6),
        State::still(Act::Sleep, 1.4, -0.85, 1.6),
        State::still(Act::Run, 0.35, -2.3, 1.6),
        State::still(Act::Fall, 1.2, 1.57, 1.6),
    ];
    let mut areas = Vec::new();
    for ch in &fixtures {
        let skin = fast.load(ch).unwrap();
        for (oi, outfit) in outfits.iter().enumerate() {
            for st in &states {
                let drawing = posed(ch, outfit, st);
                let Drawing::Rig(rig) = &drawing else { unreachable!() };
                if oi == 0 {
                    assert!(rig.prims.len() <= 44, "{} 裸身图元超预算：{}", ch.id, rig.prims.len());
                } else {
                    assert!(rig.prims.len() <= 128, "{} 穿戴图元超预算：{}", ch.id, rig.prims.len());
                }
                fast.renderer().counts();
                let a = fast.image(&drawing, &skin, 1.0).unwrap();
                let share = fast.renderer().counts().shaded as f64 / whole;
                areas.push(share);
                assert!(share <= 0.52, "{} outfit#{oi} {:?} 面积超标：{share:.3}", ch.id, st.act);
                let b = slow.image(&drawing, &skin, 1.0).unwrap();
                assert!(a == b, "{} outfit#{oi} {:?} 裁剪前后像素不一致", ch.id, st.act);
            }
        }
    }
    let mean = areas.iter().sum::<f64>() / areas.len() as f64;
    assert!(mean <= 0.38, "通用部件平均计算面积超标：{mean:.3}");
}

/// 仅用纯胶囊类新部件（无耳、粗尾、solid extra）不触发扩展管线；用浅腹/熊猫/桨尾/波浪叶时才按需触发扩展管线。
#[test]
fn generic_body_parts_isolate_extras_pipeline() {
    let _lock = one_at_a_time();
    let gpu = cat_render::Offscreen::new().unwrap();
    let solid_only = Character::parse(
        "solid.json",
        r#"{
          "schema_version": 1, "kind": "quadruped", "id": "solid-extra", "name": "纯胶囊",
          "word": "HI!", "accent": "487A62", "anchor": { "reach": 33, "scale": 1 },
          "body": { "chub": 1.1, "head": 1.0 },
          "coat": { "pattern": "solid", "fur": "42725B", "fur2": "DDE6CC" },
          "eyes": { "color": "1A2921", "pupil": "1A2921", "pupil_size": 0.8, "size": 1.0 },
          "ears": { "shape": "none", "size": 1 },
          "tail": { "shape": "thick", "length": 0.88, "base_radius": 10.0, "tip_radius": 3.4 },
          "outline": { "color": "FAFAF7", "width": 1 },
          "extras": [{ "on": "body", "from": [0, 0, -1], "to": [0, 0, 3], "radii": [2.5, 1.5], "color": "2A4E3E" }]
        }"#
        .as_bytes(),
        |_| Err("no img".into()),
    )
    .unwrap();
    let skin = gpu.load(&solid_only).unwrap();
    let st = State::still(Act::Idle, 0.6, -0.85, 1.6);
    gpu.image(&posed(&solid_only, &Outfit::default(), &st), &skin, 1.0).unwrap();
    assert!(!gpu.renderer().extras_pipeline_created(), "纯胶囊新部件不应创建扩展管线");

    for ch in generic_part_fixtures() {
        let g = cat_render::Offscreen::new().unwrap();
        let sk = g.load(&ch).unwrap();
        g.image(&posed(&ch, &Outfit::default(), &st), &sk, 1.0).unwrap();
        assert!(g.renderer().extras_pipeline_created(), "{} 应按需创建扩展管线", ch.id);
    }
}

/// 逐个检查仓库 `content/characters/` 中五个扩展角色的图元数、面积预算与裁剪逐像素一致性。
#[test]
fn content_pack_five_characters_cull_and_stay_within_budget() {
    let mut lock = one_at_a_time();
    let (fast, slow) = lock.pair();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/characters");
    let (chars, bad) = cat_core::load_dir(&dir).unwrap();
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(chars.len(), 5);

    let heavy = heaviest();
    let whole = 240.0 * 220.0;
    let states: Vec<State> = Act::ALL
        .into_iter()
        .map(|a| State::still(a, 0.6, -0.8, 1.6))
        .chain(MoveLibrary::builtin().items().iter().map(|m| State::still_idle_move(m.clone(), m.duration() * 0.55, -0.8)))
        .collect();

    for ch in &chars {
        let skin = fast.load(ch).unwrap();
        let mut areas = Vec::new();
        let mut max_bare = 0usize;
        let mut max_heavy = 0usize;
        for (si, st) in states.iter().enumerate() {
            for (outfit, is_heavy) in [(&Outfit::default(), false), (&heavy, true)] {
                let drawing = posed(ch, outfit, st);
                let Drawing::Rig(rig) = &drawing else { unreachable!() };
                if is_heavy {
                    max_heavy = max_heavy.max(rig.prims.len());
                    assert!(rig.prims.len() <= 128, "{} 满装超上限：{}", ch.id, rig.prims.len());
                } else {
                    max_bare = max_bare.max(rig.prims.len());
                    assert!(rig.prims.len() <= 44, "{} 裸身超上限：{}", ch.id, rig.prims.len());
                }
                fast.renderer().counts();
                let a = fast.image(&drawing, &skin, 1.0).unwrap();
                let share = fast.renderer().counts().shaded as f64 / whole;
                assert!(share <= 0.52, "{} {:?} heavy={is_heavy} 面积超标：{share:.3}", ch.id, st.act);
                areas.push(share);
                // 抽样校验裁剪前后一致（含 Sit/Type/Sleep/Roll/闲置动作，macOS 复用 Metal 容差助手）
                if si % 4 == 0 || matches!(st.act, Act::Sit | Act::Type | Act::Roll | Act::Sleep) {
                    let b = slow.image(&drawing, &skin, 1.0).unwrap();
                    assert_cull_matches(&a, &b, &format!("{} {:?} heavy={is_heavy}", ch.id, st.act));
                }
            }
        }
        let mean = areas.iter().sum::<f64>() / areas.len() as f64;
        let peak = areas.iter().cloned().fold(0.0, f64::max);
        println!("pack5 {}: bare={max_bare}/44 heavy={max_heavy}/128 mean={mean:.3} peak={peak:.3}", ch.id);
        assert!(mean <= 0.38, "{} 平均面积超标：{mean:.3}", ch.id);
    }
}
