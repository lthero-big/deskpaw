use super::{desktop, present::Picture, scale_at, Overlay, Result};
use crate::update::{ContentStatus, Updates};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

fn owner_name(hwnd: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let mut pid = 0;
    let mut path = [0; 512];
    let mut len = path.len() as u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = super::Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len).ok()?;
    }
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&path[..len as usize]));
    Some(path.file_name()?.to_str()?.to_owned())
}

pub fn contains(screen: Option<RECT>, pt: POINT) -> bool {
    screen.is_some_and(|r| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom)
}

pub fn fullscreen() -> Option<RECT> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || hwnd == GetDesktopWindow() || hwnd == GetShellWindow() {
            return None;
        }
        let mut r = RECT::default();
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetWindowRect(hwnd, &mut r).ok()?;
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m).ok().ok()?;
        let mut class = [0; 64];
        let n = GetClassNameW(hwnd, &mut class);
        let class = String::from_utf16_lossy(&class[..n as usize]);
        let shell = super::super::shell::is_shell(&class, || owner_name(hwnd));
        let caption = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let bounds = |r: RECT| [r.left, r.top, r.right, r.bottom];
        cat_core::Fullscreen::covers(bounds(r), bounds(m.rcMonitor), shell, IsZoomed(hwnd).as_bool() && caption)
            .then_some(m.rcMonitor)
    }
}

// 百分比的变化不能让用户点不到取消。其余切换必须等新按钮可见。
fn same_action(a: &ContentStatus, b: &ContentStatus) -> bool {
    a == b || matches!((a, b), (ContentStatus::Downloading(_), ContentStatus::Downloading(_)))
}

pub struct Card {
    window: Overlay,
    at: POINT,
    scale: f32,
    request: Sender<(ContentStatus, Option<std::sync::Arc<cat_update::content::Offer>>)>,
    frames: Receiver<(ContentStatus, tiny_skia::Pixmap)>,
    requested: Option<ContentStatus>,
    visible: Option<ContentStatus>,
}
impl Card {
    pub fn new(at: POINT) -> Result<Self> {
        let window = Overlay::notice(false)?;
        let (at, scale) = placement(at)?;
        let (request, rx) = channel::<(ContentStatus, Option<std::sync::Arc<cat_update::content::Offer>>)>();
        let (tx, frames) = channel();
        std::thread::Builder::new().name("content-notice".into()).spawn(move || {
            let mut fonts = None;
            while let Ok(mut job) = rx.recv() {
                for next in rx.try_iter() {
                    job = next;
                }
                // 只在连续进度帧之间保留字体。
                let Some(painter) = fonts.take().or_else(|| crate::notice::Painter::new().ok()) else { return };
                let mut image = painter.draw(scale, &job.0, job.1.as_deref());
                if matches!(job.0, ContentStatus::Downloading(_)) {
                    fonts = Some(painter);
                }
                for b in image.data_mut().chunks_exact_mut(4) {
                    b.swap(0, 2);
                }
                if tx.send((job.0, image)).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self { window, at, scale, request, frames, requested: None, visible: None })
    }
    pub fn tick(&mut self, updates: &mut Updates, click: Option<(i32, i32)>) -> Result<bool> {
        let status = updates.content_status();
        if let Some((x, y)) = click {
            if (x, y) == (-1, -1) {
                updates.show_card = false;
                return Ok(false);
            }
            let x = x as f32 / self.scale;
            let y = y as f32 / self.scale;
            if (214.0..250.).contains(&y) {
                if (28.0..186.).contains(&x) {
                    updates.show_card = false;
                    return Ok(false);
                }
                if (198.0..356.).contains(&x) && self.visible.as_ref().is_some_and(|v| same_action(v, status)) {
                    return Ok(true);
                }
            }
        }
        if self.requested.as_ref() != Some(status) {
            self.request.send((status.clone(), updates.offer.clone()))?;
            self.requested = Some(status.clone());
        }
        while let Ok((state, image)) = self.frames.try_recv() {
            if !same_action(&state, updates.content_status()) {
                continue;
            }
            present(&self.window, self.at, &image)?;
            self.visible = Some(state);
            updates.shown();
        }
        Ok(false)
    }
}

fn placement(at: POINT) -> Result<(POINT, f32)> {
    let work = desktop::work_area(at)?;
    let scale =
        (scale_at(at) as f32).min((work.right - work.left) as f32 / 384.).min((work.bottom - work.top) as f32 / 278.);
    let at = POINT { x: work.right - (384. * scale).round() as i32, y: work.bottom - (278. * scale).round() as i32 };
    Ok((at, scale))
}

fn present(window: &Overlay, at: POINT, image: &tiny_skia::Pixmap) -> Result<()> {
    let size = (image.width(), image.height());
    let mut picture = Picture::new(size)?;
    picture.fill(&mut image.data().chunks_exact(size.0 as usize * 4));
    picture.put(window, at)?;
    window.show(true);
    Ok(())
}

/// A one-shot notice. It never marks an update as seen or handles an update action.
pub struct Temporary {
    window: Overlay,
    at: POINT,
    scale: f32,
    render: Option<std::thread::JoinHandle<Option<tiny_skia::Pixmap>>>,
    shown: Option<std::time::Instant>,
}

impl Temporary {
    pub fn new(cursor: POINT) -> Result<Self> {
        let (at, scale) = placement(cursor)?;
        let window = Overlay::notice(true)?;
        let render = std::thread::Builder::new().name("unpack-notice".into()).spawn(move || {
            let mut image = crate::notice::Painter::new().ok()?.temporary(scale);
            for b in image.data_mut().chunks_exact_mut(4) {
                b.swap(0, 2);
            }
            Some(image)
        })?;
        Ok(Self { window, at, scale, render: Some(render), shown: None })
    }

    pub fn finished(&mut self, click: Option<(i32, i32)>) -> bool {
        if let Some((x, y)) = click {
            if (x, y) == (-1, -1)
                || ((28.0..356.).contains(&(x as f32 / self.scale)) && (214.0..250.).contains(&(y as f32 / self.scale)))
            {
                return true;
            }
        }
        if self.render.as_ref().is_some_and(|job| job.is_finished()) {
            let Some(image) = self.render.take().and_then(|job| job.join().ok().flatten()) else { return true };
            if present(&self.window, self.at, &image).is_err() {
                return true;
            }
            self.shown = Some(std::time::Instant::now());
        }
        self.shown.is_some_and(|time| time.elapsed().as_secs() >= 20)
    }
}
