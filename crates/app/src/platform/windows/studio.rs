//! A separate message queue keeps preview readback off the overlay thread.
use super::{desktop, fault, log, scale_at, Result};
use crate::studio::{Action, Edit, Field, Key, Studio, NAME};
use cat_render::Offscreen;
use cat_settings::Settings;
use std::{
    sync::{atomic::{AtomicPtr, Ordering}, mpsc::{channel, Receiver, Sender, TryRecvError}},
    time::{Duration, Instant},
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData},
            LibraryLoader::GetModuleHandleW,
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
            Ole::CF_UNICODETEXT,
            Threading::{
                CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
            },
        },
        UI::{
            Input::{
                Ime::{ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM},
                KeyboardAndMouse::{
                    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY,
                    VK_A, VK_C, VK_CONTROL, VK_DELETE, VK_END, VK_HOME, VK_LEFT, VK_MENU, VK_RIGHT, VK_SHIFT, VK_TAB,
                    VK_V, VK_X,
                },
            },
            WindowsAndMessaging::*,
        },
    },
};

use crate::update::UpdateInfo;
use cat_update::content::Catalog;
use std::sync::Arc;
const WM_MOUSELEAVE: u32 = 0x02A3;
const RECORDED: u32 = WM_APP + 10;
static RECORDER: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
/// 已登记的组合键由系统截走，录制期间转交给设置窗口，避免执行原命令。
pub fn forward_key(key: LPARAM) -> bool {
    let hwnd = HWND(RECORDER.load(Ordering::Acquire));
    if hwnd.0.is_null() {
        return false;
    }
    let _ = unsafe { PostMessageW(Some(hwnd), RECORDED, WPARAM(0), key) };
    true
}
fn recording(hwnd: HWND, on: bool) {
    if on {
        RECORDER.store(hwnd.0, Ordering::Release)
    } else if RECORDER.load(Ordering::Acquire) == hwnd.0 {
        let _ = RECORDER.compare_exchange(hwnd.0, std::ptr::null_mut(), Ordering::AcqRel, Ordering::Relaxed);
    }
}
enum Request {
    Jump(usize),
    Keys(cat_settings::Hotkeys, [bool; 6], Option<usize>),
    Info(UpdateInfo),
    Catalog(Arc<Catalog>),
    Focus,
    Sync(Settings),
}
struct Session {
    info: Option<UpdateInfo>,
    send: Sender<Request>,
    events: Receiver<Edit>,
}
pub struct Host {
    pub busy: [bool; 6],
    session: Option<Session>,
    catalog: Option<Arc<Catalog>>,
    info: UpdateInfo,
}
impl Default for Host {
    fn default() -> Self {
        Self { busy: [false; 6], session: None, catalog: None, info: UpdateInfo::off() }
    }
}
impl Host {
    pub fn open(&mut self, settings: &Settings, at: POINT, icon: HICON) {
        if self.session.as_ref().is_some_and(|s| s.send.send(Request::Focus).is_ok()) {
            return;
        }
        let (send, requests) = channel();
        let (tx, events) = channel();
        let settings = settings.clone();
        let _ = send.send(Request::Keys(settings.hotkeys, self.busy, None));
        let catalog = self.catalog.clone();
        let info = self.info.clone();
        let icon = icon.0 as usize;
        self.session = Some(Session { send, events, info: Some(info.clone()) });
        let thread = std::thread::Builder::new().name("studio".into()).spawn(move || {
            let run =
                || run(settings, catalog, info, at, HICON(icon as _), requests, tx).map_err(|e| e.to_string());
            // 出错时只结束设置窗口，小猫照常运行。panic 的原因已由 panic 钩子写进日志。
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                .unwrap_or_else(|_| Err("程序内部错误，原因已写入日志".into()));
            match done {
                Ok(()) => step("已关闭"),
                Err(e) => super::report(&format!(
                    "设置窗口出错，已关闭：{e}。小猫会继续运行。可以重新打开设置；如果仍然出错，请重新启动程序。"
                )),
            }
        });
        if let Err(e) = thread {
            step(&format!("线程无法启动（{e}）"));
        }
    }
    pub fn jump(&self, page: usize) {
        if let Some(session) = &self.session {
            let _ = session.send.send(Request::Jump(page));
        }
    }
    pub fn info(&mut self, info: &UpdateInfo) {
        self.info = info.clone();
        if let Some(session) = &mut self.session {
            if session.info.as_ref() != Some(info) {
                let _ = session.send.send(Request::Info(info.clone()));
                session.info = Some(info.clone());
            }
        }
    }
    pub fn catalog(&mut self, catalog: Arc<Catalog>) {
        self.catalog = Some(catalog.clone());
        if let Some(session) = &self.session {
            let _ = session.send.send(Request::Catalog(catalog));
        }
    }
    pub fn key_result(&mut self, keys: cat_settings::Hotkeys, busy: [bool; 6], failed: Option<usize>) {
        self.busy = busy;
        if let Some(session) = &self.session {
            let _ = session.send.send(Request::Keys(keys, busy, failed));
        }
    }
    pub fn sync(&self, s: &Settings) {
        if let Some(session) = &self.session {
            let _ = session.send.send(Request::Sync(s.clone()));
        }
    }
    pub fn next(&mut self) -> Option<Edit> {
        match self.session.as_ref()?.events.try_recv() {
            Ok(e) => Some(e),
            Err(TryRecvError::Disconnected) => {
                self.session = None;
                None
            }
            _ => None,
        }
    }
}

// 每个设置窗口独占一个线程。同步发送的 WM_PAINT / WM_KILLFOCUS / WM_ACTIVATE 不经过 PeekMessageW。
thread_local! {
    static LAYOUT_CHANGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static EXPOSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LOST_FOCUS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ACTIVATED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_INPUTLANGCHANGE => {
                LAYOUT_CHANGED.set(true);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_PAINT => {
                EXPOSED.set(true);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_KILLFOCUS => {
                recording(hwnd, false);
                LOST_FOCUS.set(true);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_ACTIVATE => {
                if (w.0 & 0xffff) != WA_INACTIVE as usize {
                    ACTIVATED.set(true);
                }
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_DESTROY => {
                recording(hwnd, false);
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let r = &*(l.0 as *const RECT);
                let middle = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
                if let Ok(work) = desktop::work_area(middle) {
                    let (w, h) = fit((r.right - r.left) as f64 / 960., work);
                    let x = r.left.min(work.right - w).max(work.left);
                    let y = r.top.min(work.bottom - h).max(work.top);
                    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
/// 按缩放比例算出窗口大小，屏幕放不下时等比缩小。
fn fit(scale: f64, work: RECT) -> (i32, i32) {
    let w = (960. * scale).round() as i32;
    let w = w.min(work.right - work.left).min((work.bottom - work.top) * 3 / 2);
    (w, (w * 2 + 1) / 3) // 与 `Studio` 的画面大小逐像素对应
}
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
/// 每一步都写日志。驱动崩溃会带走整个程序，日志的最后一行就是出事的那一步。
fn step(message: &str) {
    log(&format!("设置窗口：{message}"));
}
/// 先用显卡，不行就用系统自带的软件渲染。
fn open_gpu() -> Result<Offscreen> {
    step("正在打开显卡");
    let gpu = if fault::on("studio-gpu") { Err("测试：打不开显卡".into()) } else { Offscreen::new() };
    match gpu {
        Ok(mut gpu) => {
            gpu.set_sync_extras(false);
            step(&format!("使用 {}", gpu.adapter));
            Ok(gpu)
        }
        Err(e) => open_software(&e),
    }
}
fn open_software(why: &str) -> Result<Offscreen> {
    step(&format!("显卡不能用，改用软件渲染：{why}"));
    let mut gpu = Offscreen::software()?;
    gpu.set_sync_extras(false);
    step(&format!("使用 {}", gpu.adapter));
    Ok(gpu)
}
/// 读取系统剪贴板里的纯文本，仅在设置窗口响应 Ctrl+V 时调用，不记录内容。
unsafe fn get_clipboard(hwnd: HWND) -> Option<String> {
    if OpenClipboard(Some(hwnd)).is_err() {
        return None;
    }
    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }
    let _close = Close;
    let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
    let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while len < 256 && *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    let text = String::from_utf16_lossy(slice);
    let _ = GlobalUnlock(HGLOBAL(handle.0));
    Some(text)
}
/// 写入系统剪贴板，供颜色和数值输入框的复制与剪切使用。
unsafe fn set_clipboard(hwnd: HWND, text: &str) {
    if OpenClipboard(Some(hwnd)).is_err() {
        return;
    }
    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }
    let _close = Close;
    if EmptyClipboard().is_err() {
        return;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * size_of::<u16>();
    let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else { return };
    let ptr = GlobalLock(mem) as *mut u16;
    if ptr.is_null() {
        let _ = GlobalFree(Some(mem));
        return;
    }
    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
    let _ = GlobalUnlock(mem);
    if SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(mem.0))).is_err() {
        let _ = GlobalFree(Some(mem));
    }
}
/// 把一次界面交互产生的修改和复制请求送出；返回 `false` 表示应关闭设置窗口。
unsafe fn flush_studio(
    hwnd: HWND,
    ui: &mut Studio,
    first: Option<Edit>,
    events: &Sender<Edit>,
    dirty: &mut bool,
) -> bool {
    recording(hwnd, ui.shortcuts.recording.is_some());
    if let Some(text) = ui.take_copy() {
        set_clipboard(hwnd, &text);
        *dirty = true;
    }
    let mut next = first;
    while let Some(e) = next.take().or_else(|| ui.take_edit()) {
        if e.0 == Action::Close {
            return false;
        }
        if e.0 == Action::Toggle(Field::Autostart) {
            let target = !ui.autostart().enabled;
            ui.set_autostart(super::autostart::set_enabled(target));
            *dirty = true;
            continue;
        }
        if events.send(e).is_err() {
            return false;
        }
        *dirty = true;
    }
    true
}
fn run(
    s: Settings,
    catalog: Option<Arc<Catalog>>,
    info: UpdateInfo,
    at: POINT,
    icon: HICON,
    requests: Receiver<Request>,
    events: Sender<Edit>,
) -> Result<()> {
    let work = desktop::work_area(at)?;
    let (width, height) = fit(scale_at(at), work);
    step(&format!("开始打开，{width}×{height} 像素"));
    if fault::on("studio-error") {
        return Err("测试：启动失败".into());
    }
    if fault::on("studio-panic") {
        panic!("测试：启动时 panic");
    }
    let gpu = open_gpu()?;
    step("正在读取字体");
    let mut ui = Studio::new(s, width as f32 / 960., gpu)?;
    ui.update_info(info);
    ui.set_autostart(super::autostart::read_state());
    if let Some(catalog) = catalog {
        ui.set_catalog(&catalog);
    }
    let mut replaced = false;
    step("正在创建窗口");
    let class = w!("DeskPawStudio");
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: class,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_HAND)?,
            ..Default::default()
        };
        // Class remains registered for subsequent opens. The tray owns its icon.
        RegisterClassW(&wc);
        let window = Window(CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            &HSTRING::from(NAME),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            (work.left + work.right - width) / 2,
            (work.top + work.bottom - height) / 2,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?);
        let hwnd = window.0;
        // 与窗口同时释放：窗口关掉后马上再点“设置”，才会打开新的，而不是发给正在收尾的这个。
        let requests = requests;
        step("正在画第一帧");
        let mut shown = false;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let start = Instant::now();
        // 仅互动时使用高精度单次唤醒。旧版 Windows 不支持时回退到消息超时。
        let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
            .ok()
            .map(|h| windows::core::Owned::new(h));
        let mut last = start;
        let mut next = start;
        let mut dirty = true;
        let mut pixels: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
        let mut wheel = 0;
        let mut tracking_leave = false;
        loop {
            let remaining = next.saturating_duration_since(Instant::now());
            if !dirty && !remaining.is_zero() {
                let timeout = remaining.as_nanos().div_ceil(1_000_000) as u32;
                let due = -(remaining.as_nanos().div_ceil(100) as i64);
                let armed = timer.as_deref().filter(|h| {
                    ui.is_interacting()
                        && !IsIconic(hwnd).as_bool()
                        && SetWaitableTimer(**h, &due, 0, None, None, false).is_ok()
                });
                MsgWaitForMultipleObjectsEx(armed.map(std::slice::from_ref), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            loop {
                match requests.try_recv() {
                    Err(TryRecvError::Empty) => break,
                    // 小猫已经结束。更新后旧进程还要看护新版本一会儿，窗口不能留着
                    Err(TryRecvError::Disconnected) => return Ok(()),
                    Ok(request) => match request {
                        Request::Keys(k, b, f) => ui.key_result(k, b, f),
                        Request::Focus => {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                            let _ = SetForegroundWindow(hwnd);
                            ui.set_autostart(super::autostart::read_state());
                        }
                        Request::Jump(page) => {
                            let edit = ui.jump_to(page);
                            if !flush_studio(hwnd, &mut ui, edit, &events, &mut dirty) {
                                return Ok(());
                            }
                        }
                        Request::Info(info) => ui.update_info(info),
                        Request::Catalog(catalog) => ui.set_catalog(&catalog),
                        Request::Sync(s) => ui.sync(s),
                    },
                }
                dirty = true;
            }
            let mut msg = MSG::default();
            let mut area = RECT::default();
            GetClientRect(hwnd, &mut area)?;
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let x = msg.lParam.0 as i16 as i32 * 960 / area.right.max(1);
                let y = (msg.lParam.0 >> 16) as i16 as i32 * 640 / area.bottom.max(1);
                if LOST_FOCUS.get() {
                    ui.cancel_record();
                }
                match msg.message {
                    WM_KEYDOWN | WM_SYSKEYDOWN | RECORDED if ui.shortcuts.recording.is_some() => {
                        if msg.message != RECORDED && (msg.lParam.0 & (1 << 30)) != 0 {
                            continue;
                        }
                        let k = if msg.message == RECORDED {
                            cat_settings::Hotkey { mods: msg.lParam.0 as u8 & 15, vk: (msg.lParam.0 >> 16) as u8 }
                        } else {
                            let held = |vk: VIRTUAL_KEY| u8::from(GetKeyState(vk.0.into()) < 0);
                            let mods = held(VK_MENU)
                                | held(VK_CONTROL) << 1
                                | held(VK_SHIFT) << 2
                                | (held(VIRTUAL_KEY(91)) | held(VIRTUAL_KEY(92))) << 3;
                            cat_settings::Hotkey { mods, vk: msg.wParam.0 as u8 }
                        };
                        let e = ui.record_key(k);
                        dirty = true;
                        if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                            return Ok(());
                        }
                    }
                    RECORDED => {}
                    WM_CAPTURECHANGED | WM_CANCELMODE => {
                        if ui.release() {
                            dirty = true;
                        }
                    }
                    WM_QUIT | WM_CLOSE => return Ok(()),
                    WM_MOUSEWHEEL => {
                        // 触摸板一次只滚一小段，攒够一格再动
                        wheel += (msg.wParam.0 >> 16) as i16 as i32;
                        if wheel / 120 != 0 {
                            ui.wheel(-(wheel / 120));
                            wheel %= 120;
                            if !flush_studio(hwnd, &mut ui, None, &events, &mut dirty) {
                                return Ok(());
                            }
                            dirty = true;
                        }
                    }
                    WM_KEYDOWN if ui.editing() => {
                        let vk = VIRTUAL_KEY(msg.wParam.0 as u16);
                        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0;
                        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                        let handled = if ctrl {
                            match vk {
                                VK_A => {
                                    let e = ui.key(Key::SelectAll);
                                    if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                                        return Ok(());
                                    }
                                    true
                                }
                                VK_C => {
                                    if let Some(text) = ui.copy() {
                                        set_clipboard(hwnd, &text);
                                    }
                                    true
                                }
                                VK_V => {
                                    if let Some(text) = get_clipboard(hwnd) {
                                        let e = ui.paste(&text);
                                        if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                                            return Ok(());
                                        }
                                    }
                                    true
                                }
                                VK_X => {
                                    let (clip, e) = ui.cut();
                                    if let Some(text) = clip {
                                        set_clipboard(hwnd, &text);
                                    }
                                    if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                                        return Ok(());
                                    }
                                    true
                                }
                                _ => false,
                            }
                        } else {
                            let control = match vk {
                                VK_TAB => Some(Key::Tab { shift }),
                                VK_LEFT => Some(Key::Left),
                                VK_RIGHT => Some(Key::Right),
                                VK_HOME => Some(Key::Home),
                                VK_END => Some(Key::End),
                                VK_DELETE => Some(Key::Delete),
                                _ => None,
                            };
                            if let Some(k) = control {
                                let e = ui.key(k);
                                if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                                    return Ok(());
                                }
                                true
                            } else {
                                false
                            }
                        };
                        if handled {
                            dirty = true;
                        } else {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                    WM_CHAR => {
                        let e = char::from_u32(msg.wParam.0 as u32).and_then(|c| ui.typed(c));
                        if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                            return Ok(());
                        }
                        dirty = true;
                    }
                    WM_LBUTTONDOWN if y < 68 && (x < 316 || (762..896).contains(&x)) => {
                        let e = ui.blur();
                        if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                            return Ok(());
                        }
                        let at = LPARAM(((msg.pt.y as u16 as isize) << 16) | msg.pt.x as u16 as isize);
                        let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(at));
                    }
                    WM_MOUSELEAVE => {
                        tracking_leave = false;
                        ui.leave();
                        dirty = true;
                    }
                    WM_LBUTTONUP => {
                        if ui.release() {
                            dirty = true;
                        }
                        let _ = ReleaseCapture();
                    }
                    WM_LBUTTONDOWN | WM_MOUSEMOVE => {
                        let down = msg.message == WM_LBUTTONDOWN;
                        if down {
                            SetCapture(hwnd);
                            dirty = true
                        } else if !tracking_leave {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            if TrackMouseEvent(&mut tme).is_ok() {
                                tracking_leave = true;
                            }
                        }
                        let e = ui.input(x, y, down);
                        if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                            return Ok(());
                        }
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            if ACTIVATED.replace(false) {
                let current = super::autostart::read_state();
                let prev = ui.autostart();
                // 回到设置窗口时以系统最新登记为准（例如用户刚在任务管理器里改过），但不冲掉当前显示的写入错误。
                if prev.error.is_none()
                    || current.enabled != prev.enabled
                    || current.disabled_by_system != prev.disabled_by_system
                {
                    ui.set_autostart(current);
                    dirty = true;
                }
            }
            if LOST_FOCUS.replace(false) {
                let e = ui.blur();
                if !flush_studio(hwnd, &mut ui, e, &events, &mut dirty) {
                    return Ok(());
                }
                dirty = true;
            }
            if LAYOUT_CHANGED.replace(false) {
                ui.layout_changed();
                dirty = true;
            }
            if EXPOSED.replace(false) {
                ui.expose();
                GetClientRect(hwnd, &mut area)?;
                dirty = true;
            }
            let now = Instant::now();
            let interval = ui.frame_interval();
            // 从静置切入互动时缩短当前等待；提前提交输入帧不能累加未来的等待时间。
            if ui.is_interacting() && next <= last + Duration::from_millis(33) {
                next = next.min(last + interval);
            }
            if !dirty && now < next {
                continue;
            }
            last = now;
            next = now + interval;
            dirty = false;
            if IsIconic(hwnd).as_bool() {
                next = now + Duration::from_millis(250);
                ui.expose();
                continue;
            }
            ui.resize(area.right as f32 / 960.);
            if let Some((x, y)) = ui.caret() {
                let at = POINT { x: x * area.right / 960, y: y * area.right / 960 };
                let ime = ImmGetContext(hwnd);
                let form = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, ..Default::default() };
                let _ = ImmSetCompositionWindow(ime, &form);
                let _ = ImmReleaseContext(hwnd, ime);
            }
            let mut batch = [(0i32, 0i32, 0i32, 0i32); 2];
            let mut count = 0usize;
            {
                let patches = ui.window_patches(start.elapsed().as_secs_f32());
                for (x, y, frame) in patches.iter() {
                    batch[count] = (x, y, frame.width() as i32, frame.height() as i32);
                    pixels[count].clear();
                    pixels[count].extend_from_slice(frame.data());
                    count += 1;
                }
            }
            if let Some(e) = ui.gpu().fault() {
                // 换过一次还出错，就没有别的办法了
                if std::mem::replace(&mut replaced, true) {
                    return Err(e.into());
                }
                ui.replace_gpu(open_software(&e)?);
                dirty = true;
                continue;
            }
            for buf in &mut pixels[..count] {
                for px in buf.chunks_exact_mut(4) {
                    px.swap(0, 2)
                }
            }
            let dc = GetDC(Some(hwnd));
            let mut ok = !dc.is_invalid();
            if ok {
                for i in 0..count {
                    let (x, y, w, h) = batch[i];
                    let info = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w,
                            biHeight: -h,
                            biPlanes: 1,
                            biBitCount: 32,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let lines = StretchDIBits(
                        dc,
                        x,
                        y,
                        w,
                        h,
                        0,
                        0,
                        w,
                        h,
                        Some(pixels[i].as_ptr().cast()),
                        &info,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                    if lines == 0 || lines == -1 {
                        ok = false;
                        break;
                    }
                }
                ReleaseDC(Some(hwnd), dc);
            }
            if !ok {
                // 窗口完全被裁掉也可能返回 0，避免连续整帧重试。
                next = Instant::now() + Duration::from_millis(250);
                ui.expose();
                continue;
            }
            if !std::mem::replace(&mut shown, true) {
                step("已显示");
                if fault::on("studio-lost") {
                    ui.gpu().lose();
                }
            }
        }
    }
}
