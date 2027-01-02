//! macOS `.dmg` 安装画面渲染、启动位置检测与「移到应用程序」安全替换逻辑（无平台依赖，支持全平台单测）。
use cat_effects::FontSet;
use std::cell::{Cell, RefCell, RefMut};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path as SkPath, PathBuilder, Pixmap,
    Point, SpreadMode, Stroke, StrokeDash, Transform,
};

/// DMG 安装窗口逻辑尺寸（点）；渲染时以 2x（1200×760 px，144 DPI）输出以适配 Retina。
pub const DMG_WIDTH_PT: f32 = 600.0;
pub const DMG_HEIGHT_PT: f32 = 380.0;
pub const DMG_LEFT_ICON_PT: (f32, f32) = (165.0, 178.0);
pub const DMG_RIGHT_ICON_PT: (f32, f32) = (435.0, 178.0);

const PAPER: u32 = 0xfcfaf6;
const WARM_CARD: u32 = 0xf6f0e8;
const INK: u32 = 0x362f2c;
const MUTED: u32 = 0x786b63;
const BRAND: u32 = 0xd9512c;
const PALE: u32 = 0xffeee3;
const EDGE: u32 = 0xe5dcd3;
const WHITE: u32 = 0xffffff;

/// 当前 `.app` 的启动位置分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallSource {
    /// 已位于 `/Applications` 或 `~/Applications`。
    Applications,
    /// 从挂载的 `.dmg` / 只读磁盘映像（`/Volumes/...`）直接打开。
    DiskImage,
    /// 被 macOS Gatekeeper 隔离到随机临时路径（`.../AppTranslocation/...`）。
    Translocated,
    /// 从用户「下载」文件夹（`~/Downloads`）直接打开。
    Downloads,
    /// 从系统临时目录（`/tmp`、`/private/tmp`、`/var/folders`）直接打开。
    Temporary,
    /// 其他普通本地目录（如开发调试或用户自选文件夹）。
    Other,
}

impl InstallSource {
    /// 是否应在手动打开时弹出「请先拖到应用程序」提示。
    pub fn needs_move_prompt(self) -> bool {
        matches!(self, Self::DiskImage | Self::Translocated | Self::Downloads | Self::Temporary)
    }

    /// 提示弹窗里展示的来源中文说明。
    pub fn label(self) -> &'static str {
        match self {
            Self::Applications => "「应用程序」文件夹",
            Self::DiskImage => "磁盘映像安装包（只读位置）",
            Self::Translocated => "系统临时隔离位置",
            Self::Downloads => "「下载」文件夹",
            Self::Temporary => "系统临时目录",
            Self::Other => "当前位置",
        }
    }
}

/// 根据 `.app` 根目录路径与用户主目录判定启动来源。
pub fn classify_bundle(bundle_path: &Path, home: Option<&Path>) -> InstallSource {
    let raw = bundle_path.to_string_lossy();
    if raw.contains("/AppTranslocation/") {
        return InstallSource::Translocated;
    }
    if bundle_path.starts_with("/Applications") || bundle_path.starts_with("/private/Applications") {
        return InstallSource::Applications;
    }
    if let Some(h) = home {
        if bundle_path.starts_with(h.join("Applications")) {
            return InstallSource::Applications;
        }
        if bundle_path.starts_with(h.join("Downloads")) {
            return InstallSource::Downloads;
        }
    }
    if bundle_path.starts_with("/Volumes/") {
        return InstallSource::DiskImage;
    }
    if bundle_path.starts_with("/tmp")
        || bundle_path.starts_with("/private/tmp")
        || bundle_path.starts_with("/var/folders")
        || bundle_path.starts_with("/private/var/folders")
    {
        return InstallSource::Temporary;
    }
    InstallSource::Other
}

/// 「请先拖到应用程序」提示的标题与正文。
pub fn prompt_copy(source: InstallSource) -> (&'static str, String) {
    let title = "请先将 DeskPaw 移到「应用程序」";
    let body = format!(
        "你当前正从{}直接打开 DeskPaw。\n建议先将 DeskPaw.app 移到「应用程序」文件夹再使用，这样设置、开机自启动和自动更新才能正常工作。",
        source.label()
    );
    (title, body)
}

/// 移动失败时的详细手动指引文案。
pub fn failure_guide(reason: &str) -> String {
    format!(
        "未能自动移到「应用程序」（{reason}），原文件已完整保留。\n\n请按以下步骤手动安装：\n1. 打开 DeskPaw 安装窗口（或在访达中找到 DeskPaw.app）\n2. 将 DeskPaw.app 拖到「应用程序」文件夹\n3. 从「应用程序」中打开 DeskPaw"
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum InstallError {
    InvalidBundle,
    AlreadyExists(PathBuf),
    Io(String),
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidBundle => write!(f, "未找到完整的应用包"),
            Self::AlreadyExists(p) => write!(f, "目标位置已存在 {}", p.display()),
            Self::Io(msg) => write!(f, "{msg}"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct InstallResult {
    pub target: PathBuf,
    pub replaced: bool,
    pub cleaned_source: bool,
}

/// 将 `src_bundle`（如 `/Volumes/DeskPaw/DeskPaw.app`）安全复制到 `apps_dir/DeskPaw.app`。
///
/// - 若目标已存在且 `allow_replace == false`，立即返回 `Err(InstallError::AlreadyExists)` 供调用方先询问用户；
/// - 先复制到同目录临时暂存目录，校验主可执行文件后再原子交换，替换失败时自动恢复旧版；
/// - 任何错误发生时，源文件与目标旧版均保持完整不丢失；
/// - 仅当 `remove_source == true` 且新位置安装验证成功后才清理源文件（调用方只应对可写下载目录开启）。
pub fn install_app_bundle(
    src_bundle: &Path,
    apps_dir: &Path,
    allow_replace: bool,
    remove_source: bool,
) -> Result<InstallResult, InstallError> {
    let bundle_name = src_bundle
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.ends_with(".app") && n.len() > 4)
        .ok_or(InstallError::InvalidBundle)?;
    if !src_bundle.join("Contents/MacOS/deskpaw").is_file() {
        return Err(InstallError::InvalidBundle);
    }

    let target = apps_dir.join(bundle_name);
    if target == src_bundle {
        return Ok(InstallResult { target, replaced: false, cleaned_source: false });
    }
    if target.exists() && !allow_replace {
        return Err(InstallError::AlreadyExists(target));
    }

    fs::create_dir_all(apps_dir).map_err(|e| InstallError::Io(format!("无法访问应用程序目录：{e}")))?;

    let pid = std::process::id();
    let staging = apps_dir.join(format!(".{bundle_name}.staging.{pid}"));
    let backup = apps_dir.join(format!(".{bundle_name}.backup.{pid}"));
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }

    if let Err(e) = copy_dir_recursive(src_bundle, &staging) {
        let _ = fs::remove_dir_all(&staging);
        return Err(InstallError::Io(format!("复制应用失败：{e}")));
    }
    if !staging.join("Contents/MacOS/deskpaw").is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err(InstallError::Io("复制后的应用包不完整".into()));
    }

    let replaced = target.exists();
    if replaced {
        if let Err(e) = fs::rename(&target, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(InstallError::Io(format!("无法备份旧版应用：{e}")));
        }
        if let Err(e) = fs::rename(&staging, &target) {
            let _ = fs::rename(&backup, &target);
            let _ = fs::remove_dir_all(&staging);
            return Err(InstallError::Io(format!("无法写入新版应用：{e}")));
        }
        let _ = fs::remove_dir_all(&backup);
    } else if let Err(e) = fs::rename(&staging, &target) {
        let _ = fs::remove_dir_all(&staging);
        return Err(InstallError::Io(format!("无法写入应用程序目录：{e}")));
    }

    let cleaned_source = if remove_source && target.join("Contents/MacOS/deskpaw").is_file() {
        fs::remove_dir_all(src_bundle).is_ok()
    } else {
        false
    };

    Ok(InstallResult { target, replaced, cleaned_source })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let link_target = fs::read_link(src)?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(link_target, dst)?;
        }
        #[cfg(not(unix))]
        {
            let _ = link_target;
            return Err(io::Error::new(io::ErrorKind::Unsupported, "symlink unsupported"));
        }
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_dir_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        #[cfg(unix)]
        {
            let _ = fs::set_permissions(dst, meta.permissions());
        }
        return Ok(());
    }
    fs::copy(src, dst)?;
    #[cfg(unix)]
    {
        fs::set_permissions(dst, meta.permissions())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 自制 DMG 安装背景与预览图绘制（100% 原创矢量图形 + 本地 CJK 字体，无外部素材）
// ---------------------------------------------------------------------------

fn rgba_paint(hex: u32, alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, alpha);
    p.anti_alias = true;
    p
}

fn rounded_rect([l, t, w, h]: [f32; 4], r: f32) -> SkPath {
    let m = r.min(w * 0.5).min(h * 0.5);
    let (right, bot) = (l + w, t + h);
    let mut pb = PathBuilder::new();
    pb.move_to(l + m, t);
    pb.line_to(right - m, t);
    pb.quad_to(right, t, right, t + m);
    pb.line_to(right, bot - m);
    pb.quad_to(right, bot, right - m, bot);
    pb.line_to(l + m, bot);
    pb.quad_to(l, bot, l, bot - m);
    pb.line_to(l, t + m);
    pb.quad_to(l, t, l + m, t);
    pb.close();
    pb.finish().unwrap()
}

fn fill_rrect(pm: &mut Pixmap, scale: f32, rect: [f32; 4], r: f32, hex: u32, alpha: u8) {
    let p = rounded_rect(rect, r);
    pm.fill_path(&p, &rgba_paint(hex, alpha), FillRule::Winding, Transform::from_scale(scale, scale), None);
}

fn stroke_rrect(pm: &mut Pixmap, scale: f32, rect: [f32; 4], r: f32, hex: u32, alpha: u8, width: f32, dashed: bool) {
    let p = rounded_rect(rect, r);
    let mut stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    if dashed {
        stroke.dash = StrokeDash::new(vec![7.0, 6.0], 0.0);
    }
    pm.stroke_path(&p, &rgba_paint(hex, alpha), &stroke, Transform::from_scale(scale, scale), None);
}

fn fill_circle(pm: &mut Pixmap, scale: f32, cx: f32, cy: f32, r: f32, hex: u32, alpha: u8) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
        pm.fill_path(&p, &rgba_paint(hex, alpha), FillRule::Winding, Transform::from_scale(scale, scale), None);
    }
}

fn draw_text_centered(pm: &mut Pixmap, scale: f32, font: &FontSet, cx: f32, cy: f32, text: &str, size: f32, hex: u32) {
    if let Some(t) = font.build_centered_text_path(text, size) {
        let ts = Transform::from_row(scale, 0.0, 0.0, -scale, cx * scale, cy * scale);
        pm.fill_path(&t.path, &rgba_paint(hex, 255), FillRule::Winding, ts, None);
    }
}

fn draw_text_left(pm: &mut Pixmap, scale: f32, font: &FontSet, x: f32, cy: f32, text: &str, size: f32, hex: u32) {
    if let Some(t) = font.build_centered_text_path(text, size) {
        let ts = Transform::from_row(scale, 0.0, 0.0, -scale, (x + t.width * 0.5) * scale, cy * scale);
        pm.fill_path(&t.path, &rgba_paint(hex, 255), FillRule::Winding, ts, None);
    }
}

/// 绘制与 `crates/app/build.rs` 和 `scripts/package-macos.sh` 完全一致的 DeskPaw 品牌爪印图标。
fn draw_paw_icon(pm: &mut Pixmap, scale: f32, cx: f32, cy: f32, side: f32) {
    let l = cx - side * 0.5;
    let t = cy - side * 0.5;
    // 轻微底部投影
    fill_rrect(pm, scale, [l + 2.0, t + 4.0, side - 4.0, side - 2.0], side * 0.24, 0x362f2c, 28);
    // 品牌圆角底块（与 36 格几何一致）
    let grad_stops = vec![
        GradientStop::new(0.0, Color::from_rgba8(0xe6, 0x5f, 0x39, 255)),
        GradientStop::new(1.0, Color::from_rgba8(0xc9, 0x45, 0x22, 255)),
    ];
    let bg_path = rounded_rect([l, t, side, side], side * 0.24);
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(cx, t),
        Point::from_xy(cx, t + side),
        grad_stops,
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint { shader, anti_alias: true, ..Default::default() };
        pm.fill_path(&bg_path, &paint, FillRule::Winding, Transform::from_scale(scale, scale), None);
    } else {
        fill_rrect(pm, scale, [l, t, side, side], side * 0.24, BRAND, 255);
    }
    let unit = side / 36.0;
    for &(ax, ay, ar) in &crate::studio::PAW {
        fill_circle(pm, scale, l + ax as f32 * unit, t + ay as f32 * unit, ar as f32 * unit, WHITE, 255);
    }
}

/// 绘制 macOS 风格「应用程序」文件夹图标（自绘矢量，仅用于渲染预览图）。
fn draw_applications_folder_icon(pm: &mut Pixmap, scale: f32, cx: f32, cy: f32, side: f32) {
    let l = cx - side * 0.5;
    let t = cy - side * 0.43;
    let w = side;
    let h = side * 0.80;
    // 底部柔和阴影
    fill_rrect(pm, scale, [l + 3.0, t + 10.0, w - 6.0, h - 4.0], 11.0, 0x2c4a70, 32);
    // 文件夹后盖与顶耳
    fill_rrect(pm, scale, [l, t, w * 0.42, h * 0.30], 7.0, 0x56a3f5, 255);
    fill_rrect(pm, scale, [l, t + h * 0.12, w, h * 0.88], 10.0, 0x62b0ff, 255);
    // 前盖渐变
    let front = rounded_rect([l, t + h * 0.20, w, h * 0.80], 10.0);
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(cx, t + h * 0.20),
        Point::from_xy(cx, t + h),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(0x7d, 0xc3, 0xff, 255)),
            GradientStop::new(1.0, Color::from_rgba8(0x4a, 0x98, 0xee, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint { shader, anti_alias: true, ..Default::default() };
        pm.fill_path(&front, &paint, FillRule::Winding, Transform::from_scale(scale, scale), None);
    }
    // 居中的极简 "A" 应用程序徽标
    let mut pb = PathBuilder::new();
    let ay_top = t + h * 0.39;
    let ay_bot = t + h * 0.81;
    let half = w * 0.15;
    pb.move_to(cx - half, ay_bot);
    pb.line_to(cx, ay_top);
    pb.line_to(cx + half, ay_bot);
    pb.move_to(cx - half * 0.62, ay_top + (ay_bot - ay_top) * 0.66);
    pb.line_to(cx + half * 0.62, ay_top + (ay_bot - ay_top) * 0.66);
    if let Some(path) = pb.finish() {
        let stroke = Stroke { width: 4.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&path, &rgba_paint(0x286cb8, 175), &stroke, Transform::from_scale(scale, scale), None);
    }
}

/// 绘制 600×380 pt（默认 2x = 1200×760 px）的自制 DMG 安装背景图。
pub fn render_dmg_background(scale: f32) -> Result<Pixmap, String> {
    let font = crate::fonts::ui_font(false)?;
    let bold = crate::fonts::ui_font(true)?;
    let w = (DMG_WIDTH_PT * scale).round() as u32;
    let h = (DMG_HEIGHT_PT * scale).round() as u32;
    let mut pm = Pixmap::new(w, h).ok_or("无法创建 DMG 背景画布")?;
    paint_dmg_background(&mut pm, scale, &font, &bold, 0.0);
    Ok(pm)
}

fn paint_dmg_background(pm: &mut Pixmap, scale: f32, font: &FontSet, bold: &FontSet, y_off: f32) {
    // 暖纸背景渐变
    let bg = rounded_rect([0.0, y_off, DMG_WIDTH_PT, DMG_HEIGHT_PT], 0.0);
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, y_off),
        Point::from_xy(0.0, y_off + DMG_HEIGHT_PT),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(0xfe, 0xfc, 0xf8, 255)),
            GradientStop::new(1.0, Color::from_rgba8(0xf7, 0xf0, 0xe7, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint { shader, anti_alias: false, ..Default::default() };
        pm.fill_path(&bg, &paint, FillRule::Winding, Transform::from_scale(scale, scale), None);
    } else {
        fill_rrect(pm, scale, [0.0, y_off, DMG_WIDTH_PT, DMG_HEIGHT_PT], 0.0, PAPER, 255);
    }

    // 柔和角落装饰圆斑（低对比度暖杏色）
    fill_circle(pm, scale, 48.0, y_off + 46.0, 92.0, PALE, 130);
    fill_circle(pm, scale, 560.0, y_off + 338.0, 108.0, PALE, 120);

    // 顶部品牌标题行（按实测宽度水平居中）
    let title = "DeskPaw（桌爪）";
    let title_w = bold.measure_text_width(title, 18.0);
    let icon_side = 26.0;
    let gap = 10.0;
    let start_x = (DMG_WIDTH_PT - (icon_side + gap + title_w)) * 0.5;
    draw_paw_icon(pm, scale, start_x + icon_side * 0.5, y_off + 48.0, icon_side);
    draw_text_left(pm, scale, bold, start_x + icon_side + gap, y_off + 48.0, title, 18.0, INK);

    // 左右两个图标底座卡片（精准对齐 Finder 图标坐标 165,178 与 435,178）
    let (lx, ly) = DMG_LEFT_ICON_PT;
    let (rx, ry) = DMG_RIGHT_ICON_PT;
    fill_rrect(pm, scale, [lx - 76.0, y_off + ly - 74.0, 152.0, 168.0], 24.0, WHITE, 220);
    stroke_rrect(pm, scale, [lx - 76.0, y_off + ly - 74.0, 152.0, 168.0], 24.0, EDGE, 255, 1.5, false);

    fill_rrect(pm, scale, [rx - 76.0, y_off + ry - 74.0, 152.0, 168.0], 24.0, WARM_CARD, 230);
    stroke_rrect(pm, scale, [rx - 76.0, y_off + ry - 74.0, 152.0, 168.0], 24.0, BRAND, 165, 2.0, true);

    // 中间醒目的自制橙红向右引导箭头
    let ay = y_off + 178.0;
    // 柔和箭头胶囊底纹
    fill_rrect(pm, scale, [252.0, ay - 22.0, 96.0, 44.0], 22.0, PALE, 220);
    let mut shaft = PathBuilder::new();
    shaft.move_to(268.0, ay);
    shaft.line_to(328.0, ay);
    if let Some(p) = shaft.finish() {
        let stroke = Stroke { width: 5.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&p, &rgba_paint(BRAND, 255), &stroke, Transform::from_scale(scale, scale), None);
    }
    let mut head = PathBuilder::new();
    head.move_to(314.0, ay - 12.0);
    head.line_to(331.0, ay);
    head.line_to(314.0, ay + 12.0);
    if let Some(p) = head.finish() {
        let stroke = Stroke { width: 5.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&p, &rgba_paint(BRAND, 255), &stroke, Transform::from_scale(scale, scale), None);
    }

    // 底部一句清晰的中文引导文案
    draw_text_centered(
        pm,
        scale,
        bold,
        DMG_WIDTH_PT * 0.5,
        y_off + 314.0,
        "将 DeskPaw 拖到右侧「应用程序」完成安装",
        16.5,
        INK,
    );
    draw_text_centered(
        pm,
        scale,
        font,
        DMG_WIDTH_PT * 0.5,
        y_off + 344.0,
        "首次打开被拦截：系统设置 → 隐私与安全性 → 仍要打开",
        12.0,
        MUTED,
    );
}

/// 绘制完整的 DMG 安装窗口预览图（含 Finder 标题栏、自制背景与左右图标，供用户看图确认）。
pub fn render_dmg_window_preview(scale: f32) -> Result<Pixmap, String> {
    let font = crate::fonts::ui_font(false)?;
    let bold = crate::fonts::ui_font(true)?;
    let title_h = 32.0f32;
    let total_w = DMG_WIDTH_PT;
    let total_h = DMG_HEIGHT_PT + title_h;
    let mut pm = Pixmap::new((total_w * scale).round() as u32, (total_h * scale).round() as u32)
        .ok_or("无法创建 DMG 预览画布")?;

    // 真实 DMG 背景内容（先画背景，再画顶部访达标题栏以防角落柔光溢出）
    paint_dmg_background(&mut pm, scale, &font, &bold, title_h);

    // macOS 访达标题栏
    fill_rrect(&mut pm, scale, [0.0, 0.0, total_w, title_h], 0.0, 0xf2eee9, 255);
    fill_rrect(&mut pm, scale, [0.0, title_h - 1.0, total_w, 1.0], 0.0, 0xdcd4cb, 255);
    fill_circle(&mut pm, scale, 18.0, 16.0, 6.0, 0xff5f57, 255);
    fill_circle(&mut pm, scale, 38.0, 16.0, 6.0, 0xfebc2e, 255);
    fill_circle(&mut pm, scale, 58.0, 16.0, 6.0, 0x28c840, 255);
    draw_text_centered(&mut pm, scale, &bold, total_w * 0.5, 16.0, "DeskPaw", 13.5, INK);

    // 左侧 DeskPaw.app 图标与名称
    let (lx, ly) = DMG_LEFT_ICON_PT;
    draw_paw_icon(&mut pm, scale, lx, title_h + ly - 10.0, 92.0);
    draw_text_centered(&mut pm, scale, &bold, lx, title_h + ly + 58.0, "DeskPaw.app", 13.5, INK);

    // 右侧「应用程序」文件夹替身图标与名称
    let (rx, ry) = DMG_RIGHT_ICON_PT;
    draw_applications_folder_icon(&mut pm, scale, rx, title_h + ry - 10.0, 94.0);
    // 替身小箭头角标
    fill_rrect(&mut pm, scale, [rx - 44.0, title_h + ry + 18.0, 18.0, 18.0], 4.0, WHITE, 240);
    let mut alias = PathBuilder::new();
    alias.move_to(rx - 39.0, title_h + ry + 31.0);
    alias.quad_to(rx - 39.0, title_h + ry + 23.0, rx - 30.0, title_h + ry + 23.0);
    if let Some(p) = alias.finish() {
        let st = Stroke { width: 2.0, line_cap: LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &rgba_paint(INK, 230), &st, Transform::from_scale(scale, scale), None);
    }
    draw_text_centered(&mut pm, scale, &bold, rx, title_h + ry + 58.0, "应用程序", 13.5, INK);

    Ok(pm)
}

/// 绘制「请先拖到应用程序」原生 `NSAlert` 弹窗的渲染示意图（供用户看图确认文案与按钮布局）。
pub fn render_move_prompt_preview(scale: f32) -> Result<Pixmap, String> {
    let font = crate::fonts::ui_font(false)?;
    let bold = crate::fonts::ui_font(true)?;
    let w = 480.0f32;
    let h = 376.0f32;
    let mut pm = Pixmap::new((w * scale).round() as u32, (h * scale).round() as u32).ok_or("无法创建提示预览画布")?;

    // 柔和桌面背景
    fill_rrect(&mut pm, scale, [0.0, 0.0, w, h], 0.0, 0xeae4dc, 255);
    // macOS 对话框卡片与投影
    let card = [44.0, 26.0, 392.0, 324.0];
    fill_rrect(&mut pm, scale, [card[0] + 2.0, card[1] + 6.0, card[2] - 4.0, card[3]], 16.0, 0x201814, 34);
    fill_rrect(&mut pm, scale, card, 16.0, 0xf8f7f5, 255);
    stroke_rrect(&mut pm, scale, card, 16.0, 0xd8d2ca, 255, 1.0, false);

    // 顶部 DeskPaw 图标
    draw_paw_icon(&mut pm, scale, w * 0.5, 80.0, 62.0);

    // 标题与正文（直接复用 prompt_copy，保证文案一致）
    let (title, _body) = prompt_copy(InstallSource::DiskImage);
    draw_text_centered(&mut pm, scale, &bold, w * 0.5, 134.0, title, 15.5, INK);

    let lines = [
        "你当前正从磁盘映像安装包（只读位置）直接打开 DeskPaw。",
        "建议先将 DeskPaw.app 移到「应用程序」文件夹再使用，",
        "这样设置、开机自启动和自动更新才能正常工作。",
    ];
    for (i, line) in lines.iter().enumerate() {
        draw_text_centered(&mut pm, scale, &font, w * 0.5, 164.0 + i as f32 * 20.0, line, 12.2, MUTED);
    }

    // macOS NSAlert 纵向堆叠按钮（默认高亮按钮在最上）
    let bx = 68.0;
    let bw = 344.0;
    let bh = 30.0;
    // 主按钮：移到应用程序（macOS 系统蓝高亮）
    fill_rrect(&mut pm, scale, [bx, 232.0, bw, bh], 7.0, 0x0a84ff, 255);
    draw_text_centered(&mut pm, scale, &bold, w * 0.5, 247.0, "移到应用程序", 13.5, WHITE);

    // 次按钮：这次先直接用
    fill_rrect(&mut pm, scale, [bx, 270.0, bw, bh], 7.0, 0xe8e5e0, 255);
    stroke_rrect(&mut pm, scale, [bx, 270.0, bw, bh], 7.0, 0xd4cfc8, 255, 0.8, false);
    draw_text_centered(&mut pm, scale, &font, w * 0.5, 285.0, "这次先直接用", 13.5, INK);

    // 第三按钮：退出
    fill_rrect(&mut pm, scale, [bx, 306.0, bw, bh], 7.0, 0xe8e5e0, 255);
    stroke_rrect(&mut pm, scale, [bx, 306.0, bw, bh], 7.0, 0xd4cfc8, 255, 0.8, false);
    draw_text_centered(&mut pm, scale, &font, w * 0.5, 321.0, "退出", 13.5, INK);

    Ok(pm)
}

/// 将 tiny-skia 预乘 RGBA Pixmap 编码为带可选 `pHYs` DPI 块的标准 PNG 字节。
fn encode_png_with_dpi(pm: &Pixmap, dpi: Option<u32>) -> Result<Vec<u8>, String> {
    let mut straight = vec![0u8; pm.data().len()];
    for (src, dst) in pm.data().chunks_exact(4).zip(straight.chunks_exact_mut(4)) {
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
    let img = image::RgbaImage::from_raw(pm.width(), pm.height(), straight).ok_or("图像尺寸无效")?;
    let mut buf = Vec::new();
    img.write_to(&mut io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .map_err(|e| format!("PNG 编码失败：{e}"))?;
    if let Some(dpi) = dpi {
        buf = inject_png_phys(&buf, dpi)?;
    }
    Ok(buf)
}

/// 在 PNG 的 `IHDR` 块之后插入标准 `pHYs` 块（如 144 DPI = 5669 px/m），使 Finder 按 2x Retina 尺寸展示背景图。
fn inject_png_phys(png: &[u8], dpi: u32) -> Result<Vec<u8>, String> {
    if png.len() < 33 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return Err("无效的 PNG 头部".into());
    }
    let ihdr_len = u32::from_be_bytes(png[8..12].try_into().unwrap()) as usize;
    let insert_at = 8 + 4 + 4 + ihdr_len + 4;
    if insert_at > png.len() {
        return Err("无效的 PNG IHDR 长度".into());
    }
    let ppm = ((f64::from(dpi) / 0.0254).round() as u32).to_be_bytes();
    let mut chunk_data = [0u8; 9];
    chunk_data[0..4].copy_from_slice(&ppm);
    chunk_data[4..8].copy_from_slice(&ppm);
    chunk_data[8] = 1; // meters
    let crc = png_crc32(b"pHYs", &chunk_data);

    let mut out = Vec::with_capacity(png.len() + 21);
    out.extend_from_slice(&png[..insert_at]);
    out.extend_from_slice(&(9u32).to_be_bytes());
    out.extend_from_slice(b"pHYs");
    out.extend_from_slice(&chunk_data);
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&png[insert_at..]);
    Ok(out)
}

fn png_crc32(tag: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in tag.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// 点击程序坞图标 / 菜单「设置…」时的重入调度决策。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReopenAction {
    /// 当前无模态框阻塞且主状态可独占借用：立即打开或置前设置窗口。
    OpenStudioNow,
    /// 模态提示框打开中或主状态正被借用：激活应用把提示框带到最前，关闭后再补开设置窗口。
    ActivateModalAndDefer,
}

/// 收到程序坞右键「退出」或 Cmd+Q 时的重入调度决策。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminateAction {
    /// 无模态框阻塞且主状态可安全借用：立即清理资源并退出（`TerminateNow`）。
    CleanupAndTerminateNow,
    /// 模态提示框打开中或主状态正被借用：中止模态框并延后由主循环清理退出（`TerminateCancel`）。
    AbortModalAndDeferQuit,
}

/// 保护 `DeskPawController` 在模态 `NSAlert.runModal()` 嵌套事件循环期间不发生 `RefCell` 重入 panic。
#[derive(Default)]
pub struct ModalGate {
    modal_depth: Cell<usize>,
    pending_reopen: Cell<bool>,
}

/// RAII 模态作用域守卫，离开作用域（含异常展开）时自动递减深度计数。
pub struct ModalGuard<'a> {
    gate: &'a ModalGate,
}

impl Drop for ModalGuard<'_> {
    fn drop(&mut self) {
        self.gate.modal_depth.set(self.gate.modal_depth.get().saturating_sub(1));
    }
}

impl ModalGate {
    pub fn enter_modal(&self) -> ModalGuard<'_> {
        self.modal_depth.set(self.modal_depth.get().saturating_add(1));
        ModalGuard { gate: self }
    }

    pub fn is_modal(&self) -> bool {
        self.modal_depth.get() > 0
    }

    /// 定时器心跳入口：模态框打开期间或主状态已借出时直接跳过，绝不 panic。
    pub fn try_borrow_for_tick<'a, T>(&self, state: &'a RefCell<Option<T>>) -> Option<RefMut<'a, Option<T>>> {
        if self.is_modal() {
            return None;
        }
        state.try_borrow_mut().ok()
    }

    /// 点击程序坞图标或「设置…」入口：模态框期间不重复借用，仅置前提示框并记录稍后打开设置。
    pub fn try_reopen<'a, T>(&self, state: &'a RefCell<Option<T>>) -> (ReopenAction, Option<RefMut<'a, Option<T>>>) {
        if self.is_modal() {
            self.pending_reopen.set(true);
            return (ReopenAction::ActivateModalAndDefer, None);
        }
        match state.try_borrow_mut() {
            Ok(guard) => (ReopenAction::OpenStudioNow, Some(guard)),
            Err(_) => {
                self.pending_reopen.set(true);
                (ReopenAction::ActivateModalAndDefer, None)
            }
        }
    }

    /// 模态框关闭后消费待补开的设置窗口请求。
    pub fn take_pending_reopen(&self) -> bool {
        if self.is_modal() {
            return false;
        }
        self.pending_reopen.replace(false)
    }

    /// `applicationShouldTerminate:` 入口：模态框打开或主状态被借用时不直接 `borrow_mut`，改为中止模态框后退出。
    pub fn try_should_terminate<'a, T>(
        &self,
        state: &'a RefCell<Option<T>>,
    ) -> (TerminateAction, Option<RefMut<'a, Option<T>>>) {
        if self.is_modal() {
            return (TerminateAction::AbortModalAndDeferQuit, None);
        }
        match state.try_borrow_mut() {
            Ok(guard) => (TerminateAction::CleanupAndTerminateNow, Some(guard)),
            Err(_) => (TerminateAction::AbortModalAndDeferQuit, None),
        }
    }

    /// `applicationWillTerminate:` 入口：始终使用非 panic 借用。
    pub fn try_borrow_for_will_terminate<'a, T>(&self, state: &'a RefCell<Option<T>>) -> Option<RefMut<'a, Option<T>>> {
        state.try_borrow_mut().ok()
    }
}

/// 生成打包 `.dmg` 所需的 Retina 背景图，以及供验收确认的两张渲染预览图。
pub fn write_dmg_assets(out_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("无法创建输出目录：{e}"))?;
    let bg = render_dmg_background(2.0)?;
    fs::write(out_dir.join("dmg-bg.png"), encode_png_with_dpi(&bg, Some(144))?)
        .map_err(|e| format!("写入 dmg-bg.png 失败：{e}"))?;

    let dmg_preview = render_dmg_window_preview(2.0)?;
    fs::write(out_dir.join("dmg-install-window-preview.png"), encode_png_with_dpi(&dmg_preview, Some(144))?)
        .map_err(|e| format!("写入 dmg-install-window-preview.png 失败：{e}"))?;

    let prompt_preview = render_move_prompt_preview(2.0)?;
    fs::write(out_dir.join("move-to-applications-prompt-preview.png"), encode_png_with_dpi(&prompt_preview, Some(144))?)
        .map_err(|e| format!("写入 move-to-applications-prompt-preview.png 失败：{e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_fake_bundle(root: &Path, version_tag: &str) -> PathBuf {
        let app = root.join("DeskPaw.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        fs::write(app.join("Contents/MacOS/deskpaw"), version_tag).unwrap();
        fs::write(app.join("Contents/Info.plist"), format!("<plist>{version_tag}</plist>")).unwrap();
        app
    }

    #[test]
    fn classifies_launch_locations_accurately() {
        let home = Path::new("/Users/tester");
        assert_eq!(
            classify_bundle(Path::new("/Applications/DeskPaw.app"), Some(home)),
            InstallSource::Applications
        );
        assert_eq!(
            classify_bundle(Path::new("/Users/tester/Applications/DeskPaw.app"), Some(home)),
            InstallSource::Applications
        );
        assert!(!classify_bundle(Path::new("/Applications/DeskPaw.app"), Some(home)).needs_move_prompt());

        assert_eq!(
            classify_bundle(Path::new("/Volumes/DeskPaw/DeskPaw.app"), Some(home)),
            InstallSource::DiskImage
        );
        assert!(classify_bundle(Path::new("/Volumes/DeskPaw/DeskPaw.app"), Some(home)).needs_move_prompt());

        assert_eq!(
            classify_bundle(
                Path::new("/private/var/folders/ab/cd/T/AppTranslocation/1234/d/DeskPaw.app"),
                Some(home)
            ),
            InstallSource::Translocated
        );
        assert_eq!(
            classify_bundle(Path::new("/Users/tester/Downloads/DeskPaw.app"), Some(home)),
            InstallSource::Downloads
        );
        assert_eq!(
            classify_bundle(Path::new("/private/tmp/DeskPaw.app"), Some(home)),
            InstallSource::Temporary
        );
        assert_eq!(
            classify_bundle(Path::new("/Users/tester/Projects/DeskPaw.app"), Some(home)),
            InstallSource::Other
        );
        assert!(!classify_bundle(Path::new("/Users/tester/Projects/DeskPaw.app"), Some(home)).needs_move_prompt());
    }

    #[test]
    fn install_bundle_copies_asks_before_replace_and_preserves_source() {
        let tmp = tempfile::tempdir().unwrap();
        let dmg_dir = tmp.path().join("dmg");
        let apps_dir = tmp.path().join("Applications");
        fs::create_dir_all(&apps_dir).unwrap();

        let src_v1 = make_fake_bundle(&dmg_dir, "v1");
        let res = install_app_bundle(&src_v1, &apps_dir, false, false).unwrap();
        assert_eq!(res.target, apps_dir.join("DeskPaw.app"));
        assert!(!res.replaced);
        assert!(!res.cleaned_source);
        assert!(src_v1.exists(), "从只读映像复制后源文件必须保留");
        assert_eq!(fs::read_to_string(res.target.join("Contents/MacOS/deskpaw")).unwrap(), "v1");

        // 已有旧版且未授权替换：拒绝覆盖并完整保留旧版与新版源文件
        let dl_dir = tmp.path().join("downloads");
        let src_v2 = make_fake_bundle(&dl_dir, "v2");
        let err = install_app_bundle(&src_v2, &apps_dir, false, true).unwrap_err();
        assert_eq!(err, InstallError::AlreadyExists(apps_dir.join("DeskPaw.app")));
        assert_eq!(fs::read_to_string(apps_dir.join("DeskPaw.app/Contents/MacOS/deskpaw")).unwrap(), "v1");
        assert!(src_v2.exists());

        // 用户确认替换后：成功替换并清理下载目录源文件
        let res2 = install_app_bundle(&src_v2, &apps_dir, true, true).unwrap();
        assert!(res2.replaced);
        assert!(res2.cleaned_source);
        assert!(!src_v2.exists());
        assert_eq!(fs::read_to_string(apps_dir.join("DeskPaw.app/Contents/MacOS/deskpaw")).unwrap(), "v2");

        // 非法应用包报错且不破坏现有安装
        let bad_dir = tmp.path().join("bad");
        let bad_app = bad_dir.join("DeskPaw.app");
        fs::create_dir_all(&bad_app).unwrap();
        assert_eq!(install_app_bundle(&bad_app, &apps_dir, true, true).unwrap_err(), InstallError::InvalidBundle);
        assert_eq!(fs::read_to_string(apps_dir.join("DeskPaw.app/Contents/MacOS/deskpaw")).unwrap(), "v2");
    }

    #[test]
    fn renders_dmg_background_with_retina_dpi_and_previews() {
        let tmp = tempfile::tempdir().unwrap();
        write_dmg_assets(tmp.path()).unwrap();

        let bg_bytes = fs::read(tmp.path().join("dmg-bg.png")).unwrap();
        assert!(bg_bytes.windows(4).any(|w| w == b"pHYs"), "dmg-bg.png 应包含 144 DPI pHYs 块");
        let bg = image::load_from_memory(&bg_bytes).unwrap();
        assert_eq!((bg.width(), bg.height()), (1200, 760));

        let dmg_prev = image::open(tmp.path().join("dmg-install-window-preview.png")).unwrap();
        assert_eq!((dmg_prev.width(), dmg_prev.height()), (1200, 824));

        let prompt_prev = image::open(tmp.path().join("move-to-applications-prompt-preview.png")).unwrap();
        assert_eq!((prompt_prev.width(), prompt_prev.height()), (960, 752));
    }

    /// 回归测试：系统模态提示框打开期间（或 `state` 正被 `tick()` 借用时），
    /// 点击程序坞图标 / 触发设置菜单 / 定时器重入 / 程序坞右键退出均绝不发生 `RefCell` 二次借用 panic，
    /// 提示框关闭后正常补开设置并恢复心跳。
    #[test]
    fn modal_gate_prevents_reentrant_borrow_panic_on_dock_reopen_and_terminate() {
        let gate = ModalGate::default();
        let state = RefCell::new(Some(42u32));

        // 场景 A：tick() 持有 RefCell 借用期间（模拟未释放借用时发生嵌套重入）
        {
            let _held = state.borrow_mut();
            assert!(gate.try_borrow_for_tick(&state).is_none());
            let (action, guard) = gate.try_reopen(&state);
            assert_eq!(action, ReopenAction::ActivateModalAndDefer);
            assert!(guard.is_none());
            let (term, tguard) = gate.try_should_terminate(&state);
            assert_eq!(term, TerminateAction::AbortModalAndDeferQuit);
            assert!(tguard.is_none());
            assert!(gate.try_borrow_for_will_terminate(&state).is_none());
        }
        // 借用释放后，之前点程序坞留下的打开请求可被消费，且不会丢失
        assert!(gate.take_pending_reopen());
        assert!(!gate.take_pending_reopen());

        // 场景 B：已释放 state 借用后弹出模态 NSAlert（modal_depth > 0）
        {
            let _modal = gate.enter_modal();
            assert!(gate.is_modal());
            // 模态期间定时器心跳被抑制
            assert!(gate.try_borrow_for_tick(&state).is_none());
            // 点程序坞图标：把提示框带到最前，并记下关闭后补开设置
            let (action, guard) = gate.try_reopen(&state);
            assert_eq!(action, ReopenAction::ActivateModalAndDefer);
            assert!(guard.is_none());
            // 模态期间不提前消费 pending_reopen
            assert!(!gate.take_pending_reopen());
            // 模态期间右键程序坞「退出」：中止模态并延后由主循环清理退出
            let (term, tguard) = gate.try_should_terminate(&state);
            assert_eq!(term, TerminateAction::AbortModalAndDeferQuit);
            assert!(tguard.is_none());
        }

        // 模态框关闭后：恢复正常，消费补开设置请求，心跳与退出均恢复独占借用
        assert!(!gate.is_modal());
        assert!(gate.take_pending_reopen());
        assert!(gate.try_borrow_for_tick(&state).is_some());
        let (action, guard) = gate.try_reopen(&state);
        assert_eq!(action, ReopenAction::OpenStudioNow);
        assert_eq!(guard.unwrap().as_ref(), Some(&42));
        let (term, tguard) = gate.try_should_terminate(&state);
        assert_eq!(term, TerminateAction::CleanupAndTerminateNow);
        assert!(tguard.is_some());
        drop(tguard);
        assert!(gate.try_borrow_for_will_terminate(&state).is_some());
    }
}
