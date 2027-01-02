//! 内容更新、解压提醒和截图共用绘制入口。只在有提醒时加载字体。
use crate::pet_menu::{rgb_paint, rounded_rect, ACCENT, EDGE, INK, MUTED, WHITE};
use crate::update::ContentStatus as C;
use cat_effects::FontSet;
use cat_update::content::{Offer, SIDE};
use tiny_skia::{FillRule, FilterQuality, Pixmap, PixmapPaint, Transform};

pub struct Painter(FontSet, FontSet);
impl Painter {
    pub fn new() -> Result<Self, String> {
        Ok(Self(crate::fonts::ui_font(false)?, crate::fonts::ui_font(true)?))
    }
    pub fn draw(&self, k: f32, c: &C, offer: Option<&Offer>) -> Pixmap {
        self.card(k, Some((c, offer)))
    }

    pub fn temporary(&self, k: f32) -> Pixmap {
        self.card(k, None)
    }

    fn card(&self, k: f32, content: Option<(&C, Option<&Offer>)>) -> Pixmap {
        let mut p = Pixmap::new((384. * k).round() as u32, (278. * k).round() as u32).unwrap();
        let ts = Transform::from_scale(k, k);
        let rect = |p: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32| {
            p.fill_path(&rounded_rect([x, y, w, h], r), &rgb_paint(color), FillRule::Winding, ts, None)
        };
        let text = |p: &mut Pixmap, x: f32, y: f32, s: &str, n: f32, color: u32, bold: bool, align: f32, max: f32| {
            let f = if bold { &self.1 } else { &self.0 };
            if let Some(t) = f.build_centered_text_path(s, n) {
                let sx = k * (max / t.width).min(1.);
                p.fill_path(
                    &t.path,
                    &rgb_paint(color),
                    FillRule::Winding,
                    Transform::from_row(sx, 0., 0., -k, x * k + align * t.width * sx / 2., y * k),
                    None,
                )
            }
        };
        rect(&mut p, 8., 8., 368., 262., 19., EDGE);
        rect(&mut p, 9., 9., 366., 260., 18., WHITE);
        rect(&mut p, 28., 26., 36., 36., 12., ACCENT);
        for (x, y, r) in crate::studio::PAW {
            rect(&mut p, (28 + x - r) as f32, (26 + y - r) as f32, (2 * r) as f32, (2 * r) as f32, r as f32, WHITE);
        }
        let Some((c, offer)) = content else {
            text(&mut p, 76., 44., "请先解压 DeskPaw", 18., INK, true, 1., 280.);
            for (i, line) in [
                "程序正在临时文件夹中运行。",
                "系统清理时，更新和内容包可能会丢失。",
                "请先退出，把压缩包解压到固定文件夹，",
                "再从那里打开。你的设置会保留。",
            ].iter().enumerate() {
                text(&mut p, 28., 90. + 28. * i as f32, line, 15., INK, false, 1., 328.);
            }
            rect(&mut p, 28., 214., 328., 36., 11., ACCENT);
            text(&mut p, 192., 232., "知道了", 14., WHITE, true, 0., 310.);
            return p;
        };
        let (title, secondary, primary) = match c {
            C::Available(_) => ("DeskPaw 有新内容", "以后再说", "更新"),
            C::Downloading(_) => ("正在下载新内容", "后台下载", "取消"),
            C::Cancelled => ("下载已取消", "关闭", "重新下载"),
            C::Updated(_) => ("新内容已生效", "关闭", "查看新内容"),
            C::Checking => ("正在检查内容", "关闭", ""),
            _ => ("内容更新失败", "关闭", "重试"),
        };
        text(&mut p, 76., 44., title, 18., INK, true, 1., 280.);
        if let Some(o) = offer {
            text(&mut p, 28., 86., &o.summary, 15., INK, false, 1., 220.);
            text(&mut p, 356., 86., &format!("约 {} KB", o.size.div_ceil(1024)), 14., MUTED, false, -1., 100.);
            let n = o.images.len().min(if o.total > 4 { 3 } else { 4 });
            for (i, img) in o.images.iter().take(n).enumerate() {
                let x = 28. + 86. * i as f32;
                rect(&mut p, x, 107., 70., 64., 12., [0xfff0d9, 0xebf5f0, 0xffe9e6, 0xf6f1eb][i]);
                let mut thumb = Pixmap::new(SIDE, SIDE).unwrap();
                for (pixel, b) in thumb.pixels_mut().iter_mut().zip(img.chunks_exact(4)) {
                    *pixel = tiny_skia::ColorU8::from_rgba(b[0], b[1], b[2], b[3]).premultiply();
                }
                let s = 56. * k / SIDE as f32;
                p.draw_pixmap(
                    0,
                    0,
                    thumb.as_ref(),
                    &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() },
                    Transform::from_row(s, 0., 0., s, (x + 7.) * k, 111. * k),
                    None,
                );
            }
            if o.total > n {
                let x = 28. + 86. * n as f32;
                rect(&mut p, x, 107., 70., 64., 12., 0xf6f1eb);
                text(&mut p, x + 35., 139., &format!("+{}", o.total - n), 18., MUTED, true, 0., 66.);
            }
            if o.total == 0 {
                text(&mut p, 28., 138., &format!("内容版本 {}", o.version), 17., INK, true, 1., 328.);
            }
        }
        if let C::Downloading(v) = c {
            rect(&mut p, 28., 188., 270., 6., 3., EDGE);
            if *v > 0 {
                rect(&mut p, 28., 188., 2.7 * (*v as f32), 6., 3., ACCENT);
            }
            text(&mut p, 356., 191., &format!("{v}%"), 14., MUTED, true, -1., 52.);
        } else {
            let label = match c {
                C::Available(_) => "更新后即可使用，无需重启".into(),
                C::Updated(_) => "现在就可以使用，无需重启".into(),
                _ => c.row_label().0,
            };
            text(&mut p, 28., 190., &label, 13., MUTED, false, 1., 328.);
        }
        rect(&mut p, 28., 214., 158., 36., 11., EDGE);
        rect(&mut p, 29., 215., 156., 34., 10., WHITE);
        text(&mut p, 107., 232., secondary, 14., INK, true, 0., 150.);
        if !primary.is_empty() {
            rect(&mut p, 198., 214., 158., 36., 11., ACCENT);
            text(&mut p, 277., 232., primary, 14., WHITE, true, 0., 150.);
        }
        p
    }
}

#[cfg(test)]
#[test]
fn temporary_notice() {
    let dir = std::env::var_os("BUTTON_SHOTS");
    let painter = match Painter::new() {
        Ok(painter) => painter,
        Err(e) if e.contains("字体") && dir.is_none() => return,
        Err(e) => panic!("{e}"),
    };
    for z in [100, 150] {
        let image = painter.temporary(z as f32 / 100.);
        assert_eq!((image.width(), image.height()), (384 * z / 100, 278 * z / 100));
        if let Some(dir) = &dir {
            crate::studio::save_pixmap_png(&image, std::path::PathBuf::from(dir).join(format!("temporary-{z}.png")));
        }
    }
}
