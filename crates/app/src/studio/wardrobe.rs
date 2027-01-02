//! 换装页：部位标签、服装卡片、颜色和已保存的搭配。
use super::{paint::*, *};

/// 滚动内容从这里开始，上面是固定的标题和按钮。
pub const TOP: i32 = 136;
const COLORS: [u32; 10] =
    [0x2f8f83, 0xd8392f, 0xf2c53d, 0x2f4b8f, 0x4fa751, 0x8a5cc2, 0xee5e90, 0x6d4b2f, 0x2b2833, 0xfbfaf5];
/// 取色框里的色块和色相条。
const SHADE: [i32; 4] = [620, 262, 284, 110];
const HUES: [i32; 4] = [620, 386, 284, 16];
/// 取色弹窗中的十六进制输入框。
pub const COLOR_INPUT: Rect = Rect { x: 656, y: 416, w: 104, h: 34 };
pub const COLOR_CARET: (i32, i32) = (664, 450);

fn slot_name(s: Slot) -> &'static str {
    match s.key() {
        "head" => "头饰",
        "eyes" => "眼镜",
        "ears" => "耳机",
        "neck" => "颈饰",
        "body" => "衣服",
        "back" => "背饰",
        "feet" => "鞋子",
        _ => s.key(),
    }
}
fn part(k: usize) -> &'static str {
    ["主色", "辅色"][k.min(1)]
}
/// 正穿着的服装和它现在的颜色。
pub fn worn<'a>(w: &'a Wardrobe, o: &Outfit, slot: Slot) -> Option<(&'a Garment, Vec<u32>)> {
    let worn = o.get(slot)?;
    let g = w.get(&worn.item).filter(|g| g.slot == slot)?;
    Some((g, g.colors.iter().enumerate().map(|(i, c)| hex(*worn.colors.get(i).unwrap_or(c))).collect()))
}
pub fn bar(p: &mut Canvas, y: i32, h: i32, scroll: i32, max: i32) {
    if max > 0 {
        p.rect(943, y, 4, h, 2, EDGE);
        let len = h * h / (h + max);
        p.rect(943, y + (h - len) * scroll / max, 4, len, 2, 0xb7a69a)
    }
}
/// 套装标签的序号（紧跟在全部部位之后）。
pub const SETS_TAB: usize = Slot::ALL.len();

const HEAD_GROUPS: [&str; 4] = ["全部", "帽饰", "头套", "主题"];

fn head_group_of(g: &Garment) -> usize {
    match g.group {
        cat_core::HeadGroup::Hat => 1,
        cat_core::HeadGroup::Hood => 2,
        cat_core::HeadGroup::Theme => 3,
    }
}

#[allow(clippy::too_many_arguments)]
fn preset_card(
    p: &mut Canvas,
    c: &Character,
    w: &Wardrobe,
    o: &Outfit,
    coat: &[(&str, [f32; 3])],
    x: i32,
    y: i32,
    name: &str,
    look: &Outfit,
    load: Action,
    delete: Option<Action>,
) {
    let picked = look == o;
    p.panel(x, y, 190, 94, picked);
    p.hit(x, y, 190, 94, load);
    p.icon(c, look, w, coat, x + 43, y + 47, 70, 68);
    p.label(x + 126, y + 47, 92, name, 16, INK);
    if picked {
        p.check(x + 174, y + 16)
    }
    if let Some(del) = delete {
        let (a, b) = (x + 174, y + 78);
        p.line(&[(a - 4, b - 4), (a + 4, b + 4)], MUTED);
        p.line(&[(a - 4, b + 4), (a + 4, b - 4)], MUTED);
        p.hit(a - 15, b - 15, 30, 30, del)
    }
}

/// 画出整页，返回最多能滚动多远，并记录可见的可悬停试穿卡片（服饰与套装）。
#[allow(clippy::too_many_arguments)]
pub fn paint(
    p: &mut Canvas,
    c: &Character,
    w: &Wardrobe,
    set_lib: &cat_core::SetLibrary,
    s: &Settings,
    o: &Outfit,
    tab: usize,
    head_group: usize,
    hovered: Option<Action>,
    hover_cards: &mut Vec<(Rect, Action, String)>,
    scroll: &mut i32,
) -> i32 {
    let coat = s.coat_colors(&c.id);
    let sets = set_lib.available(w);
    let presets: Vec<_> = s.presets.iter().enumerate().filter_map(|(i, v)| Some((i, preset_with(v, w)?))).collect();
    let rows = |n: usize, per: usize| n.div_ceil(per) as i32;
    let tab_count = Slot::ALL.len() + 1;
    let content_y = 142 + 52 * rows(tab_count, 4) + 10;

    if tab == SETS_TAB {
        let sets_grid = content_y + 30;
        let saved = sets_grid + 106 * rows(sets.len(), 3) + 24;
        let max = (saved + 32 + 106 * rows(presets.len().max(1), 3) + 12 - 640).max(0);
        *scroll = (*scroll).clamp(0, max);
        let [tabs, sets_title, sets_grid, saved] = [142, content_y, sets_grid, saved].map(|y| y - *scroll);

        draw_tabs(p, c, w, &sets, o, &coat, tab, tabs);
        p.text(344, sets_title + 8, "主题套装", 18, INK, true);
        p.text(430, sets_title + 9, "点击一键穿齐，穿后可自由改色或单件替换", 13, MUTED, false);
        for (j, set) in sets.iter().enumerate() {
            let (x, y) = (344 + j as i32 % 3 * 201, sets_grid + j as i32 / 3 * 106);
            let act = LoadSet(j);
            let picked = &set.outfit == o;
            preset_card(p, c, w, o, &coat, x, y, &set.name, &set.outfit, act, None);
            let clip_top = y.max(TOP);
            let clip_bot = (y + 94).min(640);
            if clip_bot > clip_top && !picked {
                hover_cards.push((Rect { x, y: clip_top, w: 190, h: clip_bot - clip_top }, act, set.name.clone()));
                if hovered == Some(act) {
                    preview::draw_wardrobe_hover_badge(p, Rect { x, y, w: 190, h: 94 });
                }
            }
        }
        draw_saved(p, c, w, o, &coat, &presets, saved);
        return max;
    }

    let slot = Slot::ALL[tab];
    let all_in_slot: Vec<_> = w.items().iter().enumerate().filter(|(_, g)| g.slot == slot).collect();
    let filter_bar = slot == Slot::Head;
    let items: Vec<_> = if filter_bar && head_group > 0 {
        all_in_slot.iter().copied().filter(|(_, g)| head_group_of(g) == head_group).collect()
    } else {
        all_in_slot.clone()
    };
    let on = worn(w, o, slot);

    let cards = content_y + if filter_bar { 42 } else { 0 };
    let colors = cards + 148 * rows(items.len() + 1, 5);
    let saved = colors + on.as_ref().map_or(30, |(_, v)| 36 * v.len() as i32 + 67);
    let max = (saved + 32 + 106 * rows(presets.len().max(1), 3) + 12 - 640).max(0);
    *scroll = (*scroll).clamp(0, max);
    let [tabs, filters, cards, colors, saved] = [142, content_y, cards, colors, saved].map(|y| y - *scroll);

    draw_tabs(p, c, w, &sets, o, &coat, tab, tabs);

    if filter_bar {
        for (gi, title) in HEAD_GROUPS.iter().enumerate() {
            let count = if gi == 0 {
                all_in_slot.len()
            } else {
                all_in_slot.iter().filter(|(_, g)| head_group_of(g) == gi).count()
            };
            let x = 344 + gi as i32 * 116;
            let active = gi == head_group;
            p.panel(x, filters, 108, 32, active);
            p.text(
                -x - 54,
                filters + 16,
                &format!("{title} {count}"),
                13,
                if active { RED } else { MUTED },
                active,
            );
            p.hit(x, filters, 108, 32, HeadGroup(gi));
        }
    }

    for j in 0..=items.len() {
        let (x, y) = (344 + j as i32 % 5 * 121, cards + j as i32 / 5 * 148);
        let item = j.checked_sub(1).map(|i| items[i]);
        let picked = item.map(|v| &v.1.id) == on.as_ref().map(|v| &v.0.id);
        let act = Wear(slot, item.filter(|_| !picked).map(|v| v.0));
        if y + 136 <= TOP {
            continue;
        }
        let z = if picked { 2 } else { 1 };
        p.rect(x - z, y - z, 108 + 2 * z, 136 + 2 * z, 12 + z, if picked { RED } else { EDGE });
        p.rect(x, y, 108, 136, 12, if picked { PALE } else { WHITE });
        let label = match item {
            Some((_, g)) => {
                let v = match &on {
                    Some((_, v)) if picked => v.clone(),
                    _ => g.colors.iter().copied().map(hex).collect(),
                };
                p.garment(g, w, &v, x, y, false);
                g.name.as_str()
            }
            None => {
                p.rect(x, y, CARD.0, CARD.1, 12, TILE);
                p.rect(x, y + CARD.1 - 12, CARD.0, 12, 0, TILE);
                p.none(x + 54, y + 51, 15);
                if matches!(slot.key(), "body" | "back" | "feet") {
                    "不穿"
                } else {
                    "不戴"
                }
            }
        };
        p.text(-x - 54, y + 119, label, 14, if picked { RED } else { INK }, picked);
        if picked {
            p.check(x + 91, y + 17)
        }
        let clip_top = y.max(TOP);
        let clip_bot = (y + 136).min(640);
        if clip_bot > clip_top && !picked {
            hover_cards.push((Rect { x, y: clip_top, w: 108, h: clip_bot - clip_top }, act, label.to_owned()));
            if hovered == Some(act) {
                preview::draw_wardrobe_hover_badge(p, Rect { x, y, w: 108, h: 136 });
            }
        }
        // 再点一次已穿着的就脱下
        p.hit(x, y, 108, 136, act)
    }

    if let Some((_, v)) = &on {
        p.panel(344, colors, 592, 36 * v.len() as i32 + 19, false);
        for (k, &now) in v.iter().enumerate() {
            let y = colors + 28 + 36 * k as i32;
            p.text(363, y, part(k), 14, MUTED, false);
            for (i, color) in COLORS.into_iter().enumerate() {
                let x = 433 + 38 * i as i32;
                swatch(p, x, y, color, color == now);
                p.hit(x - 18, y - 18, 36, 36, Color(slot, k, color))
            }
            let custom = !COLORS.contains(&now);
            swatch(p, 813, y, if custom { now } else { WHITE }, custom);
            let light = [16, 8, 0].iter().map(|s| now >> s & 255).sum::<u32>() > 420;
            p.text(-813, y, "+", 15, if custom && !light { WHITE } else { MUTED }, true);
            p.hit(795, y - 18, 36, 36, Palette(slot, k))
        }
    }

    draw_saved(p, c, w, o, &coat, &presets, saved);
    max
}

#[allow(clippy::too_many_arguments)]
fn draw_tabs(
    p: &mut Canvas,
    c: &Character,
    w: &Wardrobe,
    sets: &[&cat_core::OutfitSet],
    o: &Outfit,
    coat: &[(&str, [f32; 3])],
    tab: usize,
    tabs: i32,
) {
    for (i, slot) in Slot::ALL.into_iter().enumerate() {
        let (x, y) = (344 + i as i32 % 4 * 150, tabs + i as i32 / 4 * 52);
        if y + 48 <= TOP {
            continue;
        }
        if i == tab {
            p.rect(x, y, 142, 48, 13, PALE)
        }
        match worn(w, o, slot) {
            Some((g, v)) => p.garment(g, w, &v, x + 6, y + 5, true),
            None => {
                p.rect(x + 6, y + 5, TAB, TAB, 12, TILE);
                p.none(x + 25, y + 24, 8)
            }
        }
        p.text(x + 52, y + 24, slot_name(slot), 14, if i == tab { RED } else { MUTED }, true);
        let count = w.in_slot(slot).count();
        p.text(-x - 122, y + 24, &count.to_string(), 12, if i == tab { RED } else { 0xa5968a }, false);
        p.hit(x, y, 142, 48, Tab(i))
    }
    let i = SETS_TAB;
    let (x, y) = (344 + i as i32 % 4 * 150, tabs + i as i32 / 4 * 52);
    if y + 48 <= TOP {
        return;
    }
    if i == tab {
        p.rect(x, y, 142, 48, 13, PALE)
    }
    p.rect(x + 6, y + 5, TAB, TAB, 12, TILE);
    let preview = sets.iter().find(|s| &s.outfit == o).or_else(|| sets.first()).copied();
    if let Some(set) = preview {
        p.icon(c, &set.outfit, w, coat, x + 25, y + 24, 34, 34);
    }
    p.text(x + 52, y + 24, "套装", 14, if i == tab { RED } else { MUTED }, true);
    p.text(-x - 122, y + 24, &sets.len().to_string(), 12, if i == tab { RED } else { 0xa5968a }, false);
    p.hit(x, y, 142, 48, Tab(i))
}

fn draw_saved(
    p: &mut Canvas,
    c: &Character,
    w: &Wardrobe,
    o: &Outfit,
    coat: &[(&str, [f32; 3])],
    presets: &[(usize, (String, Outfit))],
    saved: i32,
) {
    p.text(344, saved, "已保存的搭配", 18, INK, true);
    p.button(806, saved - 17, 130, "＋ 保存当前搭配", Save, false);
    if presets.is_empty() {
        p.text(346, saved + 66, "保存一套搭配后，可以在这里一键换上。", 15, MUTED, false)
    }
    for (j, (i, (name, look))) in presets.iter().enumerate() {
        let (x, y) = (344 + j as i32 % 3 * 201, saved + 33 + j as i32 / 3 * 106);
        preset_card(p, c, w, o, coat, x, y, name, look, Load(*i), Some(Delete(*i)));
    }
}
pub(super) fn swatch(p: &mut Canvas, x: i32, y: i32, color: u32, on: bool) {
    if on {
        p.dot(x, y, 17, RED);
        p.dot(x, y, 15, WHITE)
    }
    p.dot(x, y, 13, EDGE);
    p.dot(x, y, 12, color)
}
pub fn popup(
    p: &mut Canvas,
    c: &Character,
    w: &Wardrobe,
    s: &Settings,
    o: &Outfit,
    a: Action,
    hsv: [f32; 3],
    text: (&str, bool),
    color_edit: Option<&input::ColorEdit>,
) {
    p.hit(0, 0, 960, 640, Cancel);
    let coat = s.coat_colors(&c.id);
    match a {
        Palette(..) | OutlinePalette | CoatPalette(_) => {
            let title = match a {
                Palette(slot, k) => format!("{} · {}", slot_name(slot), part(k)),
                CoatPalette(k) => {
                    let slots = c.color_slots();
                    let label = slots.get(k).map_or("毛色", |s| s.label);
                    format!("毛色 · {label}")
                }
                _ => "描边颜色".into(),
            };
            p.panel(600, 214, 324, 276, false);
            p.hit(600, 214, 324, 276, a);
            p.text(620, 239, &title, 16, INK, true);
            let [x, y, w, h] = SHADE;
            p.gradient(x, y, w, h, false, &[(WHITE, 255), (from_hsv([hsv[0], 1., 1.]), 255)]);
            p.gradient(x, y, w, h, true, &[(0, 0), (0, 255)]);
            p.hit(x, y, w, h, Shade);
            let color = from_hsv(hsv);
            knob(p, x + (w as f32 * hsv[1]) as i32, y + (h as f32 * (1. - hsv[2])) as i32, color);
            let [x, y, w, h] = HUES;
            let stops: Vec<_> = (0..=6).map(|i| (from_hsv([i as f32 / 6., 1., 1.]), 255)).collect();
            p.gradient(x, y, w, h, false, &stops);
            p.hit(x, y - 6, w, h + 12, Hue);
            knob(p, x + (w as f32 * hsv[0]) as i32, y + h / 2, from_hsv([hsv[0], 1., 1.]));
            swatch(p, 634, 433, color, false);
            let fallback;
            let ce = match color_edit {
                Some(ce) => ce,
                None => {
                    fallback = input::ColorEdit::new(color);
                    &fallback
                }
            };
            ce.input.paint(p, COLOR_INPUT, ce.focused, ce.invalid, "#RRGGBB", 14, false, false);
            p.hit(COLOR_INPUT.x, COLOR_INPUT.y, COLOR_INPUT.w, COLOR_INPUT.h, FocusColorInput);
            p.button(766, 416, 48, "复制", CopyColor, false);
            p.button(820, 416, 84, "完成", Cancel, true);
            if ce.invalid {
                p.dot(625, 470, 4, input::ERROR);
                p.text_fit(635, 470, 270, "颜色无效，请输入 #RRGGBB 或 #RGB", 12, input::ERROR, true);
            } else if ce.copied {
                p.dot(625, 470, 4, input::OK_GREEN);
                p.text_fit(635, 470, 270, &format!("已复制 #{color:06X}"), 12, input::OK_GREEN, false);
            } else {
                p.text_fit(620, 470, 284, "支持 #RRGGBB、RRGGBB 或三位简写，可粘贴", 12, MUTED, false);
            }
        }
        Save => {
            dialog(p, c, w, o, &coat, "保存当前搭配", ConfirmSave(label(text.0)), "保存");
            p.panel(516, 364, 248, 36, false);
            let shown = if text.0.is_empty() { "输入名称" } else { text.0 };
            let wide = p.width(shown, 15);
            if text.1 {
                p.rect(526, 371, wide + 6, 22, 4, 0xffd9c6)
            }
            p.text(529, 382, shown, 15, if text.0.is_empty() { MUTED } else { INK }, false);
            if !text.1 {
                p.rect(if text.0.is_empty() { 526 } else { 531 + wide }, 372, 2, 20, 0, RED)
            }
        }
        Delete(i) => {
            if let Some((name, look)) = s.presets.get(i).and_then(|v| preset_with(v, w)) {
                dialog(p, c, w, &look, &coat, &format!("删除“{name}”？"), ConfirmDelete(i), "删除")
            }
        }
        _ => (),
    }
}
fn knob(p: &mut Canvas, x: i32, y: i32, color: u32) {
    p.dot(x, y, 10, 0xb7a69a);
    p.dot(x, y, 9, WHITE);
    p.dot(x, y, 7, color)
}
#[allow(clippy::too_many_arguments)]
fn dialog(
    p: &mut Canvas,
    c: &Character,
    w: &Wardrobe,
    o: &Outfit,
    coat: &[(&str, [f32; 3])],
    title: &str,
    a: Action,
    ok: &str,
) {
    let tall = matches!(a, ConfirmSave(_)) as i32 * 46;
    p.panel(476, 230, 328, 212 + tall, false);
    p.hit(476, 230, 328, 212 + tall, Hold);
    p.label(640, 260, 290, title, 18, INK);
    p.icon(c, o, w, coat, 640, 316, 86, 78);
    p.button(522, 382 + tall, 106, "取消", Cancel, false);
    p.button(652, 382 + tall, 106, ok, a, true)
}
/// 输入法候选窗要放在名称框旁边。
pub const CARET: (i32, i32) = (529, 400);

pub fn hex(c: [f32; 3]) -> u32 {
    c.iter().fold(0, |n, v| n << 8 | (v * 255.).round() as u32)
}
pub fn rgb(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((c >> shift) & 255) as f32 / 255.)
}
/// 色相、饱和度、明度都是 0..1。
pub fn from_hsv([h, s, v]: [f32; 3]) -> u32 {
    hex([5., 3., 1.].map(|n| {
        let k = (n + h * 6.) % 6.;
        v - v * s * k.min(4. - k).clamp(0., 1.)
    }))
}
pub fn to_hsv(c: u32) -> [f32; 3] {
    let [r, g, b] = rgb(c);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h / 6., if max > 0. { d / max } else { 0. }, max]
}
