use super::*;
use cat_effects::FontSet;
use std::collections::HashMap;
use tiny_skia::{
    FillRule, FilterQuality, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pattern, PixmapPaint, Point,
    SpreadMode, Stroke, Transform,
};
pub const INK: u32 = 0x362f2c;
pub const MUTED: u32 = 0x786b63;
pub const RED: u32 = BRAND;
pub const PALE: u32 = 0xffeee3;
pub const EDGE: u32 = 0xe9e1da;
pub const PAPER: u32 = 0xfcfaf6;
pub const WHITE: u32 = 0xffffff;
/// 服装图片的底色，比白色深一点，白色服装才看得清。
pub const TILE: u32 = 0xf6f1eb;
/// 预览里会动的部分：左、上、宽、高（288×298，保持 < 300×300 局部刷新预算）。
const STAGE: [f32; 4] = preview::STAGE_RECT;
/// 右侧独立内容区（顶部标题栏 `0..69` 与左侧预览卡片 `24..312` 均不在此范围内）。
pub const RIGHT_PANE: [f32; 4] = [320., 84., 640., 556.];
/// 动作卡片在 240×220 核心画布上的固定取景框（含顶部兔耳/高帽蹦跳与底部扑跃影子留白）。
pub const MOVE_CROP: [f32; 4] = [16., 14., 208., 192.];
/// 一次画面更新要提交到窗口的局部区域：平时只更新左侧预览；播放动作卡片时额外附带该卡片画面区。
pub struct Patches<'a> {
    pub main: (i32, i32, &'a Pixmap),
    pub extra: Option<(i32, i32, &'a Pixmap)>,
}
impl<'a> Patches<'a> {
    pub fn iter(&self) -> impl Iterator<Item = (i32, i32, &'a Pixmap)> {
        std::iter::once(self.main).chain(self.extra)
    }
}
/// 服装卡片上图片的大小。
pub const CARD: (i32, i32) = (108, 102);
/// 部位标签上小图的边长。
pub const TAB: i32 = 38;
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}
pub struct Canvas {
    base: Pixmap,
    frame: Pixmap,
    scale: f32,
    font: FontSet,
    bold: FontSet,
    gpu: cat_render::Offscreen,
    stage: Pixmap,
    expanded_stage: Option<Pixmap>,
    /// 复用单张动作卡片画面区缓冲，避免播放时按整窗大小拷贝或新建裁剪遮罩。
    move_buf: Option<Pixmap>,
    /// 复用右侧滚动内容区缓冲，滚动时仅提交右侧脏区 + 左侧预览，避免整窗重画与整窗上传。
    right_buf: Option<Pixmap>,
    /// 局部重画右侧时暂存 `x >= 320, y < 84` 的顶栏像素，保证 `base` 永远与整窗重画逐像素一致。
    top_backup: Vec<u8>,
    icons: HashMap<(String, bool, String), (Vec<(String, u32)>, Pixmap)>,
    /// 动作卡片静止态缩略图缓存（仅在角色、服装、毛色、描边或缩放变化时重新生成）。
    pub move_thumbs: HashMap<(String, String, u32, Option<u32>, String), (Vec<(String, u32)>, Pixmap)>,
    /// 玩具卡片静态图标缓存（内容包更新后自动清空重绘）。
    toy_icons: HashMap<String, Pixmap>,
    doll: Character,
    /// 每件服装在图片里的位置：中心和高度，单位是角色画布。
    crops: HashMap<String, [f32; 3]>,
    pub garments: HashMap<(String, Vec<u32>), [Pixmap; 2]>,
    pub hits: Vec<(Rect, Action)>,
}
use wardrobe::rgb;
fn font(bold: bool) -> Result<FontSet, String> {
    crate::fonts::ui_font(bold)
}
/// 试衣用的素色猫，只用来衬托服装。
fn doll() -> Character {
    let mut c = cat_core::builtins().into_iter().find(|c| c.id == "marmalade").expect("内置角色里有橘猫");
    if let Look::Quadruped(s) = &mut c.look {
        s.coat.pattern = cat_core::quadruped::Pattern::Solid;
        (s.coat.fur, s.coat.fur2) = (rgb(0xe0d8ce), rgb(0xe0d8ce));
        s.ears.inner = Some(rgb(0xd2c8bd));
        (s.eyes.color, s.eyes.pupil) = (rgb(0xf6f2ec), rgb(0xa79c92));
    }
    c
}
/// 从哪边看这个部位最清楚。
fn heading(slot: Slot) -> f32 {
    match slot {
        Slot::Body => -0.3,
        Slot::Back => 0.35,
        Slot::Feet => -0.6,
        _ => -1.15,
    }
}
/// 圆角矩形，上面和下面的圆角可以不同。
fn rounded([l, t, w, h]: [f32; 4], top: f32, bottom: f32) -> Path {
    let (r, b, m) = (l + w, t + h, w.min(h) / 2.);
    let (u, d) = (top.min(m), bottom.min(m));
    let mut p = PathBuilder::new();
    p.move_to(l + u, t);
    p.line_to(r - u, t);
    p.quad_to(r, t, r, t + u);
    p.line_to(r, b - d);
    p.quad_to(r, b, r - d, b);
    p.line_to(l + d, b);
    p.quad_to(l, b, l, b - d);
    p.line_to(l, t + u);
    p.quad_to(l, t, l + u, t);
    p.close();
    p.finish().unwrap()
}
fn paint(c: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
    p
}
impl Canvas {
    pub fn new(scale: f32, gpu: cat_render::Offscreen) -> Result<Self, String> {
        let base = Pixmap::new((960. * scale).round() as u32, (640. * scale).round() as u32).ok_or("窗口尺寸无效")?;
        Ok(Self {
            frame: base.clone(),
            stage: stage(scale)?,
            expanded_stage: None,
            move_buf: None,
            right_buf: None,
            top_backup: Vec::new(),
            base,
            scale,
            font: font(false)?,
            bold: font(true)?,
            gpu,
            icons: HashMap::new(),
            move_thumbs: HashMap::new(),
            toy_icons: HashMap::new(),
            doll: doll(),
            crops: HashMap::new(),
            garments: HashMap::new(),
            hits: vec![],
        })
    }
    pub fn gpu(&self) -> &cat_render::Offscreen {
        &self.gpu
    }
    pub fn scale(&self) -> f32 {
        self.scale
    }
    pub fn font(&self) -> &FontSet {
        &self.font
    }
    pub fn bold(&self) -> &FontSet {
        &self.bold
    }
    pub fn base_mut(&mut self) -> &mut Pixmap {
        &mut self.base
    }
    /// 换一个显卡设备，图片都重新画。
    pub fn replace_gpu(&mut self, gpu: cat_render::Offscreen) {
        self.gpu = gpu;
        self.clear_catalog_cache();
    }
    /// 内容包更新后清空角色、服装、动作和玩具缩略图缓存。
    pub fn clear_catalog_cache(&mut self) {
        self.icons.clear();
        self.move_thumbs.clear();
        self.toy_icons.clear();
        self.crops.clear();
        self.garments.clear();
    }
    /// 扩展管线就绪后清掉此前用基础管线缓存的角色小图与动作缩略图，下一帧重绘为完整效果。
    pub fn clear_icons(&mut self) {
        self.icons.clear();
        self.move_thumbs.clear();
    }
    pub fn resize(&mut self, scale: f32) -> bool {
        if (self.scale - scale).abs() < 0.001 {
            return false;
        }
        let base = Pixmap::new((960. * scale).round() as u32, (640. * scale).round() as u32);
        let (Some(base), Ok(stage)) = (base, stage(scale)) else { return false };
        self.stage = stage;
        self.expanded_stage = None;
        self.move_buf = None;
        self.right_buf = None;
        self.top_backup.clear();
        self.move_thumbs.clear();
        self.garments.clear();
        self.scale = scale;
        self.frame = base.clone();
        self.base = base;
        true
    }
    pub fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, a: Action) {
        self.hits.push((Rect { x, y, w, h }, a))
    }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let p = rounded([x, y, w, h].map(|v| v as f32), r as f32, r as f32);
        self.base.fill_path(&p, &paint(c), FillRule::Winding, Transform::from_scale(self.scale, self.scale), None)
    }
    pub fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, on: bool) {
        let z = if on { 2 } else { 1 };
        self.rect(x, y, w, h, 13, if on { RED } else { EDGE });
        self.rect(x + z, y + z, w - z * 2, h - z * 2, 13 - z, if on { PALE } else { WHITE })
    }
    pub fn dot(&mut self, x: i32, y: i32, r: i32, c: u32) {
        let p = PathBuilder::from_circle(x as f32, y as f32, r as f32).unwrap();
        self.base.fill_path(&p, &paint(c), FillRule::Winding, Transform::from_scale(self.scale, self.scale), None)
    }
    pub fn line(&mut self, pts: &[(i32, i32)], c: u32) {
        let mut p = PathBuilder::new();
        p.move_to(pts[0].0 as f32, pts[0].1 as f32);
        for &(x, y) in &pts[1..] {
            p.line_to(x as f32, y as f32)
        }
        self.base.stroke_path(
            &p.finish().unwrap(),
            &paint(c),
            &Stroke { width: 1.8, ..Default::default() },
            Transform::from_scale(self.scale, self.scale),
            None,
        )
    }
    pub fn text(&mut self, x: i32, y: i32, s: &str, n: i32, c: u32, b: bool) {
        // Negative x denotes centred alignment.
        let font = if b { &self.bold } else { &self.font };
        if let Some(t) = font.build_centered_text_path(s, n as f32) {
            let x = if x < 0 { -x as f32 } else { x as f32 + t.width / 2. };
            let k = self.scale;
            self.base.fill_path(
                &t.path,
                &paint(c),
                FillRule::Winding,
                Transform::from_row(k, 0., 0., -k, x * k, y as f32 * k),
                None,
            )
        }
    }
    pub fn width(&self, s: &str, n: i32) -> i32 {
        self.font.measure_text_width(s, n as f32).ceil() as i32
    }
    pub fn measure(&self, s: &str, n: i32, bold: bool) -> f32 {
        if bold { &self.bold } else { &self.font }.measure_text_width(s, n as f32)
    }
    /// 左对齐文字，超过宽度 `w` 时自动缩小字号，避免在高缩放下截断。
    pub fn text_fit(&mut self, x: i32, y: i32, w: i32, s: &str, n: i32, c: u32, b: bool) {
        let wide = self.measure(s, n, b);
        let size = if wide > w as f32 { ((n as f32 * w as f32 / wide).floor() as i32).max(10) } else { n };
        self.text(x, y, s, size, c, b)
    }
    /// 居中的文字，太长时缩小到 `w` 以内。
    pub fn label(&mut self, x: i32, y: i32, w: i32, s: &str, n: i32, c: u32) {
        let wide = self.bold.measure_text_width(s, n as f32);
        self.text(-x, y, s, if wide > w as f32 { (n as f32 * w as f32 / wide) as i32 } else { n }, c, true)
    }
    /// 从左到右或从上到下的渐变，`stops` 为颜色和透明度，间隔相等。
    pub fn gradient(&mut self, x: i32, y: i32, w: i32, h: i32, down: bool, stops: &[(u32, u8)]) {
        let [l, t, w, h] = [x, y, w, h].map(|v| v as f32);
        let last = (stops.len() - 1) as f32;
        let stops = stops.iter().enumerate().map(|(i, &(c, a))| {
            let [r, g, b] = [16, 8, 0].map(|s| (c >> s) as u8);
            GradientStop::new(i as f32 / last, tiny_skia::Color::from_rgba8(r, g, b, a))
        });
        let end = if down { Point::from_xy(l, t + h) } else { Point::from_xy(l + w, t) };
        let from = Point::from_xy(l, t);
        let Some(shader) = LinearGradient::new(from, end, stops.collect(), SpreadMode::Pad, Transform::identity())
        else {
            return;
        };
        let ts = Transform::from_scale(self.scale, self.scale);
        let path = rounded([l, t, w, h], 6., 6.);
        self.base.fill_path(&path, &Paint { shader, ..Default::default() }, FillRule::Winding, ts, None)
    }
    /// 右侧独立内容区在当前像素画布上的精确整数矩形。
    pub fn right_pane_bounds(&self) -> (i32, i32, u32, u32) {
        let x0 = (RIGHT_PANE[0] * self.scale).floor() as i32;
        let y0 = (RIGHT_PANE[1] * self.scale).floor() as i32;
        let w = self.base.width().saturating_sub(x0 as u32);
        let h = self.base.height().saturating_sub(y0 as u32);
        (x0, y0, w, h)
    }
    /// 局部重画右侧内容前备份 `x >= 320, y < 84` 顶部导航条像素。
    pub fn save_right_top(&mut self) {
        let (x0, y0, w, _) = self.right_pane_bounds();
        let rows = y0.max(0) as usize;
        let row_bytes = w as usize * 4;
        let stride = self.base.width() as usize * 4;
        let start = x0 as usize * 4;
        self.top_backup.resize(rows * row_bytes, 0);
        for (dst, src) in
            self.top_backup.chunks_exact_mut(row_bytes).zip(self.base.data().chunks_exact(stride).take(rows))
        {
            dst.copy_from_slice(&src[start..start + row_bytes]);
        }
    }
    /// 局部重画右侧内容后还原 `x >= 320, y < 84` 顶部导航条像素。
    pub fn restore_right_top(&mut self) {
        let (x0, y0, w, _) = self.right_pane_bounds();
        let rows = y0.max(0) as usize;
        let row_bytes = w as usize * 4;
        let stride = self.base.width() as usize * 4;
        let start = x0 as usize * 4;
        if self.top_backup.len() != rows * row_bytes {
            return;
        }
        for (src, dst) in
            self.top_backup.chunks_exact(row_bytes).zip(self.base.data_mut().chunks_exact_mut(stride).take(rows))
        {
            dst[start..start + row_bytes].copy_from_slice(src);
        }
    }
    /// 盖住 `y0..y` 区间内滚出去的内容，并裁剪从 `hit_start` 起新注册的命中区。
    pub fn cover_from(&mut self, x: i32, y0: i32, y: i32, hit_start: usize) {
        if y > y0 {
            self.rect(x, y0, 960 - x, y - y0, 0, PAPER);
        }
        let mut idx = hit_start;
        while idx < self.hits.len() {
            let r = &mut self.hits[idx].0;
            let cut = (y - r.y).max(0);
            r.y += cut;
            r.h -= cut;
            if r.h <= 0 {
                self.hits.remove(idx);
            } else {
                idx += 1;
            }
        }
    }
    pub fn button(&mut self, x: i32, y: i32, w: i32, s: &str, action: impl Into<Option<Action>>, on: bool) {
        self.panel(x, y, w, 34, false);
        let Some(a) = action.into() else {
            self.text(-x - w / 2, y + 17, s, 14, 0xb6aca5, true);
            return;
        };
        if on {
            self.rect(x, y, w, 34, 11, RED)
        }
        self.text(-x - w / 2, y + 17, s, 14, if on { WHITE } else { INK }, true);
        self.hit(x, y, w, 34, a)
    }
    pub fn check(&mut self, x: i32, y: i32) {
        self.dot(x, y, 10, RED);
        self.line(&[(x - 4, y), (x - 1, y + 3), (x + 5, y - 4)], WHITE)
    }
    /// 没穿时的标记。
    pub fn none(&mut self, x: i32, y: i32, r: i32) {
        let k = (r as f32 * 0.7) as i32;
        let circle = PathBuilder::from_circle(x as f32, y as f32, r as f32).unwrap();
        let stroke = Stroke { width: 1.8, ..Default::default() };
        let ts = Transform::from_scale(self.scale, self.scale);
        self.base.stroke_path(&circle, &paint(0xb5a79b), &stroke, ts, None);
        self.line(&[(x - k, y + k), (x + k, y - k)], 0xb5a79b)
    }
    /// 服装图片。`tab` 为部位标签上的小图，否则是卡片上的大图。
    pub fn garment(&mut self, g: &Garment, w: &Wardrobe, colors: &[u32], x: i32, y: i32, tab: bool) {
        let key = (g.id.clone(), colors.to_vec());
        if !self.garments.contains_key(&key) {
            // 交互式设置窗口里，扩展管线后台编译期间先画占位底块，避免切换换装页卡住窗口。
            if !self.gpu.renderer().sync_extras() && g.uses_extras() && !self.gpu.renderer().extras_ready() {
                self.gpu.renderer().warm_extras();
                let (w, h) = if tab { (TAB, TAB) } else { CARD };
                self.rect(x, y, w, h, 12, TILE);
                return;
            }
            // 拖动取色时每种颜色都会生成一份
            if self.garments.len() > 140 {
                self.garments.clear()
            }
            let Some(images) = self.photograph(g, w, colors) else { return };
            self.garments.insert(key.clone(), images);
        }
        let Some(p) = self.garments.get(&key).map(|v| &v[tab as usize]) else { return };
        let [l, t] = [x, y].map(|v| (v as f32 * self.scale).round());
        let ts = Transform::from_translate(l, t);
        let shader = Pattern::new(p.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1., ts);
        let r = 12. * self.scale;
        let path = rounded([l, t, p.width() as f32, p.height() as f32], r, if tab { r } else { 0. });
        let paint = Paint { shader, ..Default::default() };
        self.base.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None)
    }
    /// 给试衣猫穿上这一件，裁出服装附近，返回卡片和标签两种大小。
    fn photograph(&mut self, g: &Garment, w: &Wardrobe, colors: &[u32]) -> Option<[Pixmap; 2]> {
        let state = cat_core::State::still(cat_core::Act::Idle, 0.6, heading(g.slot), 1.6);
        let shoot = |colors: Option<&[u32]>, scale: f32| {
            let mut o = Outfit::default();
            if let Some(req) = &g.requires {
                if let Some(def_id) = req.default.as_deref() {
                    o.set(req.slot, Some(Worn::new(def_id)));
                }
            }
            if let Some(v) = colors {
                o.set(g.slot, Some(Worn { item: g.id.clone(), colors: v.iter().map(|&c| rgb(c)).collect() }))
            }
            self.gpu.dressed(&self.doll, &o, w, &state, scale).ok().map(|v| v.0)
        };
        let [cx, cy, high] = match self.crops.get(&g.id) {
            Some(v) => *v,
            None => {
                // 与没穿时逐点比较，变了的地方就是服装。用反差大的颜色，白色服装也能认出来
                let (bare, worn) = (shoot(None, 1.)?, shoot(Some(&[0xff00ff, 0x00c0ff]), 1.)?);
                let mut b = [f32::MAX, f32::MAX, 0., 0.];
                for ((x, y, p), q) in worn.enumerate_pixels().zip(bare.pixels()) {
                    if (0..4).any(|i| p[i].abs_diff(q[i]) > 60) {
                        let (x, y) = (x as f32, y as f32);
                        b = [b[0].min(x), b[1].min(y), b[2].max(x + 1.), b[3].max(y + 1.)]
                    }
                }
                if b[2] <= b[0] {
                    return None;
                }
                let ratio = CARD.0 as f32 / CARD.1 as f32;
                let high = ((b[3] - b[1]).max((b[2] - b[0]) / ratio) * 1.25).max(40.);
                let v = [(b[0] + b[2]) / 2., (b[1] + b[3]) / 2., high];
                self.crops.insert(g.id.clone(), v);
                v
            }
        };
        let [w, h] = [CARD.0, CARD.1].map(|v| (v as f32 * self.scale).round());
        let zoom = (h / high).clamp(1., 6.);
        let art = pixmap(shoot(Some(colors), zoom)?)?;
        let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };
        let mut card = Pixmap::new(w as u32, h as u32)?;
        card.fill(color(TILE));
        let k = h / high / zoom;
        let ts = Transform::from_row(k, 0., 0., k, w / 2. - cx * k * zoom, h / 2. - cy * k * zoom);
        card.draw_pixmap(0, 0, art.as_ref(), &paint, ts, None);
        // 先缩小一半再取样，小图不会有锯齿
        let mut half = Pixmap::new((w / 2.).ceil() as u32, (h / 2.).ceil() as u32)?;
        half.draw_pixmap(0, 0, card.as_ref(), &paint, Transform::from_scale(0.5, 0.5), None);
        let side = (TAB as f32 * self.scale).round();
        let mut tab = Pixmap::new(side as u32, side as u32)?;
        tab.fill(color(TILE));
        let k = side / (h / 2.);
        let ts = Transform::from_row(k, 0., 0., k, (side - w / 2. * k) / 2., 0.);
        tab.draw_pixmap(0, 0, half.as_ref(), &paint, ts, None);
        Some([card, tab])
    }
    fn render_puppet(
        &self,
        c: &Character,
        o: &Outfit,
        wardrobe: &Wardrobe,
        coat: &[(&str, [f32; 3])],
        outline: Option<(f32, Option<[f32; 3]>)>,
        state: &cat_core::State,
        scale: f32,
    ) -> Option<image::RgbaImage> {
        let mut puppet = cat_core::Puppet::with_wardrobe(c, wardrobe);
        puppet.wear(o, wardrobe);
        puppet.set_coat(coat.iter().copied());
        if let Some((width, color)) = outline {
            puppet.set_outline(width, color);
        }
        puppet.snap(state);
        let skin = self.gpu.load(c).ok()?;
        self.gpu.image(&puppet.draw(state), &skin, scale).ok()
    }
    #[allow(clippy::too_many_arguments)]
    fn render(
        &self,
        c: &Character,
        o: &Outfit,
        wardrobe: &Wardrobe,
        coat: &[(&str, [f32; 3])],
        t: f32,
        heading: f32,
        scale: f32,
        outline: Option<(f32, Option<[f32; 3]>)>,
    ) -> Option<Pixmap> {
        let state = cat_core::State::still(cat_core::Act::Idle, t, heading, 1.6);
        let img = self.render_puppet(c, o, wardrobe, coat, outline, &state, scale)?;
        let (w, h) = img.dimensions();
        let (mut l, mut r, mut u, mut b) = (w, 0, h, 0);
        for (x, y, p) in img.enumerate_pixels() {
            if p[3] > 4 {
                l = l.min(x);
                r = r.max(x);
                u = u.min(y);
                b = b.max(y)
            }
        }
        if l >= r || u >= b {
            return None;
        }
        pixmap(image::imageops::crop_imm(&img, l, u, r - l + 1, b - u + 1).to_image())
    }
    pub fn track(
        &mut self,
        surface: &std::sync::Arc<cat_core::TrackSurface>,
        footprints: &cat_core::FootprintLibrary,
        x: i32,
        y: i32,
    ) {
        use crate::prints::*;
        let k = self.scale;
        let (shape_id, paw) = footprints.paw_for("cat", false);
        let image = Stamp {
            seconds: 1,
            shape_id,
            paw,
            surface: surface.clone(),
            scale: 2. * k,
            angle: 0.,
            at: [0; 2],
            strength: 1.,
            speck: true,
        }
        .bitmap(0);
        blit(&mut self.base, &image, [x as f32 * k, y as f32 * k], [52. * k, 52. * k]);
    }
    pub fn toy(&mut self, spec: &cat_core::ToySpec, x: i32, y: i32) {
        let image = self.toy_icons.entry(spec.id().to_owned()).or_insert_with(|| {
            let img = cat_effects::render_toy_spec_icon(spec);
            let size = tiny_skia::IntSize::from_wh(img.width, img.height).unwrap();
            Pixmap::from_vec(img.data, size).unwrap()
        });
        let k = self.scale;
        blit(&mut self.base, image, [x as f32 * k, y as f32 * k], [49. * k, 39. * k])
    }
    #[allow(clippy::too_many_arguments)]
    pub fn icon(
        &mut self,
        c: &Character,
        o: &Outfit,
        wardrobe: &Wardrobe,
        coat: &[(&str, [f32; 3])],
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) {
        let key = (c.id.clone(), w > 70, format!("{o:?}"));
        let sig = coat_sig(coat);
        let hit = self.icons.get(&key).is_some_and(|(cached, _)| *cached == sig);
        if !hit {
            if self.icons.len() > 100 && !self.icons.contains_key(&key) {
                self.icons.clear()
            }
            if let Some(p) = self.render(c, o, wardrobe, coat, 0.6, if w > 70 { -1.15 } else { -0.68 }, 1.35, None) {
                self.icons.insert(key.clone(), (sig, p));
            }
        }
        if let Some((_, p)) = self.icons.get(&key) {
            let k = self.scale;
            blit(&mut self.base, p, [x as f32 * k, y as f32 * k], [w as f32 * k, h as f32 * k])
        }
    }
    /// 动作卡片的画面区背景（角色本身已绘制跟随动作移动的地面影子，此处不叠加静态假影）。
    pub fn move_stage_bg(&mut self, r: Rect, top_r: i32) {
        if let Some((x0, y0)) = self.paint_move_stage(r, top_r, None) {
            if let Some(buf) = &self.move_buf {
                let copy = PixmapPaint { blend_mode: tiny_skia::BlendMode::Source, ..Default::default() };
                self.base.draw_pixmap(x0, y0, buf.as_ref(), &copy, Transform::identity(), None);
            }
        }
    }
    /// 动作卡片静止时展示的代表帧，带缓存，不增加静止时的 CPU/显卡开销。
    #[allow(clippy::too_many_arguments)]
    pub fn move_thumb(
        &mut self,
        c: &Character,
        o: &Outfit,
        wardrobe: &Wardrobe,
        coat: &[(&str, [f32; 3])],
        outline: (f32, Option<[f32; 3]>),
        m: &cat_core::IdleMove,
        r: Rect,
        top_r: i32,
    ) {
        let outline_hex = outline.1.map(wardrobe::hex);
        let key = (c.id.clone(), format!("{o:?}"), (outline.0 * 100.).round() as u32, outline_hex, m.id().to_owned());
        let sig = coat_sig(coat);
        let hit = self.move_thumbs.get(&key).is_some_and(|(cached, _)| *cached == sig);
        if !hit {
            if self.move_thumbs.len() > 80 && !self.move_thumbs.contains_key(&key) {
                self.move_thumbs.clear();
            }
            let render_scale = ((r.h as f32 * self.scale) / MOVE_CROP[3]).clamp(1.0, 1.35);
            if let Some(img) =
                self.render_move_frame(c, o, wardrobe, coat, outline, Some(m), m.preview_at(), render_scale)
            {
                self.move_thumbs.insert(key.clone(), (sig, img));
            }
        }
        let img = self.move_thumbs.get(&key).map(|(_, p)| p.clone());
        if let Some((x0, y0)) = self.paint_move_stage(r, top_r, img.as_ref()) {
            if let Some(buf) = &self.move_buf {
                let copy = PixmapPaint { blend_mode: tiny_skia::BlendMode::Source, ..Default::default() };
                self.base.draw_pixmap(x0, y0, buf.as_ref(), &copy, Transform::identity(), None);
            }
        }
    }
    /// 在复用小缓冲里画出裁剪后的单张动作卡片画面区，不需要整窗遮罩。
    fn paint_move_stage(&mut self, r: Rect, top_r: i32, img: Option<&Pixmap>) -> Option<(i32, i32)> {
        let (x0, y0, w, h) = move_stage_bounds(r, self.scale)?;
        let reuse = self.move_buf.as_ref().is_some_and(|b| b.width() == w && b.height() == h);
        if !reuse {
            self.move_buf = Pixmap::new(w, h);
        }
        let buf = self.move_buf.as_mut()?;
        copy_background(buf, &self.base, x0, y0);
        let ts = Transform::from_row(self.scale, 0., 0., self.scale, -x0 as f32, -y0 as f32);
        let path = rounded([r.x as f32, r.y as f32, r.w as f32, r.h as f32], top_r as f32, 0.);
        buf.fill_path(&path, &paint(TILE), FillRule::Winding, ts, None);
        if let Some(p) = img {
            let (a, b) = (p.width() as f32, p.height() as f32);
            let (rw, rh) = (r.w as f32 * self.scale, r.h as f32 * self.scale);
            let s = (rw / a).min(rh / b);
            let at_x = (r.x as f32 + r.w as f32 * 0.5) * self.scale - x0 as f32;
            let at_y = (r.y as f32 + r.h as f32 * 0.5) * self.scale - y0 as f32;
            let tr = Transform::from_row(s, 0., 0., s, at_x - a * s / 2., at_y - b * s / 2.);
            buf.draw_pixmap(
                0,
                0,
                p.as_ref(),
                &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() },
                tr,
                None,
            );
        }
        Some((x0, y0))
    }
    #[allow(clippy::too_many_arguments)]
    fn render_move_frame(
        &self,
        c: &Character,
        o: &Outfit,
        wardrobe: &Wardrobe,
        coat: &[(&str, [f32; 3])],
        outline: (f32, Option<[f32; 3]>),
        m: Option<&cat_core::IdleMove>,
        t: f32,
        scale: f32,
    ) -> Option<Pixmap> {
        let state = match m {
            Some(mv) if t < mv.duration() => cat_core::State::still_idle_move(mv.clone(), t, -0.85),
            _ => cat_core::State::still(cat_core::Act::Idle, 0.6, -0.85, 1.6),
        };
        let img = self.render_puppet(c, o, wardrobe, coat, Some(outline), &state, scale)?;
        let (w, h) = img.dimensions();
        let l = (MOVE_CROP[0] * scale).round().clamp(0., (w.saturating_sub(1)) as f32) as u32;
        let u = (MOVE_CROP[1] * scale).round().clamp(0., (h.saturating_sub(1)) as f32) as u32;
        let cw = (MOVE_CROP[2] * scale).round().max(1.) as u32;
        let ch = (MOVE_CROP[3] * scale).round().max(1.) as u32;
        let cw = cw.min(w.saturating_sub(l)).max(1);
        let ch = ch.min(h.saturating_sub(u)).max(1);
        pixmap(image::imageops::crop_imm(&img, l, u, cw, ch).to_image())
    }
    /// 画出可互动预览里的角色（支持标准左侧舞台与放大预览弹层）；
    /// - `full = true`：提交整窗画面；
    /// - `right_dirty = true`：仅提交左侧预览舞台 + 右侧内容区（滚动时零整窗拷贝，左侧完全独立）；
    /// - 否则：仅提交左侧预览舞台，若动作页正在播放卡片则附带该卡片局部区。
    #[allow(clippy::too_many_arguments)]
    pub fn animate_preview(
        &mut self,
        preview: &mut preview::Preview,
        c: &Character,
        o: &Outfit,
        wardrobe: &Wardrobe,
        coat: &[(&str, [f32; 3])],
        outline: (f32, Option<[f32; 3]>),
        active_move: Option<(&cat_core::IdleMove, Rect, i32, f32)>,
        full: bool,
        right_dirty: bool,
    ) -> Patches<'_> {
        let copy = PixmapPaint { blend_mode: tiny_skia::BlendMode::Source, ..Default::default() };
        let zoomed = preview.zoomed();
        let mut rect = if zoomed { preview::ZOOM_STAGE_RECT } else { STAGE };
        // 转身时把角度胶囊并入同一块脏区，角色裁剪仍使用原舞台。
        if preview.orbiting() {
            rect[1] -= 40.;
            rect[3] += 40.;
        }
        let expanded = zoomed || preview.orbiting();
        let [x, y] = [rect[0], rect[1]].map(|v| (v * self.scale).round() as i32);

        if expanded {
            let [w, h] = [rect[2], rect[3]].map(|v| (v * self.scale).ceil() as u32 + 1);
            let reuse = self.expanded_stage.as_ref().is_some_and(|b| b.width() == w && b.height() == h);
            if !reuse {
                self.expanded_stage = Pixmap::new(w, h);
            }
            if let Some(buf) = self.expanded_stage.as_mut() {
                copy_background(buf, &self.base, x, y);
                preview.draw_live_into(buf, x, y, self.scale, &self.gpu, wardrobe, &self.bold);
            }
        } else {
            copy_background(&mut self.stage, &self.base, x, y);
            preview.draw_live_into(&mut self.stage, x, y, self.scale, &self.gpu, wardrobe, &self.bold);
        }

        let card_pos = if zoomed {
            None
        } else {
            active_move.and_then(|(mv, rect, top_r, mt)| {
                let render_scale = ((rect.h as f32 * self.scale) / MOVE_CROP[3]).clamp(1.0, 1.35);
                let img = self.render_move_frame(c, o, wardrobe, coat, outline, Some(mv), mt, render_scale);
                self.paint_move_stage(rect, top_r, img.as_ref())
            })
        };

        if full {
            let buf = if expanded { self.expanded_stage.as_ref().unwrap_or(&self.stage) } else { &self.stage };
            self.frame.data_mut().copy_from_slice(self.base.data());
            self.frame.draw_pixmap(x, y, buf.as_ref(), &copy, Transform::identity(), None);
            if let (Some((cx, cy)), Some(card)) = (card_pos, self.move_buf.as_ref()) {
                self.frame.draw_pixmap(cx, cy, card.as_ref(), &copy, Transform::identity(), None);
            }
            return Patches { main: (0, 0, &self.frame), extra: None };
        }

        if right_dirty && !zoomed {
            let (rx, ry, rw, rh) = self.right_pane_bounds();
            let reuse = self.right_buf.as_ref().is_some_and(|b| b.width() == rw && b.height() == rh);
            if !reuse {
                self.right_buf = Pixmap::new(rw, rh);
            }
            if let Some(rb) = self.right_buf.as_mut() {
                copy_background(rb, &self.base, rx, ry);
                if let (Some((cx, cy)), Some(card)) = (card_pos, self.move_buf.as_ref()) {
                    rb.draw_pixmap(cx - rx, cy - ry, card.as_ref(), &copy, Transform::identity(), None);
                }
            }
            let buf = if expanded { self.expanded_stage.as_ref().unwrap_or(&self.stage) } else { &self.stage };
            let extra = self.right_buf.as_ref().map(|rb| (rx, ry, rb));
            return Patches { main: (x, y, buf), extra };
        }

        let buf = if expanded { self.expanded_stage.as_ref().unwrap_or(&self.stage) } else { &self.stage };
        let extra = card_pos.and_then(|(cx, cy)| self.move_buf.as_ref().map(|buf| (cx, cy, buf)));
        Patches { main: (x, y, buf), extra }
    }
}
/// 预览背景只做整数平移，不需要插值或混色。边缘裁剪仍交给原来的绘制路径。
fn copy_background(dst: &mut Pixmap, base: &Pixmap, x: i32, y: i32) {
    if x < 0 || y < 0 || x as u32 + dst.width() > base.width() || y as u32 + dst.height() > base.height() {
        let copy = PixmapPaint { blend_mode: tiny_skia::BlendMode::Source, ..Default::default() };
        dst.draw_pixmap(-x, -y, base.as_ref(), &copy, Transform::identity(), None);
        return;
    }
    let stride = base.width() as usize * 4;
    let start = x as usize * 4;
    let len = dst.width() as usize * 4;
    let rows = base.data().chunks_exact(stride).skip(y as usize);
    for (out, row) in dst.data_mut().chunks_exact_mut(len).zip(rows) {
        out.copy_from_slice(&row[start..start + len]);
    }
}
fn coat_sig(coat: &[(&str, [f32; 3])]) -> Vec<(String, u32)> {
    coat.iter().map(|(k, rgb)| ((*k).to_owned(), wardrobe::hex(*rgb))).collect()
}
fn stage(scale: f32) -> Result<Pixmap, String> {
    let [w, h] = [STAGE[2], STAGE[3]].map(|v| (v * scale).ceil() as u32);
    Pixmap::new(w, h).ok_or("窗口尺寸无效".into())
}
fn move_stage_bounds(r: Rect, scale: f32) -> Option<(i32, i32, u32, u32)> {
    let top = r.y.max(actions::TOP);
    let bottom = (r.y + r.h).min(640);
    if bottom <= top || r.w <= 0 {
        return None;
    }
    let x0 = (r.x as f32 * scale).floor() as i32;
    let y0 = (top as f32 * scale).floor() as i32;
    let x1 = ((r.x + r.w) as f32 * scale).ceil() as i32;
    let y1 = (bottom as f32 * scale).ceil() as i32;
    let w = (x1 - x0).max(0) as u32;
    let h = (y1 - y0).max(0) as u32;
    (w > 0 && h > 0).then_some((x0, y0, w, h))
}
fn color(c: u32) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}
/// 预乘透明度，变成 tiny-skia 用的格式。
pub(super) fn pixmap(mut img: image::RgbaImage) -> Option<Pixmap> {
    for p in img.pixels_mut() {
        let a = p[3] as u16;
        for ch in &mut p.0[..3] {
            *ch = ((*ch as u16 * a) / 255) as u8
        }
    }
    let size = tiny_skia::IntSize::from_wh(img.width(), img.height())?;
    Pixmap::from_vec(img.into_raw(), size)
}
/// 等比缩放到 `size` 以内，中心放在 `at`，单位是像素。
fn blit(dst: &mut Pixmap, p: &Pixmap, at: [f32; 2], size: [f32; 2]) {
    let (a, b) = (p.width() as f32, p.height() as f32);
    let s = (size[0] / a).min(size[1] / b);
    let tr = Transform::from_row(s, 0., 0., s, at[0] - a * s / 2., at[1] - b * s / 2.);
    dst.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, tr, None)
}

#[cfg(test)]
pub(crate) fn save_pixmap_png(p: &Pixmap, path: impl AsRef<std::path::Path>) {
    let mut straight = vec![0u8; p.data().len()];
    for (src, dst) in p.data().chunks_exact(4).zip(straight.chunks_exact_mut(4)) {
        let a = src[3];
        if a == 255 {
            dst.copy_from_slice(src);
        } else if a > 0 {
            let af = f32::from(a) / 255.0;
            dst[0] = (f32::from(src[0]) / af).round().clamp(0.0, 255.0) as u8;
            dst[1] = (f32::from(src[1]) / af).round().clamp(0.0, 255.0) as u8;
            dst[2] = (f32::from(src[2]) / af).round().clamp(0.0, 255.0) as u8;
            dst[3] = a;
        }
    }
    image::RgbaImage::from_raw(p.width(), p.height(), straight).unwrap().save(path).unwrap();
}

#[test]
fn preview_background_matches_source_blend() {
    let mut base = Pixmap::new(960, 640).unwrap();
    for (i, pixel) in base.data_mut().chunks_exact_mut(4).enumerate() {
        let v = (i % 251) as u8;
        pixel.copy_from_slice(&[v, v / 2, 0, v]);
    }
    let copy = PixmapPaint { blend_mode: tiny_skia::BlendMode::Source, ..Default::default() };
    for (x, y, w, h) in [(24, 142, 288, 298), (64, 128, 833, 405), (501, 525, 173, 115), (500, 526, 173, 115)] {
        let mut actual = Pixmap::new(w, h).unwrap();
        actual.fill(tiny_skia::Color::WHITE);
        let mut expected = actual.clone();
        expected.draw_pixmap(-x, -y, base.as_ref(), &copy, Transform::identity(), None);
        copy_background(&mut actual, &base, x, y);
        assert!(actual.data() == expected.data(), "({x},{y}) {w}x{h}");
    }
}
