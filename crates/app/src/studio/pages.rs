use super::*;
use paint::*;
pub const LABELS: [&str; 6] = ["显示 / 隐藏宠物", "打开设置", "切换跟随 / 桌宠", "喂食", "丢毛线球", "随机换装"];
const GROUPS: &[(&str, &[(Field, &str)])] = &[
    (
        "显示",
        &[
            (Size, "大小"),
            (Opacity, "不透明度"),
            (OutlineWidth, "描边粗细"),
            (OutlineColor, "描边颜色"),
            (Hide, "隐藏系统鼠标箭头"),
            (Dot, "点击位置显示小圆点"),
        ],
    ),
    (
        "行为",
        &[
            (Speed, "跟随速度"),
            (Nap, "离开时打盹"),
            (Tracks, "脚印"),
            (TrackTime, "脚印保留时间"),
            (Keys, "键盘互动"),
            (Aside, "打字时让到一边"),
            (Fullscreen, "全屏时自动隐藏"),
            (SleepWait, "睡醒后多久追光标"),
            (FallWait, "晕倒醒来后多久追光标"),
            (Chase, "醒后追光标速度"),
        ],
    ),
    ("声音", &[(Audio, "音效"), (Volume, "音量"), (ClickSound, "点击声")]),
    (
        "快捷键",
        &[
            (Shortcut(0), LABELS[0]),
            (Shortcut(1), LABELS[1]),
            (Shortcut(2), LABELS[2]),
            (Shortcut(3), LABELS[3]),
            (Shortcut(4), LABELS[4]),
            (Shortcut(5), LABELS[5]),
        ],
    ),
    ("启动", &[(Autostart, "开机自动启动"), (Startup, "启动时打开设置")]),
    (
        "更新",
        &[(AutoUpdate, "自动更新"), (AutoContent, "自动下载新内容"), (ContentRow, "内容更新"), (Version, "软件更新")],
    ),
];
fn track_rows(footprints: &cat_core::FootprintLibrary) -> i32 {
    (1 + footprints.surfaces().len()).div_ceil(6).max(1) as i32
}
fn row_span(f: Field, footprints: &cat_core::FootprintLibrary) -> i32 {
    match f {
        Tracks => 2 * track_rows(footprints),
        ContentRow | Version => 2,
        _ => 1,
    }
}
/// 当前平台是否在设置页显示该项；macOS 暂未实现「打字时让到一边」与「全屏时自动隐藏」，避免留下无效开关。
pub fn field_visible_for(f: Field, macos: bool) -> bool {
    !(macos && matches!(f, Aside | Fullscreen))
}
pub fn overflow_for(footprints: &cat_core::FootprintLibrary, macos: bool) -> i32 {
    let total: i32 = GROUPS
        .iter()
        .map(|(_, rows)| {
            1 + rows
                .iter()
                .filter(|&&(f, _)| field_visible_for(f, macos))
                .map(|(f, _)| row_span(*f, footprints))
                .sum::<i32>()
        })
        .sum();
    (total - 10).max(0)
}
#[cfg(test)]
pub fn overflow(footprints: &cat_core::FootprintLibrary) -> i32 {
    overflow_for(footprints, cfg!(target_os = "macos"))
}
pub fn field_enabled(
    f: Field,
    c: &Character,
    s: &Settings,
    info: &crate::update::UpdateInfo,
    footprints: &cat_core::FootprintLibrary,
) -> bool {
    let dressable = !matches!(c.look, Look::Picture(_));
    match f {
        AutoUpdate => info.enabled(),
        AutoContent => info.enabled() && s.auto_update,
        Dot => s.hide_pointer,
        Aside => s.follow_cursor && !s.keyboard_interact,
        TrackTime => s.track != cat_settings::Track::Off && footprints.has_surface(s.track.as_str()),
        Volume | ClickSound => s.sounds,
        OutlineWidth => dressable,
        OutlineColor => dressable && s.outline_width > 0.,
        _ => true,
    }
}
/// 返回设置项在列表中的逻辑行号，用于 Tab 跳转时自动滚动到可见范围。
pub fn field_row_for(target: Field, footprints: &cat_core::FootprintLibrary, macos: bool) -> Option<i32> {
    if !field_visible_for(target, macos) {
        return None;
    }
    let mut row = 0;
    for &(_, fields) in GROUPS {
        row += 1;
        for &(f, _) in fields {
            if !field_visible_for(f, macos) {
                continue;
            }
            if f == target {
                return Some(row);
            }
            row += row_span(f, footprints);
        }
    }
    None
}
#[cfg(test)]
pub fn field_row(target: Field, footprints: &cat_core::FootprintLibrary) -> Option<i32> {
    field_row_for(target, footprints, cfg!(target_os = "macos"))
}
/// 按界面显示顺序返回所有当前可用的数值输入项（滑动条与步进器）。
pub fn numeric_fields_for(
    c: &Character,
    s: &Settings,
    info: &crate::update::UpdateInfo,
    footprints: &cat_core::FootprintLibrary,
    macos: bool,
) -> Vec<Field> {
    GROUPS
        .iter()
        .flat_map(|(_, fields)| fields.iter().map(|(f, _)| *f))
        .filter(|&f| {
            field_visible_for(f, macos) && input::numeric_spec(f).is_some() && field_enabled(f, c, s, info, footprints)
        })
        .collect()
}
pub const CHAR_TOP: i32 = 286;
/// 常用毛色快捷色板（毛发、花纹、脚爪、口鼻）。
const COAT_COLORS: [u32; 10] =
    [0xfbf8f2, 0xf2e2c6, 0xedb861, 0xe2742b, 0xa86438, 0x5c3c2e, 0x8f99a6, 0x3f444f, 0x16171c, 0xf4b6c2];
/// 耳内与鼻子常用色板。
const DETAIL_COLORS: [u32; 10] =
    [0xf6b8be, 0xed808c, 0xd96b78, 0xf2ccb8, 0xd9b48c, 0x9c5a3c, 0x5c3d2e, 0x3a3840, 0x161418, 0xfbf8f2];

fn coat_panel(p: &mut Canvas, c: &Character, s: &Settings, coat_slot: usize) {
    p.panel(344, 174, 592, 104, false);
    p.text(360, 200, "毛色", 15, INK, true);
    let slots = c.color_slots();
    if slots.is_empty() {
        p.rect(404, 187, 56, 26, 13, TILE);
        p.text(-432, 200, "不支持", 12, MUTED, true);
        p.rect(360, 222, 560, 1, 0, 0xf2ebe4);
        p.text_fit(
            360,
            250,
            560,
            "当前是用户导入的图片角色，画面直接来自原 PNG 图片，没有可单独染色的毛发部位。",
            13,
            MUTED,
            false,
        );
        return;
    }

    let active_k = coat_slot.min(slots.len() - 1);
    let active_slot = slots[active_k];
    let slot_color =
        |slot: &cat_core::ColorSlot| s.coat_hex(&c.id, slot.key).unwrap_or_else(|| wardrobe::hex(slot.default));
    let active_color = slot_color(&active_slot);
    let has_custom = s.has_coat_override(&c.id);

    let mut sx = 404;
    let sy = 186;
    let sh = 28;
    for (k, slot) in slots.iter().enumerate() {
        let on = k == active_k;
        let col = slot_color(slot);
        let label_w = p.measure(slot.label, 13, on).ceil() as i32;
        let pw = (24 + label_w + 11).min((834 - sx).max(0));
        if pw < 36 {
            break;
        }
        if on {
            p.rect(sx, sy, pw, sh, 14, RED);
            p.rect(sx + 1, sy + 1, pw - 2, sh - 2, 13, PALE);
        } else {
            p.rect(sx, sy, pw, sh, 14, EDGE);
            p.rect(sx + 1, sy + 1, pw - 2, sh - 2, 13, PAPER);
        }
        p.dot(sx + 13, sy + 14, 6, EDGE);
        p.dot(sx + 13, sy + 14, 5, col);
        p.text_fit(sx + 24, sy + 14, (pw - 32).max(16), slot.label, 13, if on { RED } else { INK }, on);
        p.hit(sx, sy, pw, sh, CoatTab(k));
        sx += pw + 6;
    }

    let (rx, ry, rw, rh) = (842, 186, 78, 28);
    if has_custom {
        p.rect(rx, ry, rw, rh, 9, EDGE);
        p.rect(rx + 1, ry + 1, rw - 2, rh - 2, 8, WHITE);
        p.text(-rx - rw / 2, ry + rh / 2, "恢复默认", 13, INK, true);
        p.hit(rx, ry, rw, rh, CoatReset);
    } else {
        p.rect(rx, ry, rw, rh, 9, 0xf2ebe4);
        p.rect(rx + 1, ry + 1, rw - 2, rh - 2, 8, PAPER);
        p.text(-rx - rw / 2, ry + rh / 2, "恢复默认", 13, 0xb6aca5, false);
    }

    p.rect(360, 222, 560, 1, 0, 0xf2ebe4);

    let palette = if matches!(active_slot.key, "inner" | "nose") { &DETAIL_COLORS } else { &COAT_COLORS };
    let cy = 250;
    for (idx, &color) in palette.iter().enumerate() {
        let x = 374 + 38 * idx as i32;
        wardrobe::swatch(p, x, cy, color, color == active_color);
        p.hit(x - 18, cy - 18, 36, 36, CoatColor(active_k, color));
    }
    let custom = !palette.contains(&active_color);
    wardrobe::swatch(p, 758, cy, if custom { active_color } else { WHITE }, custom);
    let light = [16, 8, 0].iter().map(|sh| (active_color >> sh) & 255).sum::<u32>() > 420;
    p.text(-758, cy, "+", 15, if custom && !light { WHITE } else { MUTED }, true);
    p.hit(740, cy - 18, 36, 36, CoatPalette(active_k));

    p.rect(790, 235, 130, 30, 9, EDGE);
    p.rect(791, 236, 128, 28, 8, PAPER);
    p.text(802, cy, &format!("#{active_color:06X}"), 13, INK, true);
    p.text(882, cy, "输入", 12, RED, true);
    p.hit(790, 235, 130, 30, CoatPalette(active_k));
}
/// 根据当前角色列表列出有效分类（没有角色的分类不显示）。
pub fn visible_categories(all: &[Character]) -> Vec<Option<cat_core::Category>> {
    let mut cats = vec![None];
    for cat in cat_core::Category::ALL {
        if all.iter().any(|c| c.category == cat) {
            cats.push(Some(cat));
        }
    }
    cats
}
/// 解析当前生效的角色分类筛选；若上次保存的分类当前没有角色，回退到全部。
pub fn active_category(s: &Settings, all: &[Character]) -> Option<cat_core::Category> {
    let wanted = cat_core::Category::from_key(&s.character_category)?;
    all.iter().any(|c| c.category == wanted).then_some(wanted)
}
impl Studio {
    /// 仅重画右侧独立内容区（`[320, 84, 640, 556]`），不触碰顶部导航栏与左侧实时预览外壳，
    /// 且通过备份/还原顶栏像素保证 `canvas.base` 与整窗 `paint()` 逐像素一致。
    pub(super) fn paint_scroll_only(&mut self, i: usize, o: &Outfit) {
        self.canvas.save_right_top();
        self.canvas.hits.retain(|(r, _)| r.x < 320 || r.y < 84);
        self.canvas.rect(320, 84, 640, 556, 0, PAPER);
        let hit_start = self.canvas.hits.len();
        self.paint_right_pane(i, o, hit_start);
        self.canvas.restore_right_top();
    }

    pub(super) fn paint(&mut self, i: usize, o: &Outfit) {
        let p = &mut self.canvas;
        let s = &self.settings;
        p.hits.clear();
        p.rect(0, 0, 960, 640, 0, PAPER);
        p.rect(0, 0, 960, 69, 0, EDGE);
        p.rect(0, 0, 960, 68, 0, WHITE);
        logo(p, 25, 16);
        p.text(73, 34, NAME, 18, INK, true);
        for (j, title) in ["角色", "换装", "动作", "设置"].iter().enumerate() {
            let x = 318 + j as i32 * 112;
            let on = self.page == j;
            let color = if on { RED } else { MUTED };
            if on {
                p.rect(x, 13, 100, 42, 13, PALE)
            }
            p.hit(x, 13, 100, 42, Page(j));
            p.text(x + 48, 34, title, 16, color, true);
            let x = x + 28;
            match j {
                0 => {
                    p.line(
                        &[
                            (x - 9, 34),
                            (x - 8, 25),
                            (x - 3, 29),
                            (x + 3, 29),
                            (x + 8, 25),
                            (x + 9, 34),
                            (x + 6, 41),
                            (x - 6, 41),
                            (x - 9, 34),
                        ],
                        color,
                    );
                    for k in [-4, 4] {
                        p.dot(x + k, 35, 1, color)
                    }
                }
                1 => p.line(
                    &[
                        (x - 10, 29),
                        (x - 4, 25),
                        (x, 28),
                        (x + 4, 25),
                        (x + 10, 29),
                        (x + 8, 34),
                        (x + 5, 33),
                        (x + 5, 42),
                        (x - 5, 42),
                        (x - 5, 33),
                        (x - 8, 34),
                        (x - 10, 29),
                    ],
                    color,
                ),
                2 => {
                    p.line(&[(x - 3, 27), (x + 7, 34), (x - 3, 41), (x - 3, 27)], color);
                    p.line(&[(x - 8, 29), (x - 10, 34), (x - 8, 39)], color);
                }
                _ => {
                    for k in [-5, 5] {
                        p.rect(x - 9, 33 + k, 18, 2, 1, color);
                        p.dot(x + k, 34 + k, 4, color);
                        p.dot(x + k, 34 + k, 2, if on { PALE } else { WHITE })
                    }
                }
            }
        }
        p.text(-921, 34, "×", 24, INK, false);
        p.hit(896, 8, 52, 52, Close);
        self.preview.paint_panel(p, s.follow_cursor);

        self.canvas.save_right_top();
        let hit_start = self.canvas.hits.len();
        self.paint_right_pane(i, o, hit_start);
        self.canvas.restore_right_top();

        match self.popup {
            Some(a) => wardrobe::popup(
                &mut self.canvas,
                &self.all[i],
                &self.wardrobe,
                &self.settings,
                o,
                a,
                self.hsv,
                (&self.typing, self.fresh),
                self.color_edit.as_ref(),
            ),
            None => (),
        }
        self.preview.paint_zoom_overlay(&mut self.canvas);
    }

    fn paint_right_pane(&mut self, i: usize, o: &Outfit, hit_start: usize) {
        let p = &mut self.canvas;
        let s = &self.settings;
        let c = &self.all[i];
        self.move_stage = None;
        self.move_cards.clear();
        self.wardrobe_cards.clear();
        let dressable = !matches!(c.look, Look::Picture(_));
        let char_filter = active_category(s, &self.all);
        let filtered_chars: Vec<(usize, &Character)> = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, ch)| char_filter.is_none_or(|cat| ch.category == cat))
            .collect();
        if self.page == PAGE_CHARACTERS {
            let rows = filtered_chars.len().div_ceil(5) as i32;
            let max = (292 + rows * 141 - 13 + 16 - 640).max(0);
            self.scroll_max = Some(max);
            self.scroll = self.scroll.clamp(0, max);
            for (pos, &(j, ch)) in filtered_chars.iter().enumerate() {
                let x = 344 + pos as i32 % 5 * 121;
                let y = 292 + pos as i32 / 5 * 141 - self.scroll;
                if y + 128 <= CHAR_TOP || y >= 640 {
                    continue;
                }
                p.panel(x, y, 108, 128, i == j);
                let hit_h = (640 - y).min(128);
                if hit_h > 0 {
                    p.hit(x, y, 108, hit_h, Pick(j));
                }
                let ch_coat = s.coat_colors(&ch.id);
                p.icon(ch, &ch.outfit, &self.wardrobe, &ch_coat, x + 54, y + 51, 85, 73);
                p.text(-x - 54, y + 104, name(ch), 15, if i == j { RED } else { INK }, i == j);
                if i == j {
                    p.check(x + 93, y + 15)
                }
            }
            p.cover_from(320, 84, CHAR_TOP, hit_start);
            wardrobe::bar(p, 292, 616 - 292, self.scroll, max);
        } else if self.page == PAGE_WARDROBE && dressable {
            // 滚动的内容先画，再用标题栏盖住
            let max = wardrobe::paint(
                p,
                c,
                &self.wardrobe,
                &self.sets,
                s,
                o,
                self.slot,
                self.head_group,
                self.hovered_wardrobe,
                &mut self.wardrobe_cards,
                &mut self.scroll,
            );
            self.scroll_max = Some(max);
            p.cover_from(320, 84, wardrobe::TOP, hit_start);
            wardrobe::bar(p, wardrobe::TOP, 616 - wardrobe::TOP, self.scroll, max);
        } else if self.page == PAGE_WARDROBE {
            self.scroll_max = Some(0);
            self.scroll = 0;
        } else if self.page == PAGE_ACTIONS {
            let outline = (s.outline_width as f32, s.outline_rgb());
            let coat = s.coat_colors(&c.id);
            let (max, stage, cards) = actions::paint(
                p,
                c,
                &self.wardrobe,
                &self.moves,
                &self.toys,
                s,
                o,
                &coat,
                outline,
                self.hovered_move.as_deref(),
                self.move_play.as_ref().map(MovePlay::id),
                &mut self.scroll,
            );
            self.scroll_max = Some(max);
            self.move_stage = stage;
            self.move_cards = cards;
            p.cover_from(320, 84, actions::TOP, hit_start);
            wardrobe::bar(p, 148, 616 - 148, self.scroll, max);
        } else {
            let max = overflow_for(&self.footprints, self.macos_layout);
            self.scroll_max = Some(max);
            self.scroll = self.scroll.clamp(0, max);
        }

        p.text(344, 113, ["选择角色", "我的衣柜", "动作", "设置"][self.page], 23, INK, true);
        match self.page {
            PAGE_CHARACTERS => {
                p.text(454, 115, &format!("{} 个角色", filtered_chars.len()), 14, MUTED, false);
                let cats = visible_categories(&self.all);
                let mut fx = 344;
                let fy = 136;
                for opt in cats {
                    let label = opt.map_or("全部", cat_core::Category::name);
                    let on = opt == char_filter;
                    let w = (p.measure(label, 14, true).ceil() as i32 + 28).max(52);
                    if on {
                        p.rect(fx, fy, w, 30, 15, RED);
                    } else {
                        p.rect(fx, fy, w, 30, 15, EDGE);
                        p.rect(fx + 1, fy + 1, w - 2, 28, 14, WHITE);
                    }
                    p.text(-fx - w / 2, fy + 15, label, 14, if on { WHITE } else { INK }, on);
                    p.hit(fx, fy, w, 30, CategoryFilter(opt));
                    fx += w + 8;
                }
                coat_panel(p, c, s, self.coat_slot);
            }
            PAGE_WARDROBE if dressable => {
                p.button(745, 93, 90, "脱下全部", Clear, false);
                p.button(847, 93, 89, "随机换装", Random, true)
            }
            PAGE_WARDROBE => {
                p.panel(344, 150, 592, 300, false);
                p.icon(c, o, &self.wardrobe, &[], 640, 265, 120, 112);
                p.text(-640, 356, &format!("{}是图片角色，没有可穿戴服饰的部位。", name(c)), 16, MUTED, false);
                p.button(580, 388, 120, "选择角色", Page(PAGE_CHARACTERS), true);
            }
            PAGE_ACTIONS => {
                let total = self.moves.items().len();
                let enabled = self.moves.items().iter().filter(|mv| s.idle_move_enabled(mv.id())).count();
                let summary = if !s.idle_moves {
                    "闲置小动作已关闭".to_owned()
                } else if enabled == 0 {
                    "所有动作已关闭，等同关闭闲置小动作".to_owned()
                } else {
                    format!("已开启 {enabled}/{total} 个闲置小动作 · 悬停或点卡片预览")
                };
                p.text_fit(408, 115, 520, &summary, 14, MUTED, false);
            }
            _ => preferences(
                p,
                c,
                s,
                &self.footprints,
                self.scroll,
                &self.update,
                &self.autostart,
                &self.shortcuts,
                self.numeric_edit.as_mut(),
                self.macos_layout,
            ),
        }
    }
}
pub fn logo(p: &mut Canvas, x: i32, y: i32) {
    p.rect(x, y, 36, 36, 12, RED);
    for (a, b, r) in PAW {
        p.dot(x + a, y + b, r, WHITE)
    }
}
#[allow(clippy::too_many_arguments)]
fn preferences(
    p: &mut Canvas,
    c: &Character,
    s: &Settings,
    footprints: &cat_core::FootprintLibrary,
    scroll: i32,
    info: &crate::update::UpdateInfo,
    autostart: &crate::autostart::AutostartState,
    shortcuts: &Shortcuts,
    mut active: Option<&mut input::NumericEdit>,
    macos: bool,
) {
    p.rect(683, 93, 253, 42, 12, EDGE);
    for (j, label) in ["跟随光标", "桌面宠物"].iter().enumerate() {
        let x = 687 + 124 * j as i32;
        let on = s.follow_cursor == (j == 0);
        if on {
            p.rect(x, 97, 121, 34, 9, WHITE)
        }
        p.text(-x - 60, 114, label, 15, if on { RED } else { MUTED }, true);
        p.hit(x, 97, 121, 34, Follow(j == 0))
    }
    wardrobe::bar(p, 150, 460, scroll * 46, overflow_for(footprints, macos) * 46);
    let mut row = -scroll;
    for &(group, fields) in GROUPS {
        if (0..10).contains(&row) {
            let y = 172 + 46 * row;
            p.text(348, y, group, 16, INK, true);
            if group == "更新" {
                let active = info.button().1 && !matches!(info.content, crate::update::ContentStatus::Downloading(_));
                p.button(648, y - 17, 144, "打开所在文件夹", OpenFolder, false);
                p.button(804, y - 17, 112, "检查更新", active.then_some(CheckUpdate), false);
            } else if group == "快捷键" {
                let hint = if macos {
                    "点击按键录制，Esc 取消 · Ctrl / Option / Cmd + 按键，或 F1–F12"
                } else {
                    "点击按键录制，Esc 取消 · Ctrl / Alt / Win + 按键，或 F1–F12"
                };
                p.text(438, 172 + 46 * row, hint, 14, MUTED, false);
            }
        }
        row += 1;
        for &(f, label) in fields {
            if !field_visible_for(f, macos) {
                continue;
            }
            let y = 172 + row * 46;
            let span = row_span(f, footprints);
            let tall = span >= 2;
            // 多行高的卡片只在完整可见时接受点击。
            row += span;
            if tall && y + (span - 2) * 46 > 563 {
                continue;
            }
            if !(150..610).contains(&y) {
                continue;
            }
            let enabled = if f == Autostart {
                autostart.supported
            } else {
                field_enabled(f, c, s, info, footprints)
            };
            let col = if enabled { INK } else { 0xb6aca5 };
            let card_h = span * 46 - 2;
            let label_y = if tall { y + 23 } else { y };
            p.rect(344, y - 22, 592, card_h, 10, WHITE);
            if !matches!(f, Version | ContentRow) {
                p.text(365, label_y, label, 15, col, false);
            }
            match f {
                Shortcut(i) => {
                    let recording = shortcuts.recording == Some(i);
                    let error = shortcuts.error.as_ref().filter(|(j, _)| *j == i);
                    let label = if recording {
                        "请按组合键 · Esc 取消".into()
                    } else if let Some((_, msg)) = error {
                        msg.clone()
                    } else {
                        let mut name = s.hotkeys[i].map(crate::platform::key_name).unwrap_or_else(|| "未设置".into());
                        if shortcuts.busy[i] {
                            name.push_str(" · 被占用");
                        }
                        name
                    };
                    p.rect(502, y - 17, 266, 34, 10, if recording { RED } else { 0xfbf5ef });
                    p.text_fit(
                        514,
                        y,
                        242,
                        &label,
                        14,
                        if recording {
                            WHITE
                        } else if error.is_some() || shortcuts.busy[i] {
                            RED
                        } else {
                            INK
                        },
                        true,
                    );
                    p.hit(502, y - 17, 266, 34, Record(i));
                    if s.hotkeys[i].is_some() {
                        p.button(780, y - 17, 56, "清除", Bind(i, None), false);
                    }
                    if let Some(default) = cat_settings::DEFAULT_KEYS[i] {
                        p.button(844, y - 17, 82, "恢复默认", Bind(i, Some(default)), false);
                    }
                }
                Size | Opacity | OutlineWidth | Volume | TrackTime => {
                    input::slider_row(p, y, input::numeric_spec(f).unwrap(), s, footprints, enabled, active.as_deref_mut());
                }
                OutlineColor => {
                    const OUTLINE_COLORS: [u32; 8] =
                        [0xfafaf7, 0xd9c6bf, 0x2b2833, 0xf3a6b8, 0x7ab8e8, 0x7fc8a9, 0xf2c53d, 0xb39ddb];
                    let now = s.outline_hex();
                    let is_default = now.is_none();
                    let dim = |hex: u32| -> u32 {
                        if enabled {
                            return hex;
                        }
                        [16, 8, 0].iter().fold(0u32, |acc, &sh| {
                            let ch = ((hex >> sh) & 255) as f32;
                            let v = (ch * 0.35 + 235. * 0.65).round() as u32;
                            acc | (v << sh)
                        })
                    };
                    p.panel(508, y - 15, 58, 30, enabled && is_default);
                    p.text(-537, y, "默认", 14, if enabled && is_default { RED } else { col }, enabled && is_default);
                    if enabled {
                        p.hit(508, y - 15, 58, 30, OutlineColorPick(None));
                    }
                    for (i, color) in OUTLINE_COLORS.into_iter().enumerate() {
                        let x = 596 + 38 * i as i32;
                        wardrobe::swatch(p, x, y, dim(color), enabled && now == Some(color));
                        if enabled {
                            p.hit(x - 18, y - 18, 36, 36, OutlineColorPick(Some(color)));
                        }
                    }
                    let custom = now.is_some_and(|c| !OUTLINE_COLORS.contains(&c));
                    let custom_col = if custom { now.unwrap() } else { WHITE };
                    wardrobe::swatch(p, 900, y, dim(custom_col), enabled && custom);
                    let light = [16, 8, 0].iter().map(|sh| (custom_col >> sh) & 255).sum::<u32>() > 420;
                    let plus_col = if !enabled {
                        0xb6aca5
                    } else if custom && !light {
                        WHITE
                    } else {
                        MUTED
                    };
                    p.text(-900, y, "+", 15, plus_col, true);
                    if enabled {
                        p.hit(882, y - 18, 36, 36, OutlinePalette);
                    }
                }
                Speed | SleepWait | FallWait => {
                    input::stepper_row(p, y, input::numeric_spec(f).unwrap(), s, footprints, enabled, active.as_deref_mut());
                }
                Chase => {
                    p.rect(755, y - 17, 161, 34, 10, EDGE);
                    for (i, label) in ["慢", "中", "快"].iter().enumerate() {
                        let x = 758 + 52 * i as i32;
                        let on = s.chase_limit == LIMITS[i];
                        if on {
                            p.rect(x, y - 14, 51, 28, 8, WHITE)
                        }
                        p.text(-x - 25, y, label, 14, if on { RED } else { MUTED }, true);
                        p.hit(x, y - 14, 51, 28, Limit(i))
                    }
                }
                Tracks => {
                    let total = 1 + footprints.surfaces().len();
                    for i in 0..total {
                        let col = (i % 6) as i32;
                        let trow = (i / 6) as i32;
                        let x = 454 + 78 * col;
                        let cy = y - 16 + trow * 86;
                        let (name, on) = if i == 0 {
                            ("关闭", s.track == cat_settings::Track::Off)
                        } else {
                            let surf = &footprints.surfaces()[i - 1];
                            (surf.name.as_str(), s.track.as_str() == surf.id)
                        };
                        p.panel(x, cy, 72, 78, on);
                        if i == 0 {
                            p.none(x + 36, cy + 27, 14);
                        } else {
                            p.track(&footprints.surfaces()[i - 1], footprints, x + 36, cy + 27);
                        }
                        let wide = p.measure(name, 13, on);
                        let font_size = if wide > 64. { ((13. * 64. / wide).floor() as i32).max(10) } else { 13 };
                        p.text(-x - 36, cy + 61, name, font_size, if on { RED } else { INK }, on);
                        if on {
                            p.check(x + 63, cy + 9);
                        }
                        p.hit(x, cy, 72, 78, TrackPick(i));
                    }
                }
                Version | ContentRow => {
                    use crate::update::Tone;
                    let tone_color = |tone: Tone| match tone {
                        Tone::Muted => MUTED,
                        Tone::Normal => INK,
                        Tone::Ok => input::OK_GREEN,
                        Tone::Error => input::ERROR,
                    };
                    use crate::update::{ContentStatus as C, Status};
                    let ct = f == ContentRow;
                    let (text, tone) = if ct { info.content.row_label() } else { info.software.row_label() };
                    let version = if ct { info.content_version.to_string() } else { crate::update::VERSION.into() };
                    p.text(365, y + 2, label, 15, INK, true);
                    p.text(455, y + 2, &version, 13, MUTED, false);
                    p.text_fit(365, y + 43, 420, &text, 14, tone_color(tone), false);
                    if ct {
                        if let Some(button) = info.content.action() {
                            p.button(804, y + 6, 112, button, ContentAction, true);
                        }
                        if let C::Downloading(pct) = info.content {
                            p.rect(365, y + 58, 400, 4, 2, EDGE);
                            if pct > 0 {
                                p.rect(365, y + 58, 4 * pct as i32, 4, 2, RED);
                            }
                        }
                    } else {
                        let hint = if s.auto_update { "自动下载，下次启动时生效" } else { "手动检查后可重启更新" };
                        p.text(540, y + 2, hint, 13, MUTED, false);
                        if matches!(info.software, Status::Ready(_)) {
                            p.button(804, y + 6, 112, "重启更新", InstallUpdate, false);
                        }
                        if matches!(info.software, Status::Manual(_)) {
                            p.button(804, y + 6, 112, "手动下载", CheckUpdate, false);
                        }
                    }
                }
                _ => {
                    if f == Aside {
                        p.text_fit(565, y, 292, "仅跟随模式生效，键盘互动开启时暂停", 14, MUTED, false);
                    } else if f == Keys {
                        p.text(565, y, "只看大致区域，不记录按了什么键。", 14, MUTED, false);
                    } else if f == AutoUpdate {
                        p.text(565, y, "自动检查软件和新内容", 14, MUTED, false);
                    } else if f == AutoContent {
                        p.text(
                            565,
                            y,
                            if !s.auto_update {
                                "已关闭自动检查"
                            } else if s.auto_content {
                                "自动下载并生效，完成后提醒"
                            } else {
                                "先提醒，点击更新后再下载"
                            },
                            14,
                            MUTED,
                            false,
                        );
                    } else if f == Autostart {
                        if let Some(err) = &autostart.error {
                            p.text_fit(565, y, 292, err, 13, input::ERROR, false);
                        } else if !autostart.supported {
                            p.text_fit(565, y, 292, "当前系统暂不支持", 14, MUTED, false);
                        } else if autostart.disabled_by_system {
                            let label = if macos {
                                "已在系统设置登录项中禁用"
                            } else {
                                "已在任务管理器中禁用"
                            };
                            p.text_fit(565, y, 292, label, 14, MUTED, false);
                        } else {
                            p.text_fit(565, y, 292, "登录时自动在后台运行", 14, MUTED, false);
                        }
                    }
                    let on = match f {
                        AutoUpdate => s.auto_update,
                        AutoContent => s.auto_content,
                        Nap => s.naps,
                        Hide => s.hide_pointer,
                        Dot => s.show_dot,
                        Keys => s.keyboard_interact,
                        Aside => s.step_aside,
                        Fullscreen => s.hide_fullscreen,
                        Bat => s.bat_cursor,
                        IdleMoves => s.idle_moves,
                        ClickSound => s.click_sound,
                        Autostart => autostart.enabled,
                        Startup => s.open_settings_on_start,
                        _ => s.sounds,
                    };
                    p.rect(
                        872,
                        y - 12,
                        44,
                        24,
                        12,
                        if on && enabled {
                            RED
                        } else {
                            if enabled {
                                0xc3b9b1
                            } else {
                                EDGE
                            }
                        },
                    );
                    p.dot(if on { 904 } else { 884 }, y, 9, WHITE);
                    if enabled {
                        p.hit(344, y - 22, 592, 44, Toggle(f))
                    }
                }
            }
        }
    }
}
