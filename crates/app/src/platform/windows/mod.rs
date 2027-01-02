//! Windows 系统层：主循环，以及启动、退出和互相接替。
mod folder;
mod guard;
mod notice;
mod hotkeys;
mod pointer;
mod present;
mod window;

mod autostart;
mod ball;
mod desktop;
mod fault;
mod pet_menu;
mod studio;
mod system;
mod trail;
mod tray;
mod update;
mod usage;
use crate::backoff::Backoff;
use crate::options::{Command, Options, Perf};
use crate::perf::{self, Phase};
use crate::render::Frame;
use crate::scene::Scene;
use crate::update::{Status, Updates};
use cat_core::{math::p2, MouseSample};
use cat_settings::Store;

use present::Presenter;
use std::error::Error;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use usage::{Meter, Play};
use window::{Overlay, INBOX};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, POINT, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, ReleaseMutex, ResetEvent, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetSystemMetrics, GetWindowThreadProcessId,
    MessageBoxW, MsgWaitForMultipleObjectsEx, PeekMessageW, SendMessageTimeoutW, TranslateMessage, MB_ICONWARNING,
    MB_OK, MB_SETFOREGROUND, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, SMTO_NORMAL, SM_SWAPBUTTON, WM_QUIT,
    WM_RBUTTONUP,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MUTEX: PCWSTR = w!("Local\\DeskPaw.App");
const QUIT: PCWSTR = w!("Local\\DeskPaw.Quit");
const LEGACY_MUTEX: PCWSTR = w!("Local\\CatCursorRs.App");
const LEGACY_QUIT: PCWSTR = w!("Local\\CatCursorRs.Quit");
/// 等旧程序退出的最长时间（毫秒）。
const TAKEOVER_MS: u32 = 5000;

/// 刚换上的新版本还没有确认。这时出错要直接退出，由旧版本换回，不能停在弹窗上。
static UNCONFIRMED: AtomicBool = AtomicBool::new(false);

/// 程序文件的路径，启动时取一次。更新会给运行中的程序改名，之后再取可能得到改名后的路径。
fn exe() -> Result<PathBuf> {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    if EXE.get().is_none() {
        let _ = EXE.set(std::env::current_exe()?);
    }
    Ok(EXE.get().cloned().unwrap_or_default())
}

/// 主循环为什么结束。
#[derive(PartialEq)]
enum Exit {
    Quit,
    /// 换上下载好的新版本并重启。
    Update,
}

pub fn run(command: Command) -> Result<()> {
    exe()?;
    match command {
        Command::Open if open_running()? => Ok(()),
        Command::Open => update::launch(Options::default(), update::Entry::Manual),
        Command::Run(options) => update::launch(options, update::Entry::Manual),
        // 开机自动启动或重复后台启动时，若本程序已在运行则直接退出，不开第二只也不打扰当前桌宠。
        Command::Background(options) if options == Options::default() && is_current_running()? => Ok(()),
        Command::Background(options) => update::launch(options, update::Entry::Background),
        Command::Updated(options) => update::launch(options, update::Entry::Updated),
        Command::RolledBack(options, version) => update::launch(options, update::Entry::RolledBack(version)),
        // 测量时不检查更新，也不打开设置窗口，结果才可比
        Command::Measure(options, perf) => start(options, Some(perf), &update::Entry::Background).map(drop),
        Command::Quit => quit_running(),
        Command::Restore => {
            let quit = quit_running();
            pointer::reload()?;
            quit
        }
        Command::LaunchGuard(pid) => guard::launch(pid),
        Command::Guard(pid) => guard::run(pid),
    }
}

/// 写日志并弹窗。设置 `DESKPAW_QUIET` 时不弹窗，供自动测试使用。
pub fn report(message: &str) {
    log(message);
    if std::env::var_os("DESKPAW_QUIET").is_none() && !UNCONFIRMED.load(Ordering::SeqCst) {
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(message),
                &HSTRING::from(crate::studio::NAME),
                MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
            )
        };
    }
}

/// 日志只记录启动信息和错误，不记录任何鼠标活动。
fn log(message: &str) {
    let path = std::env::temp_dir().join("deskpaw.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{}] {message}", std::process::id());
    }
}

/// 自动关闭的系统句柄。
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct MutexLock(Handle);
impl MutexLock {
    fn claim(name: PCWSTR, wait_ms: u32) -> Result<Option<Self>> {
        let mutex = Handle(unsafe { CreateMutexW(None, false, name) }?);
        let got = unsafe { WaitForSingleObject(mutex.0, wait_ms) };
        Ok((got == WAIT_OBJECT_0 || got == WAIT_ABANDONED).then_some(Self(mutex)))
    }
}
impl Drop for MutexLock {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(self.0 .0) };
    }
}

/// “正在运行”的标记，同时持有新版和旧版互斥锁。进程结束时系统会自动释放；只拿到其中一把时会立即释放。
struct Running {
    _current: MutexLock,
    _legacy: MutexLock,
}
impl Running {
    /// 在 `wait_ms` 内同时取得新旧两把锁；仍有其他程序在运行时返回 `None`。
    fn claim(wait_ms: u32) -> Result<Option<Self>> {
        let deadline = Instant::now() + Duration::from_millis(u64::from(wait_ms));
        let Some(current) = MutexLock::claim(MUTEX, wait_ms)? else {
            return Ok(None);
        };
        let left = if wait_ms == 0 {
            0
        } else {
            deadline.saturating_duration_since(Instant::now()).as_millis().min(u128::from(u32::MAX)) as u32
        };
        let Some(legacy) = MutexLock::claim(LEGACY_MUTEX, left)? else {
            drop(current);
            return Ok(None);
        };
        Ok(Some(Self { _current: current, _legacy: legacy }))
    }
}

fn signal_quit(name: PCWSTR) -> Result<bool> {
    if let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, name) } {
        let event = Handle(event);
        unsafe { SetEvent(event.0) }?;
        return Ok(true);
    }
    Ok(false)
}

fn is_current_running() -> Result<bool> {
    Ok(MutexLock::claim(MUTEX, 0)?.is_none())
}

fn quit_running() -> Result<()> {
    // 事件都不存在，说明没有程序在运行。
    let current = signal_quit(QUIT)?;
    let legacy = signal_quit(LEGACY_QUIT)?;
    if current || legacy {
        Running::claim(TAKEOVER_MS)?.ok_or("正在运行的程序没有响应，请在任务管理器中结束它")?;
    }
    Ok(())
}

/// 同一个程序已在运行时，请它打开设置窗口并返回 `true`。
/// 没有在运行、是别的版本或者没有响应时返回 `false`，由新程序照常启动或接替。
fn open_running() -> Result<bool> {
    let message = window::open_message();
    let deadline = Instant::now() + Duration::from_millis(TAKEOVER_MS.into());
    loop {
        // 旧名称的程序没有这个事件。正在退出的程序很快就会放开它
        let Ok(event) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, QUIT) }) else { return Ok(false) };
        drop(Handle(event));
        let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
        if left == 0 {
            return Ok(false);
        }
        // 刚启动的程序可能还没有窗口，等一等
        if let Ok(hwnd) = unsafe { FindWindowW(window::CLASS, None) } {
            let mut answer = 0;
            let sent = unsafe {
                // 用户刚打开的是本进程，由它把“可以到最前面”转让给正在运行的程序
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                SendMessageTimeoutW(hwnd, message, WPARAM(0), LPARAM(0), SMTO_NORMAL, left, Some(&mut answer))
            };
            if sent.0 != 0 {
                return Ok(answer as isize == window::OPENED);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn start(options: Options, perf: Option<Perf>, entry: &update::Entry) -> Result<Exit> {
    let quit = Handle(unsafe { CreateEventW(None, false, false, QUIT) }?);
    // 已有一个在运行：请它退出，由新的接替，这样切换显示方式时不用先手动关闭。
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { SetEvent(quit.0) }?;
    }
    // 旧名称的程序在运行时也请它正常退出，避免同时出现两只。
    let _ = signal_quit(LEGACY_QUIT)?;
    let _running = Running::claim(TAKEOVER_MS)?.ok_or("另一个 DeskPaw 或旧版程序没有响应，请在任务管理器中结束它")?;
    unsafe { ResetEvent(quit.0) }?;

    let default_hook = std::panic::take_hook();
    let main = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        // 其他线程（例如设置窗口）出错时小猫还在运行，不动箭头。
        if std::thread::current().id() == main {
            pointer::restore();
        }
        // 只写文件名：完整位置里有编译时的路径。
        let place = info.location().map_or(String::new(), |l| {
            format!("（{}:{}）", l.file().rsplit(['/', '\\']).next().unwrap_or_default(), l.line())
        });
        log(&format!("程序内部错误{place}：{}", info.payload_as_str().unwrap_or("原因未知")));
        default_hook(info);
    }));
    let _restore = pointer::RestoreOnDrop;
    // 没有守护进程就不替换指针，否则程序被强制结束后箭头无法恢复。
    // 播放内置操作时不碰系统箭头，也就不需要守护。
    let playing = perf.as_ref().is_some_and(|p| p.playback.is_some());
    let guarded = if playing { Err("正在播放内置操作".into()) } else { guard::start() };
    if let Err(e) = &guarded {
        log(&format!("守护进程没有启动，本次不替换系统箭头：{e}"));
    }
    follow_mouse(options, &quit, guarded.is_ok(), perf, entry)
}

/// 外层 None 表示退出，内层是本轮的宠物右键位置。
fn pump(quit: &Handle, overlay: &Overlay, wait: u32) -> Option<Option<POINT>> {
    if unsafe { MsgWaitForMultipleObjectsEx(Some(&[quit.0]), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) } == WAIT_OBJECT_0
    {
        return None;
    }
    let mut pet_click = None;
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_RBUTTONUP && msg.hwnd == overlay.hwnd {
            pet_click = Some(msg.pt);
            continue;
        }
        if msg.message == WM_QUIT {
            return None;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY {
                break;
            }
        }
    }

    (!INBOX.get().quit).then_some(pet_click)
}

/// 连续测到第二次显示后的消息循环，覆盖首帧提交后等待交换链的时间。
struct PumpGap {
    label: &'static str,
    last: Instant,
    longest: Duration,
    frames: u8,
}

impl PumpGap {
    fn new(label: &'static str) -> Self {
        Self { label, last: Instant::now(), longest: Duration::ZERO, frames: 0 }
    }
    fn tick(&mut self) {
        let now = Instant::now();
        self.longest = self.longest.max(now - self.last);
        self.last = now;
    }
    fn report(&self) {
        log(&format!("{}主线程消息循环最长间隔 {:.2?}", self.label, self.longest));
    }
}

fn ready_to_restart(store: &Store) -> bool {
    if let Err(e) = store.flush() {
        log(&format!("设置未保存，暂缓重启更新：{:?}", e.kind()));
        return false;
    }
    true
}

#[test]
fn failed_save_keeps_update_pending() {
    let dir = std::env::temp_dir().join(format!("deskpaw-restart-{}", std::process::id()));
    let mut store = Store::open(&dir).unwrap();
    let path = dir.join("settings.json");
    std::fs::create_dir(&path).unwrap();
    store.update(|s| s.size = 93.).unwrap();
    assert!(!ready_to_restart(&store));
    std::fs::remove_dir(&path).unwrap();
    assert!(ready_to_restart(&store));
    drop(store);
    assert_eq!(Store::open(&dir).unwrap().settings().size, 93.);
    std::fs::remove_dir_all(dir).unwrap();
}

fn follow_mouse(
    mut options: Options,
    quit: &Handle,
    replace_pointer: bool,
    perf: Option<Perf>,
    entry: &update::Entry,
) -> Result<Exit> {
    let measuring = perf.is_some();
    let meter = perf.map(Meter::new);
    let origin = meter.as_ref().and_then(Meter::origin);
    let mut at = origin.or_else(cursor).unwrap_or_default();
    // 播放内置操作时用的是临时设置，不让人改
    if origin.is_none() {
        window::OPEN.set(window::open_message());
    }
    // 窗口按最大的角色准备，调大小和换屏幕时都不用重建。
    let mut largest = desktop::largest_scale();
    let mut startup = PumpGap::new("启动");
    let overlay = Overlay::new(options.display, Frame::new(largest).size)?;
    let mut listening = overlay
        .listen(true)
        .inspect_err(|e| {
            log(&format!("点击和滚轮监听失败：{e}"));
        })
        .is_ok();

    let dir = std::env::var_os("LOCALAPPDATA").ok_or("找不到本地应用目录")?;
    // 播放内置操作时用默认设置，不读也不改用户的设置，也不触发迁移。
    let scratch =
        origin.map(|_| Scratch(std::env::temp_dir().join(format!("deskpaw-playback-{}", std::process::id()))));
    let store_dir = match &scratch {
        Some(scratch) => scratch.0.clone(),
        None => {
            let root = std::path::Path::new(&dir);
            let migration = cat_settings::migrate::prepare(&root.join("CatCursorRs"), &root.join("DeskPaw"));
            if let cat_settings::migrate::Migration::Fallback { error, .. } = &migration {
                log(&format!("设置迁移失败，本次暂继续使用旧目录：{error}"));
            }
            migration.dir().to_path_buf()
        }
    };
    let mut store = Store::open(store_dir)?;
    let mut keys = hotkeys::Registry::new(overlay.hwnd, store.settings().hotkeys);
    if scratch.is_some() {
        store.update(|s| s.sounds = false)?;
    }
    // 启动参数里的速度一直有效，直到用户在设置窗口里修改。
    if options.follow == 24. {
        options.follow = store.settings().follow_speed;
    }
    if options.follow_dragging == 40. {
        options.follow_dragging = store.settings().drag_speed();
    }
    let builtins = cat_core::builtins();
    let mut catalog: Option<Arc<cat_update::content::Catalog>> = None;
    // 启动首帧只读内置角色，不阻塞于内容包磁盘校验；找不到存档角色时暂用首个内置角色，保留原存档。
    let selected = builtins.iter().find(|c| c.id == store.settings().selected).unwrap_or(&builtins[0]);
    // 只有存档引用了扩展角色或扩展服装时，才在首帧显示前短暂等待后台内容包加载（最多 0.5 秒）。
    let wait_content =
        !measuring && store.settings().enabled && crate::scene::needs_content_pack(store.settings(), &builtins);
    let mut early_updates = wait_content.then(|| update::watch(store.settings().auto_update));
    // 播放内置操作时每次的眨眼等随机动作也相同。
    let seed = if origin.is_some() { 1 } else { std::process::id().into() };
    let mut scene = Scene::new(selected, seed, store.settings());
    desktop::restore(&mut scene, &mut store, at)?;
    let mut fish = desktop::Fish::default();
    let mut interactive = false;
    let mut popup: Option<ActiveMenu> = None;
    let mut from_pet = false;
    let mut suppress = false;
    let mut scale = scene.scale();
    let mut keyboard = window::Keyboard::default();
    keyboard.sync(overlay.hwnd, origin.is_none() && store.settings().enabled && store.settings().keyboard_interact)?;
    let mut tracks: Option<trail::Trail> = None;
    let mut ball = ball::Ball::new()?;
    let audio = cat_audio::Audio::new().map_err(|e| log(&e.to_string())).ok();
    let mut volume = system::Volume::new();

    // 着色器和第一帧都在窗口显示之前准备好，否则启动时窗口会被系统当作无响应而盖上黑框。
    // 开机早期桌面或显示设备可能还没就绪：期间只等不显示窗口、不碰系统指针，并保持响应退出信号。
    let mut startup_backoff = Backoff::for_startup(*entry == update::Entry::Background);
    let mut waited_content = false;
    let mut early_notices = Vec::new();
    let (first, first_presented) = loop {
        let ready = !fault::startup_not_ready("startup-display", 2) && desktop::ready();
        let attempt: Result<(Presenter, bool)> = if !ready {
            Err("桌面或显示设备尚未就绪".into())
        } else {
            largest = desktop::largest_scale();
            if startup_backoff.failures > 0 {
                at = origin.or_else(cursor).unwrap_or(at);
                desktop::restore(&mut scene, &mut store, at)?;
                scale = scene.scale();
            }
            match present::prepare(selected, None, store.settings()) {
                Err(e) => Err(e.into()),
                Ok(preparation) => {
                    while !preparation.is_finished() {
                        if pump(quit, &overlay, 10).is_none() {
                            return Ok(Exit::Quit);
                        }
                        startup.tick();
                    }
                    let created =
                        Presenter::new(options.display, &overlay, Frame::new(largest.max(scale)), preparation);
                    match created {
                        Err(e) => Err(e),
                        Ok(mut first) => {
                            if !waited_content {
                                waited_content = true;
                                if let Some(updates) = &mut early_updates {
                                    let deadline = Instant::now() + crate::update::CONTENT_STARTUP_WAIT;
                                    loop {
                                        while let Some(text) = updates.poll() {
                                            early_notices.push(text);
                                        }
                                        if updates.initial_load_done() || Instant::now() >= deadline {
                                            break;
                                        }
                                        if pump(quit, &overlay, 10).is_none() {
                                            return Ok(Exit::Quit);
                                        }
                                        startup.tick();
                                    }
                                    if let Some(next_catalog) = updates.take_catalog() {
                                        log(&format!(
                                            "已加载内容包 {}（{} 个角色，{} 件服装，{} 个套装，{} 个动作，{} 组声音，{} 个玩具，{} 项脚印）",
                                            next_catalog.version,
                                            next_catalog.characters.len(),
                                            next_catalog.wardrobe.items().len(),
                                            next_catalog.sets.items().len(),
                                            next_catalog.moves.items().len(),
                                            next_catalog.sounds.groups().len(),
                                            next_catalog.toys.items().len(),
                                            next_catalog.footprints.shapes().len() + next_catalog.footprints.surfaces().len()
                                        ));
                                        if let Some(audio) = &audio {
                                            audio.reload(next_catalog.sounds.clone());
                                        }
                                        scene.apply_initial_catalog(next_catalog.clone(), store.settings());
                                        desktop::restore(&mut scene, &mut store, at)?;
                                        scale = scene.scale();
                                        catalog = Some(next_catalog);
                                    }
                                }
                            }
                            first
                                .show(&overlay, desktop::point(scene.feet()), Frame::new(largest.max(scale)), &scene, scale)
                                .map(|presented| (first, presented))
                        }
                    }
                }
            }
        };
        match attempt {
            Ok(first) => break first,
            Err(e) => {
                let Some(wait) = startup_backoff.fail(Instant::now()) else {
                    return Err(e);
                };
                log(&format!(
                    "启动等待显示设备就绪（第 {} 次，{} 毫秒后重试）：{e}",
                    startup_backoff.failures,
                    wait.as_millis()
                ));
                let until = Instant::now() + wait;
                while Instant::now() < until {
                    let left = until.saturating_duration_since(Instant::now()).as_millis().min(50) as u32;
                    if pump(quit, &overlay, left).is_none() {
                        return Ok(Exit::Quit);
                    }
                }
                startup = PumpGap::new("启动");
            }
        }
    };
    let gpu_name = first.gpu_name().to_owned();
    // 显卡出错后、重建之前为空。
    let mut presenter = Some(first);
    startup.frames = 1;
    let mut gap = Some(startup);
    let mut preparing: Option<present::Preparation> = None;
    let mut tray = tray::Tray::new(&overlay)?;
    window::RESTART.set(tray.restart);
    // 仅在第一帧成功且允许显示时才把窗口放到桌面，避免全屏启动时闪现。
    const SCREEN_POLL_MS: u32 = 150;
    let mut covered = notice::fullscreen();
    let mut next_check = Instant::now() + Duration::from_millis(SCREEN_POLL_MS.into());
    let s = store.settings();
    let pt = if s.follow_cursor { cursor().unwrap_or(at) } else { desktop::point(scene.feet()) };
    let mut fullscreen =
        cat_core::Fullscreen::at_startup(s.hide_fullscreen && origin.is_none() && notice::contains(covered, pt));
    let mut visible = first_presented && s.enabled && !fullscreen.hidden();
    if visible {
        overlay.show(true);
    }
    let mut activity = cat_core::InputActivity::default();
    let mut last_cursor = at;
    let mut pending_notices = Vec::new();
    for text in early_notices {
        if tray.is_added() {
            tray.notify(&text);
        } else {
            pending_notices.push(text);
        }
    }
    log(&format!("已启动：{:?}，{}，跟随 {}/{}", options.display, gpu_name, options.follow, options.follow_dragging));
    // 首帧显示后在后台线程核对开机启动路径，不拖慢首帧；性能测量、关闭或被任务管理器禁用时不写注册表。
    if !measuring {
        if let Ok(path) = exe() {
            autostart::sync_moved_exe_async(path);
        }
    }

    let mut studio = studio::Host::default();
    studio.busy = keys.busy;
    if let Some(loaded) = &catalog {
        studio.catalog(loaded.clone());
    }
    // 小猫的第一帧已经准备好，这时再打开设置窗口。它在自己的线程里运行，打不开也不影响小猫。
    if *entry == update::Entry::Manual && store.settings().open_settings_on_start {
        studio.open(store.settings(), at, tray.icon());
    }
    // 比显示部分后声明，所以先释放：写最后一段时显卡资源还在，占用才读得准。
    let mut meter = meter;
    if let Some(meter) = &mut meter {
        meter.start(options.display, &gpu_name, at)?;
    }
    let mut backoff = Backoff::default();
    let mut fault = fault::Display::new();
    let mut dot: Option<(f64, bool)> = None; // 圆点当前的缩放比例，以及是否显示
    let mut dot_checked = Instant::now();
    let mut tray_retry = Instant::now();
    let mut raised = Instant::now();
    let mut before = Instant::now();
    let mut last_alpha = 255;
    let mut updates = early_updates.unwrap_or_else(|| {
        if measuring {
            Updates::off()
        } else {
            update::watch(store.settings().auto_update)
        }
    });
    if let update::Entry::RolledBack(version) = entry {
        let msg = format!("新版本 {version} 启动失败，已换回 {}", crate::update::VERSION);
        if tray.is_added() {
            tray.notify(&msg);
        } else {
            pending_notices.push(msg);
        }
    }
    updates.auto_content(store.settings().auto_content);
    let mut card = None;
    let mut unpack_pending = exe().is_ok_and(|path| folder::should_remind(entry, measuring, &path));
    let mut unpack = None;
    let mut opening: Option<std::thread::JoinHandle<bool>> = None;
    const OPEN_FAILED: &str = "无法打开程序所在文件夹，请检查文件是否已移动或删除。";
    let mut balloon = None;
    let mut unconfirmed = (*entry == update::Entry::Updated).then(Instant::now);
    let mut food_retry = Instant::now();
    let mut trail_retry = Instant::now();
    let mut pointer_retry = Instant::now();
    let short_nap = std::env::var_os("DESKPAW_TRIAL_NAP").is_some();
    loop {
        // 必须用 MsgWaitForMultipleObjectsEx 查看队列。只调用 PeekMessage 时，鼠标静止约 5 秒后
        // 窗口会被系统当作无响应，猫身后出现黑框（上游 PR #88）。
        let wait = if !store.settings().enabled {
            500
        } else if fullscreen.hidden() {
            SCREEN_POLL_MS
        } else if scene.cat.state.act == cat_core::Act::Sleep && scene.cat.state.t > 45.0 && !ball.yarn.is_moving() {
            33
        } else {
            0
        };
        let Some(pet_click) = pump(quit, &overlay, wait) else { return Ok(Exit::Quit) };
        if let Some(sample) = &mut gap {
            sample.tick();
            if sample.frames >= 2 {
                sample.report();
                gap = None;
            }
        }
        let news = INBOX.take();
        if news.display_changed {
            largest = desktop::largest_scale();
            if let Some(active) = &mut popup {
                if active.is_pet() {
                    active.close_immediate();
                    popup = None;
                }
            }
        }
        if unconfirmed.is_some_and(|since| since.elapsed() > crate::update::HEALTHY_AFTER) {
            updates.confirm();
            unconfirmed = None;
        }
        if let Some(text) = updates.poll() {
            balloon = Some(text);
        }
        let poll_screen = Instant::now() >= next_check || news.display_changed;
        if poll_screen {
            next_check = Instant::now() + Duration::from_millis(SCREEN_POLL_MS.into());
            covered = notice::fullscreen();
        }
        let mut content_click = false;
        // Only one overlay owns notice clicks. Never pass an unpack click to a download button.
        let notice_click = news.notice.filter(|_| unpack.is_none());
        if news.display_changed || covered.is_some() || updates.show_card {
            unpack = None;
        } else if card.is_none() {
            if std::mem::take(&mut unpack_pending) {
                unpack = notice::Temporary::new(at).ok();
            }
            if unpack.as_mut().is_some_and(|notice| notice.finished(news.notice)) {
                unpack = None;
            }
        }
        if news.display_changed || !updates.show_card || covered.is_some() {
            card = None;
        } else {
            if card.is_none() {
                card = notice::Card::new(at).ok();
            }
            if let Some(active) = &mut card {
                match active.tick(&mut updates, notice_click) {
                    Ok(clicked) => content_click = clicked,
                    Err(_) => {
                        updates.show_card = false;
                        card = None;
                    }
                }
            } else {
                updates.show_card = false;
            }
        }
        if balloon.is_some()
            && !updates.show_card
            && covered.is_none()
            && !matches!(updates.content_status(), crate::update::ContentStatus::Checking)
            && (updates.content_status() != &crate::update::ContentStatus::Idle || !store.settings().auto_update)
        {
            tray.notify(&balloon.take().unwrap());
        }
        if let Some(next_catalog) = updates.take_catalog() {
            log(&format!(
                "已加载内容包 {}（{} 个角色，{} 件服装，{} 个套装，{} 个动作，{} 组声音，{} 个玩具，{} 项脚印）",
                next_catalog.version,
                next_catalog.characters.len(),
                next_catalog.wardrobe.items().len(),
                next_catalog.sets.items().len(),
                next_catalog.moves.items().len(),
                next_catalog.sounds.groups().len(),
                next_catalog.toys.items().len(),
                next_catalog.footprints.shapes().len() + next_catalog.footprints.surfaces().len()
            ));
            if let Some(audio) = &audio {
                audio.reload(next_catalog.sounds.clone());
            }
            scene.reload(next_catalog.clone(), store.settings());
            studio.catalog(next_catalog.clone());
            catalog = Some(next_catalog);
        }
        match updates.status() {
            Status::Updated(_) => UNCONFIRMED.store(false, Ordering::SeqCst),
            Status::Broken(why) => return Err(format!("更新无效：{why}").into()),
            _ => {}
        }
        // 权限提示等安全界面上读不到位置，保持原处。
        let real = cursor().unwrap_or(at);
        let mut script = None;
        match meter.as_mut().map_or(Ok(Play::Off), |m| m.play(&mut scene))? {
            Play::Off => at = real,
            Play::Step(to, step) => (at, script) = (to, Some(step)),
            Play::Over => return Ok(Exit::Quit),
        }
        if let Some(meter) = &mut meter {
            meter.frame(presenter.as_ref().map_or(Vec::new(), Presenter::timings))?;
        }

        if news.restart {
            tray.readd();
            tray_retry = Instant::now();
        } else if !tray.is_added() && tray_retry.elapsed() >= Duration::from_secs(1) {
            if tray.try_add() {
                log("托盘图标已就绪");
            }
            tray_retry = Instant::now();
        }
        if tray.is_added() && !pending_notices.is_empty() {
            for text in pending_notices.drain(..) {
                tray.notify(&text);
            }
        }
        let s = store.settings();
        if news.clicks.iter().any(|&c| c > 0) {
            if let Some(active) = &popup {
                active.dismiss_if_outside(at);
            }
        }
        let pet_click = pet_click.filter(|pt| {
            visible
                && s.enabled
                && !s.follow_cursor
                && !scene.cat.grabbed()
                && scene.cat.hit_test(scene.logical(pt.x, pt.y))
        });
        let pet = pet_click.is_some();
        if pet || news.menu {
            if let Some(active) = &mut popup {
                if active.is_pet() {
                    active.close_immediate();
                    popup = None;
                }
            }
        }
        if popup.is_none() && (news.menu || pet) {
            from_pet = pet;
            let menu = tray::Menu {
                pet,
                enabled: s.enabled,
                follow: s.follow_cursor,
                ball: ball.yarn.is_present(),
                feeding: scene.cat.food().is_some(),
                dress: !matches!(scene.character.look, cat_core::Look::Picture(_)),
                ready: matches!(updates.status(), Status::Ready(_)),
            };
            let anchor = pet_click.unwrap_or(at);
            if pet {
                popup = pet_menu::Session::open(anchor, desktop::point(scene.feet()), scene.scale(), menu)
                    .map(ActiveMenu::Pet)
                    .inspect_err(|e| log(&format!("无法启动宠物菜单：{e}")))
                    .ok();
                if popup.is_none() {
                    popup = spawn_native_popup(anchor, menu, updates.content_status().action());
                }
            } else {
                popup = spawn_native_popup(anchor, menu, updates.content_status().action());
            }
        }
        suppress |= popup.is_some();
        let cmd = if news.hotkey != 0 {
            keys.command(news.hotkey)
        } else if let Some(active) = &mut popup {
            let (cmd, finished) = active.poll();
            if finished {
                popup = None;
            }
            cmd
        } else {
            0
        };
        let dot_scale = scale_at(at);
        let mut jump = false;
        if news.studio || cmd == tray::STUDIO {
            studio.open(store.settings(), at, tray.icon())
        }
        studio.info(&updates.info());
        let mut check = false;
        let mut install = false;
        let mut edited = false;
        let mut dress = false;
        let was_follow = store.settings().follow_cursor;
        let cat_view = match &catalog {
            Some(c) => crate::studio::CatalogView::from_catalog(c),
            None => crate::studio::CatalogView::builtin(&builtins),
        };
        if opening.as_ref().is_some_and(|task| task.is_finished()) {
            if !opening.take().is_some_and(|task| task.join().unwrap_or(false)) {
                pending_notices.push(OPEN_FAILED.to_owned());
            }
        }
        while let Some((action, value, random)) = studio.next() {
            use crate::studio::Action::*;
            if action == ContentAction {
                content_click = true;
                continue;
            }
            if let Bind(i, k) = action {
                let current = store.settings().hotkeys;
                let unchanged = current[i] == k && !keys.busy[i];
                let duplicate = k.is_some() && current[i] != k && current.contains(&k);
                let failed = !unchanged && (duplicate || !keys.replace(i, k));
                if !failed && current[i] != k {
                    store.update(|s| s.hotkeys[i] = k)?;
                }
                studio.key_result(store.settings().hotkeys, keys.busy, failed.then_some(i));
                continue;
            }
            if action == InstallUpdate {
                install = true;
                continue;
            }
            if action == OpenFolder {
                if opening.is_none() {
                    match std::thread::Builder::new().name("open-folder".into()).spawn(folder::reveal) {
                        Ok(task) => opening = Some(task),
                        Err(_) => pending_notices.push(OPEN_FAILED.to_owned()),
                    }
                }
                continue;
            }
            if action == CheckUpdate {
                check = true;
                continue;
            }
            if let TryIdleMove(idx) = action {
                if store.settings().enabled {
                    if let Some(mv) = cat_view.moves.items().get(idx) {
                        scene.cat.try_idle_move(mv.clone());
                    }
                }
                continue;
            }
            dress |= action.changes_outfit();
            store.update(|s| crate::studio::edit(s, cat_view, action, value, random))?;
            if action == Toggle(crate::studio::Field::AutoUpdate) {
                updates.set_auto(store.settings().auto_update);
            }
            if action == Toggle(crate::studio::Field::AutoContent) {
                updates.auto_content(store.settings().auto_content);
                if store.settings().auto_content
                    && store.settings().auto_update
                    && matches!(updates.content_status(), crate::update::ContentStatus::Available(_))
                {
                    updates.content_action();
                }
            }
            if matches!(action, Step(crate::studio::Field::Speed, _) | SetNumber(crate::studio::Field::Speed)) {
                options.follow = store.settings().follow_speed;
                options.follow_dragging = store.settings().drag_speed();
            }
            edited = true;
        }
        if edited {
            let s = store.settings();
            jump = scene.sync_settings(cat_view.characters, catalog.clone(), seed, s, dress);
            if s.follow_cursor != was_follow {
                scene.cat.set_home((!s.follow_cursor).then_some(scene.cat.pos));
            }
            if !jump && !s.follow_cursor {
                desktop::fit(&mut scene, &mut store)?;
            }
        }
        if content_click || cmd == tray::CONTENT {
            if matches!(updates.content_status(), crate::update::ContentStatus::Updated(_)) {
                updates.show_card = false;
                studio.open(store.settings(), at, tray.icon());
                studio.jump(match updates.offer.as_ref().map(|o| o.first_kind.as_str()) {
                    Some("outfit" | "set") => crate::studio::PAGE_WARDROBE,
                    Some("move" | "toy") => crate::studio::PAGE_ACTIONS,
                    Some("track" | "sound") => crate::studio::PAGE_SETTINGS,
                    _ => crate::studio::PAGE_CHARACTERS,
                });
            } else {
                updates.content_action();
            }
        }
        if check || install || cmd == tray::UPDATE || news.balloon {
            let info = updates.info();
            match updates.status() {
                Status::Ready(_) if install || cmd == tray::UPDATE || news.balloon => {
                    if ready_to_restart(&store) {
                        return Ok(Exit::Update);
                    }
                    tray.notify("设置暂时无法保存，请检查磁盘空间和写入权限后再重启更新。");
                }
                Status::Manual(_) => update::open_page(),
                // 点“已是最新”之类的提示不用做什么
                _ if check && info.button().1 => updates.check(),
                _ => {}
            }
        }
        match cmd {
            tray::EXIT => {
                store.flush()?;
                return Ok(Exit::Quit);
            }
            tray::FOLLOW => {
                let follow = !store.settings().follow_cursor;
                scene.cat.set_home((!follow).then_some(scene.cat.pos));
                store.update(|s| s.follow_cursor = follow)?;
                if !follow {
                    pointer::restore();
                    dot = None;
                    desktop::fit(&mut scene, &mut store)?;
                }
            }
            tray::RANDOM => {
                let choice = Some(seed ^ scene.cat.state.time.to_bits() as u64);
                store.update(|s| scene.dress(s, choice))?;
            }
            tray::BALL if ball.yarn.is_present() => ball.hide(),
            tray::BALL if store.settings().enabled => {
                let start = if from_pet && news.hotkey == 0 { desktop::point(scene.feet()) } else { at };
                ball.yarn.toss_seeded(
                    start.x.into(),
                    start.y.into(),
                    scale_at(start),
                    seed ^ scene.cat.state.time.to_bits() as u64,
                )
            }
            _ => {}
        }
        if cmd == tray::ENABLE {
            store.update(|s| s.enabled = !s.enabled)?;
            if store.settings().enabled {
                jump = true;
            } else {
                ball.hide();
            }
        }
        if cmd != 0 {
            studio.sync(store.settings());
        }
        let s = store.settings();
        if !s.hide_fullscreen || origin.is_some() {
            fullscreen = Default::default();
        } else if poll_screen {
            let pt = if s.follow_cursor { at } else { desktop::point(scene.feet()) };
            fullscreen.sample(notice::contains(covered, pt));
        }
        let hidden = fullscreen.hidden();
        if hidden && listening && overlay.listen(false).is_ok() {
            listening = false;
        }
        if !hidden && !listening && poll_screen {
            listening = overlay.listen(true).is_ok();
        }
        if (visible || dot.is_some()) && (!s.enabled || hidden) {
            visible = false;
            overlay.show(false);
            ball.suspend();
            tracks = None;
            fish.hide();
            pointer::restore();
            dot = None;
            if let Some(audio) = &audio {
                audio.stop();
            }
            activity = Default::default();
        }
        if (!s.enabled || hidden || s.follow_cursor) && popup.as_ref().is_some_and(ActiveMenu::is_pet) {
            if let Some(active) = &mut popup {
                active.close_immediate();
            }
            popup = None;
        }
        let now = Instant::now();
        // 等待和卡顿后不让动画跳一大步。
        let dt = (now - before).as_secs_f64().clamp(0.0005, 0.05);
        before = now;
        keyboard.sync(
            overlay.hwnd,
            !hidden && origin.is_none() && store.settings().enabled && store.settings().keyboard_interact,
        )?;
        let (typed, key_zone) = keyboard.sample(&news);
        let changed = volume.as_mut().and_then(system::Volume::change);
        if !store.settings().enabled {
            pointer::restore();
            continue;
        }

        if jump {
            desktop::restore(&mut scene, &mut store, at)?;
        } else if (news.display_changed || news.settings_changed) && !scene.cat.grabbed() {
            desktop::fit(&mut scene, &mut store)?;
        }
        if hidden {
            pointer::restore();
            continue;
        }
        let follow = store.settings().follow_cursor;
        let p =
            if follow || scene.cat.grabbed() { scene.cursor(at.x, at.y, dot_scale) } else { scene.logical(at.x, at.y) };
        if cmd == tray::FEED {
            if let Err(e) = desktop::feed(&mut scene, at) {
                log(&format!("暂时无法喂食：{e}"));
            }
        }
        // 切换主题时系统会重新加载指针，所以收到通知就补换，另外每 2 秒补一次。
        let stale = news.settings_changed || dot_checked.elapsed() > Duration::from_secs(2);
        let s = store.settings();
        let show = s.show_dot;
        if !visible || !follow || !s.hide_pointer || popup.is_some() {
            dot = None;
            pointer::restore();
        } else if replace_pointer && now >= pointer_retry && (dot != Some((dot_scale, show)) || stale) {
            match pointer::replace(dot_scale, show) {
                Ok(()) => dot = Some((dot_scale, show)),
                Err(e) => {
                    // 两种指针可能只换成功一种，立即撤销，避免每帧重试。
                    pointer::restore();
                    dot = None;
                    pointer_retry = now + Duration::from_secs(2);
                    log(&format!("替换系统箭头失败：{e}"));
                }
            }
            dot_checked = now;
        }
        // 其他置顶窗口（例如任务栏）可能会盖住猫。
        if popup.is_none() && raised.elapsed() > Duration::from_millis(200) {
            overlay.raise();
            raised = now;
        }

        // 原始输入报告的是物理按键，左右互换时要换回来。
        let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let mut clicks = news.clicks;
        if swapped {
            clicks.swap(0, 1);
        }
        let primary = if swapped { VK_RBUTTON } else { VK_LBUTTON };
        let mut mouse = MouseSample {
            p,
            typed,
            key_zone,
            left: unsafe { GetAsyncKeyState(primary.0.into()) } < 0,
            right: unsafe { GetAsyncKeyState(if swapped { VK_LBUTTON } else { VK_RBUTTON }.0.into()) } < 0,
            other: unsafe { GetAsyncKeyState(VK_MBUTTON.0.into()) } < 0,
            left_clicks: clicks[0],
            right_clicks: clicks[1],
            other_clicks: clicks[2],
            scroll: news.scroll,
            volume: changed,
            busy: system::busy(),
            small: false,
        };
        // 菜单关闭后等所有按键松开，丢掉选项点击和取消点击。
        if suppress {
            suppress = popup.is_some() || mouse.left || mouse.right || mouse.other;
            mouse.left = false;
            mouse.right = false;
            mouse.other = false;
            mouse.left_clicks = 0;
            mouse.right_clicks = 0;
            mouse.other_clicks = 0;
            mouse.typed = false;
            mouse.key_zone = None;
            mouse.scroll = 0.;
        }
        if let Some(step) = &script {
            mouse = step.sample(p);
            if step.ball != ball.yarn.is_present() {
                ball.toggle(at, dot_scale);
            }
        }
        if let Err(e) = perf::time(Phase::Ball, || ball.step(at, mouse.left, mouse.left_clicks > 0, dt)) {
            ball.hide();
            log(&format!("已收起毛线球：{e}"));
        }
        // 测量静止的球时，角色不去碰它。
        let area = (ball.yarn.is_present() && script.is_none())
            .then(|| {
                let (x, y) = ball.yarn.position();
                let (ball_at, feet) = (desktop::point(p2(x, y)), desktop::point(scene.feet()));
                desktop::same_screen(&[ball_at, feet, if follow { at } else { feet }]).then_some(ball.area)
            })
            .flatten();
        scene.see_ball(&ball.yarn, area);
        let moving = at.x != last_cursor.x || at.y != last_cursor.y;
        last_cursor = at;
        let detect = s.step_aside && listening && follow && scene.cat.can_step_aside() && !suppress && origin.is_none();
        let typing = activity.typing(dt, detect, &mouse, || {
            (window::input_time(), moving || news.mouse_event || INBOX.get().mouse_event)
        });
        let direction = if !typing {
            0.
        } else if desktop::work_area(at).is_ok_and(|r| at.x - r.left > r.right - at.x) {
            -1.
        } else {
            1.
        };
        scene.cat.step_aside(dt, direction);
        let previous_home = scene.cat.home();
        if short_nap
            && follow
            && scene.cat.idle >= 4.
            && scene.cat.state.act == cat_core::Act::Idle
            && !scene.cat.catching_up()
        {
            scene.cat.idle = 81.;
        }
        if let Some(sound) = perf::time(Phase::Step, || scene.step(dt, &mouse, options)) {
            let s = store.settings();
            let bank = catalog.as_deref().map_or_else(|| cat_audio::SoundBank::builtin(), |c| &c.sounds);
            if let Some(audio) = audio.as_ref().filter(|_| crate::scene::audible(s, bank, &sound)) {
                audio.play(&sound, s.sound_volume as f32);
            }
        }
        if let Some((vx, vy)) = scene.ball_hit() {
            ball.yarn.hit(vx, vy);
        }
        if scene.cat.home() != previous_home {
            desktop::fit(&mut scene, &mut store)?;
        }
        let accepts = !follow && (scene.cat.grabbed() || scene.cat.hit_test(scene.logical(at.x, at.y)));
        if accepts != interactive {
            overlay.interactive(accepts)?;
            interactive = accepts;
        }
        if scene.cat.food().is_none() || now >= food_retry {
            if let Err(e) = fish.show(&scene) {
                fish.hide();
                food_retry = now + Duration::from_secs(1);
                log(&format!("暂时无法显示食物：{e}"));
            }
        }
        let mode_off = store.settings().track == cat_settings::Track::Off;
        if (!mode_off && now >= trail_retry) || tracks.is_some() {
            let trail = tracks.get_or_insert_with(Default::default);
            let footprints = catalog.as_deref().map_or_else(|| cat_core::FootprintLibrary::builtin(), |c| &c.footprints);
            if let Err(e) = trail.update(
                [
                    Some(&overlay),
                    ball.yarn.is_present().then_some(&ball.window),
                    fish.window.as_ref().filter(|_| scene.cat.food().is_some()),
                ],
                &scene,
                store.settings(),
                footprints,
                now,
                jump || news.display_changed,
            ) {
                log(&format!("暂时无法显示脚印：{e}"));
                tracks = None;
                trail_retry = now + Duration::from_secs(1);
            } else if mode_off && trail.empty() {
                tracks = None;
            }
        }
        let scale = scene.scale();

        if last_alpha != scene.alpha && options.display == crate::options::Display::Wgpu {
            use windows::Win32::UI::WindowsAndMessaging::{SetLayeredWindowAttributes, LWA_ALPHA};
            unsafe {
                SetLayeredWindowAttributes(overlay.hwnd, Default::default(), scene.alpha, LWA_ALPHA)?;
            }
            last_alpha = scene.alpha;
        }
        let (feet, room) = (desktop::point(scene.feet()), Frame::new(largest.max(scale)));
        // 显卡驱动更新或崩溃：隔一会儿重建，连续失败才放弃。等待期间照常处理托盘和退出。
        let shown = match &mut presenter {
            Some(p) => {
                fault.lose(p);
                p.show(&overlay, feet, room, &scene, scale)
            }
            None if preparing.as_ref().is_some_and(|job| job.is_finished()) => {
                Presenter::new(options.display, &overlay, room, preparing.take().unwrap())
                    .and_then(|mut p| p.show(&overlay, feet, room, &scene, scale).map(|presented| (p, presented)))
                    .map(|(p, presented)| {
                        log(&format!("已重新准备显示：{}", p.gpu_name()));
                        presenter = Some(p);
                        backoff.recovered(Instant::now());
                        presented
                    })
            }
            None if preparing.is_none() && backoff.ready(now) => {
                gap = Some(PumpGap::new("重建"));
                fault.rebuild().and_then(|()| {
                    preparing = Some(present::prepare(&scene.character, catalog.clone(), store.settings())?);
                    Ok(false)
                })
            }
            None => Ok(false),
        };
        if !visible && matches!(shown, Ok(true)) {
            overlay.show(true);
            visible = true;
        }
        if presenter.is_some() {
            if let Some(gap) = &mut gap {
                gap.frames += 1;
            }
        }
        if let Err(e) = shown {
            gap = None;
            presenter = None;
            let Some(wait) = backoff.fail(Instant::now()) else {
                return Err(format!("显示失败，程序已停止：{e}").into());
            };
            log(&format!("显示失败（第 {} 次，{} 毫秒后重试）：{e}", backoff.failures, wait.as_millis()));
        }
        // 与桌面合成器同步。合成器不可用时改为短暂等待，避免占满处理器。
        if perf::time(Phase::Wait, || unsafe { DwmFlush() }).is_err() {
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

/// 当前正在显示的菜单：托盘保持系统原生菜单，宠物右键使用自绘菜单。
enum ActiveMenu {
    Native(Option<std::thread::JoinHandle<usize>>),
    Pet(pet_menu::Session),
}

impl ActiveMenu {
    fn is_pet(&self) -> bool {
        matches!(self, Self::Pet(_))
    }

    fn dismiss_if_outside(&self, at: POINT) {
        if let Self::Pet(session) = self {
            session.dismiss_if_outside(at);
        }
    }

    fn close_immediate(&mut self) {
        if let Self::Pet(session) = self {
            session.close_immediate();
        }
    }

    fn poll(&mut self) -> (usize, bool) {
        match self {
            Self::Native(handle) => {
                if handle.as_ref().is_none_or(|h| h.is_finished()) {
                    let cmd = handle.take().and_then(|h| h.join().ok()).unwrap_or_default();
                    (cmd, true)
                } else {
                    (0, false)
                }
            }
            Self::Pet(session) => (session.take_command().unwrap_or(0), session.is_finished()),
        }
    }
}

fn spawn_native_popup(anchor: POINT, menu: tray::Menu, content: Option<&'static str>) -> Option<ActiveMenu> {
    std::thread::Builder::new()
        .name("popup".into())
        .spawn(move || {
            tray::popup(anchor, menu, content).unwrap_or_else(|e| {
                log(&format!("无法打开菜单：{e}"));
                0
            })
        })
        .inspect_err(|e| log(&format!("无法启动菜单：{e}")))
        .ok()
        .map(|h| ActiveMenu::Native(Some(h)))
}

/// 播放内置操作时用的临时设置目录，结束后删除。
struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cursor() -> Option<POINT> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok().map(|()| at)
}

/// 某个位置所在屏幕的缩放比例，1.0 即 100%。
fn scale_at(at: POINT) -> f64 {
    let (mut x, mut y) = (0, 0);
    let monitor = unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) };
    match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x > 0 => f64::from(x) / 96.0,
        _ => 1.0,
    }
}
