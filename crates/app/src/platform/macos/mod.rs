//! macOS 系统层（完整版）：透明悬浮窗、Metal 渲染、设置窗口、小道具与脚印、自绘右键菜单、
//! 全局快捷键、15 区键盘互动、LaunchAgent 开机自启、可选隐藏箭头与自动/内容包热更新。
#![warn(dead_code)]

mod autostart;
mod bitmap;
mod desktop;
mod hotkeys;
mod install;
mod keyboard;
mod keymap;
mod notice;
mod overlay;
mod pet_menu;
mod pointer;
mod present;
mod props;
mod studio;
mod trail;
mod tray;
mod update;

use crate::backoff::Backoff;
use crate::macos_install::{ModalGate, ReopenAction, TerminateAction};
use crate::menu;
use crate::options::{Command, Options};
use crate::scene::Scene;
use crate::update::{Status, Updates};
use block2::RcBlock;
use cat_core::{math::p2, MouseSample};
use cat_settings::Store;
use cat_update::content::Catalog;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRunLoop, NSRunLoopCommonModes,
    NSString, NSTimer,
};
use overlay::Overlay;
use present::Presenter;
use std::cell::{Cell, RefCell};
use std::error::Error;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tray::Tray;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const TAKEOVER_TIMEOUT: Duration = Duration::from_secs(5);
const TICK_INTERVAL: f64 = 1.0 / 60.0;

static SIGNAL_QUIT: AtomicBool = AtomicBool::new(false);
static SIGNAL_OPEN_STUDIO: AtomicBool = AtomicBool::new(false);
pub(super) static UNCONFIRMED: AtomicBool = AtomicBool::new(false);

/// 启动时保存当前可执行文件路径；整包更新替换 `.app` 后仍保持原逻辑路径不变。
pub(super) fn exe() -> Result<PathBuf> {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    if EXE.get().is_none() {
        let _ = EXE.set(std::env::current_exe()?);
    }
    Ok(EXE.get().cloned().unwrap_or_default())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    Quit,
    Update,
}

extern "C" fn on_quit_signal(_sig: libc::c_int) {
    SIGNAL_QUIT.store(true, Ordering::SeqCst);
}

extern "C" fn on_open_studio_signal(_sig: libc::c_int) {
    SIGNAL_OPEN_STUDIO.store(true, Ordering::SeqCst);
}

fn install_signal_handlers() {
    unsafe {
        libc::signal(libc::SIGINT, on_quit_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_quit_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR1, on_open_studio_signal as *const () as libc::sighandler_t);
    }
}

pub(super) fn app_support_dir() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or("找不到用户主目录（HOME）")?;
    Ok(PathBuf::from(home).join("Library/Application Support/DeskPaw"))
}

fn log_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Logs/DeskPaw/deskpaw.log"))
        .unwrap_or_else(|| std::env::temp_dir().join("deskpaw.log"))
}

/// 日志仅记录启动信息与错误，不记录鼠标轨迹或任何按键内容。
pub(super) fn log(message: &str) {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{}] {message}", std::process::id());
    }
}

pub fn report(message: &str) {
    log(message);
    eprintln!("{message}");
    if std::env::var_os("DESKPAW_QUIET").is_some() || UNCONFIRMED.load(Ordering::SeqCst) {
        return;
    }
    if let Some(mtm) = MainThreadMarker::new() {
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Warning);
        alert.setMessageText(ns_string!("DeskPaw（桌爪）"));
        let info = NSString::from_str(message);
        alert.setInformativeText(&info);
        alert.runModal();
    }
}

fn show_info_alert(mtm: MainThreadMarker, message: &str) {
    log(message);
    if std::env::var_os("DESKPAW_QUIET").is_some() || UNCONFIRMED.load(Ordering::SeqCst) {
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(ns_string!("DeskPaw（桌爪）"));
    alert.setInformativeText(&NSString::from_str(message));
    alert.runModal();
}

/// 基于 `flock` 的单实例锁：进程结束或异常终止后内核自动释放，无残留锁文件。
struct SingleInstance {
    _file: File,
}

impl SingleInstance {
    fn lock_path(dir: &Path) -> PathBuf {
        dir.join("deskpaw.lock")
    }

    fn try_acquire(dir: &Path) -> Result<Option<Self>> {
        std::fs::create_dir_all(dir)?;
        let mut file = OpenOptions::new().create(true).read(true).write(true).open(Self::lock_path(dir))?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                return Ok(None);
            }
            return Err(err.into());
        }
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        writeln!(file, "{}", std::process::id())?;
        let _ = file.sync_data();
        Ok(Some(Self { _file: file }))
    }

    fn read_pid(dir: &Path) -> Option<libc::pid_t> {
        let mut text = String::new();
        File::open(Self::lock_path(dir)).ok()?.read_to_string(&mut text).ok()?;
        text.trim().parse::<libc::pid_t>().ok().filter(|&pid| pid > 0)
    }

    fn wake_running_studio(dir: &Path) -> bool {
        let Some(pid) = Self::read_pid(dir) else {
            return false;
        };
        if pid == std::process::id() as libc::pid_t {
            return false;
        }
        unsafe { libc::kill(pid, libc::SIGUSR1) == 0 }
    }

    fn quit_running(dir: &Path) -> Result<()> {
        if let Some(lock) = Self::try_acquire(dir)? {
            drop(lock);
            return Ok(());
        }
        if let Some(pid) = Self::read_pid(dir) {
            if pid != std::process::id() as libc::pid_t {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
            }
        }
        let deadline = Instant::now() + TAKEOVER_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(lock) = Self::try_acquire(dir)? {
                drop(lock);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("正在运行的 DeskPaw 没有响应，请在活动监视器中结束它".into())
    }
}

#[derive(Default)]
struct InputInbox {
    clicks: [u32; 3],
    scroll: f64,
    pet_right_click: Option<cat_core::math::P2>,
}

struct InputMonitors {
    inbox: Rc<RefCell<InputInbox>>,
    global: Option<Retained<AnyObject>>,
    local: Option<Retained<AnyObject>>,
    _global_block: RcBlock<dyn Fn(NonNull<NSEvent>)>,
    _local_block: RcBlock<dyn Fn(NonNull<NSEvent>) -> *mut NSEvent>,
}

impl InputMonitors {
    fn new(pet_window_number: isize) -> Self {
        let inbox = Rc::new(RefCell::new(InputInbox::default()));
        let mask = NSEventMask::LeftMouseDown
            | NSEventMask::RightMouseDown
            | NSEventMask::RightMouseUp
            | NSEventMask::OtherMouseDown
            | NSEventMask::ScrollWheel;

        let inbox_g = Rc::clone(&inbox);
        let global_block = RcBlock::new(move |event: NonNull<NSEvent>| {
            let ev = unsafe { event.as_ref() };
            record_mouse_event(&inbox_g, ev, None);
        });
        let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &global_block);

        let inbox_l = Rc::clone(&inbox);
        let local_block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let ev = unsafe { event.as_ref() };
            record_mouse_event(&inbox_l, ev, Some(pet_window_number));
            event.as_ptr()
        });
        let local = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &local_block) };

        Self { inbox, global, local, _global_block: global_block, _local_block: local_block }
    }

    fn take(&self) -> ([u32; 3], f64, Option<cat_core::math::P2>) {
        let mut guard = self.inbox.borrow_mut();
        let out = (guard.clicks, guard.scroll, guard.pet_right_click.take());
        guard.clicks = [0; 3];
        guard.scroll = 0.0;
        out
    }
}

impl Drop for InputMonitors {
    fn drop(&mut self) {
        if let Some(m) = self.global.take() {
            unsafe { NSEvent::removeMonitor(&m) };
        }
        if let Some(m) = self.local.take() {
            unsafe { NSEvent::removeMonitor(&m) };
        }
    }
}

fn record_mouse_event(inbox: &RefCell<InputInbox>, event: &NSEvent, pet_window_number: Option<isize>) {
    let mut guard = inbox.borrow_mut();
    match event.r#type() {
        NSEventType::LeftMouseDown => guard.clicks[0] = guard.clicks[0].saturating_add(1),
        NSEventType::RightMouseDown => guard.clicks[1] = guard.clicks[1].saturating_add(1),
        NSEventType::RightMouseUp => {
            if let Some(win_no) = pet_window_number {
                if event.windowNumber() == win_no {
                    let loc = NSEvent::mouseLocation();
                    guard.pet_right_click = Some(p2(loc.x, loc.y));
                }
            }
        }
        NSEventType::OtherMouseDown => guard.clicks[2] = guard.clicks[2].saturating_add(1),
        NSEventType::ScrollWheel => {
            let dy = if event.hasPreciseScrollingDeltas() {
                event.scrollingDeltaY() / 30.0
            } else {
                event.scrollingDeltaY()
            };
            guard.scroll += dy;
        }
        _ => {}
    }
}

struct RuntimeState {
    options: Options,
    seed: u64,
    store: Store,
    builtins: Vec<cat_core::Character>,
    catalog: Option<Arc<Catalog>>,
    scene: Scene,
    audio: Option<cat_audio::Audio>,
    /// `presenter` 声明在 `overlay` 之前，确保 Metal `Surface` 先于 `CAMetalLayer` / `NSPanel` 释放。
    presenter: Option<Presenter>,
    overlay: Overlay,
    fish: props::Fish,
    ball: props::Ball,
    trail: trail::Trail,
    pet_menu: Option<pet_menu::Session>,
    studio: studio::Host,
    keys: hotkeys::Registry,
    keyboard: keyboard::KeyboardMonitor,
    cursor_overlay: pointer::CursorOverlay,
    updates: Updates,
    notice_card: Option<notice::Card>,
    unconfirmed: Option<Instant>,
    pending_notice: Option<String>,
    tray: Tray,
    monitors: InputMonitors,
    backoff: Backoff,
    before: Instant,
    raised: Instant,
    prev_pressed: usize,
    suppress: bool,
    sleep_skip: bool,
    exit: Exit,
    timer: Option<Retained<NSTimer>>,
}

impl RuntimeState {
    fn stop(&mut self, mtm: MainThreadMarker, exit: Exit) {
        self.exit = exit;
        if let Some(timer) = self.timer.take() {
            timer.invalidate();
        }
        pointer::restore();
        self.pet_menu = None;
        self.notice_card = None;
        self.studio.close();
        let _ = self.store.flush();
        stop_app(mtm);
    }
}

fn stop_app(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    app.stop(None);
    if let Some(event) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags::empty(),
        0.0,
        0,
        None,
        0,
        0,
        0,
    ) {
        app.postEvent_atStart(&event, true);
    }
}

/// 在后台线程用访达打开程序所在文件夹并选中 `.app`（或裸可执行文件），不阻塞主循环动画。
fn reveal_in_finder() {
    let Ok(current) = exe() else {
        log("无法定位当前程序路径，未打开访达");
        return;
    };
    let target = cat_update::bundle::bundle_root(&current).unwrap_or(current);
    let _ = std::thread::Builder::new().name("reveal-finder".into()).spawn(move || {
        let status = std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(&target)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if !status.is_ok_and(|s| s.success()) {
            log(&format!("访达未能打开路径：{}", target.display()));
        }
    });
}

fn ready_to_restart(store: &Store) -> bool {
    if let Err(e) = store.flush() {
        log(&format!("设置未保存，暂缓重启更新：{:?}", e.kind()));
        return false;
    }
    true
}

#[derive(Default)]
struct ControllerIvars {
    state: RefCell<Option<RuntimeState>>,
    modal: ModalGate,
    display_changed: Cell<bool>,
    exit_error: RefCell<Option<String>>,
    exit_reason: Cell<Option<Exit>>,
}

enum PendingModal {
    InputMonitoring,
    Info(&'static str),
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ControllerIvars]
    struct DeskPawController;

    unsafe impl NSObjectProtocol for DeskPawController {}

    unsafe impl NSApplicationDelegate for DeskPawController {
        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn display_changed(&self, _notification: &NSNotification) {
            self.ivars().display_changed.set(true);
        }

        /// 点击程序坞图标或再次从访达打开应用时，打开设置窗口或将其带到最前。
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _sender: &NSApplication, _has_visible_windows: bool) -> bool {
            self.open_studio_now();
            true
        }

        /// 关闭设置窗口后宠物继续常驻运行，不随最后一个普通窗口关闭而退出。
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _sender: &NSApplication) -> bool {
            false
        }

        /// 程序坞右键「退出」或 Cmd+Q 时，立即恢复系统鼠标、保存设置并释放所有悬浮窗与资源。
        /// 若此时正弹出模态提示框或主状态正被借用，先中止模态框并标记退出，交由主循环善后，绝不重入 panic。
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, sender: &NSApplication) -> NSApplicationTerminateReply {
            self.ivars().exit_reason.set(Some(Exit::Quit));
            pointer::restore();
            let (action, slot) = self.ivars().modal.try_should_terminate(&self.ivars().state);
            match action {
                TerminateAction::AbortModalAndDeferQuit => {
                    SIGNAL_QUIT.store(true, Ordering::SeqCst);
                    sender.abortModal();
                    NSApplicationTerminateReply::TerminateCancel
                }
                TerminateAction::CleanupAndTerminateNow => {
                    if let Some(mut guard) = slot {
                        if let Some(mut state) = guard.take() {
                            if let Some(timer) = state.timer.take() {
                                timer.invalidate();
                            }
                            state.studio.close();
                            state.pet_menu = None;
                            state.notice_card = None;
                            state.ball.hide();
                            state.fish.hide();
                            state.trail.clear();
                            state.overlay.set_visible(false);
                            let _ = state.store.flush();
                        }
                    }
                    NSApplicationTerminateReply::TerminateNow
                }
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            pointer::restore();
            if let Some(mut guard) = self.ivars().modal.try_borrow_for_will_terminate(&self.ivars().state) {
                if let Some(state) = guard.as_mut() {
                    if let Some(timer) = state.timer.take() {
                        timer.invalidate();
                    }
                    let _ = state.store.flush();
                }
            }
        }
    }

    impl DeskPawController {
        #[unsafe(method(onTick:))]
        fn on_tick(&self, _timer: &NSTimer) {
            autoreleasepool(|_| {
                self.tick();
            });
        }

        #[unsafe(method(onOpenSettings:))]
        fn on_open_settings(&self, _sender: Option<&AnyObject>) {
            self.open_studio_now();
        }
    }
);

impl DeskPawController {
    fn open_studio_now(&self) {
        let mtm = self.mtm();
        let (action, slot) = self.ivars().modal.try_reopen(&self.ivars().state);
        match action {
            ReopenAction::ActivateModalAndDefer => {
                let app = NSApplication::sharedApplication(mtm);
                app.activate();
                if let Some(modal_win) = app.modalWindow() {
                    modal_win.makeKeyAndOrderFront(None);
                }
            }
            ReopenAction::OpenStudioNow => {
                let raw_cursor = NSEvent::mouseLocation();
                let cursor = p2(raw_cursor.x, raw_cursor.y);
                if let Some(mut guard) = slot {
                    if let Some(state) = guard.as_mut() {
                        state.studio.open(mtm, state.store.settings(), cursor);
                    }
                }
            }
        }
    }

    fn new(mtm: MainThreadMarker, state: RuntimeState) -> Retained<Self> {
        let ivars = ControllerIvars {
            state: RefCell::new(Some(state)),
            modal: ModalGate::default(),
            display_changed: Cell::new(false),
            exit_error: RefCell::new(None),
            exit_reason: Cell::new(None),
        };
        let this = Self::alloc(mtm).set_ivars(ivars);
        unsafe { msg_send![super(this), init] }
    }

    fn tick(&self) {
        let pending_modal = self.tick_locked();
        if let Some(modal) = pending_modal {
            let mtm = self.mtm();
            {
                let _modal_guard = self.ivars().modal.enter_modal();
                NSApplication::sharedApplication(mtm).activate();
                match modal {
                    PendingModal::InputMonitoring => keyboard::prompt_input_monitoring(mtm),
                    PendingModal::Info(msg) => show_info_alert(mtm, msg),
                }
            }
            // 模态框关闭后，若期间收到退出信号由下次 tick 处理；否则若用户曾点击程序坞则补开设置。
            if !SIGNAL_QUIT.load(Ordering::SeqCst) && self.ivars().modal.take_pending_reopen() {
                self.open_studio_now();
            }
        }
    }

    fn tick_locked(&self) -> Option<PendingModal> {
        let mtm = self.mtm();
        let mut slot = self.ivars().modal.try_borrow_for_tick(&self.ivars().state)?;
        let Some(state) = slot.as_mut() else {
            return None;
        };

        if SIGNAL_QUIT.load(Ordering::SeqCst) {
            self.ivars().exit_reason.set(Some(Exit::Quit));
            state.stop(mtm, Exit::Quit);
            return None;
        }

        let raw_cursor = NSEvent::mouseLocation();
        let cursor = p2(raw_cursor.x, raw_cursor.y);

        if SIGNAL_OPEN_STUDIO.swap(false, Ordering::SeqCst) || self.ivars().modal.take_pending_reopen() {
            state.studio.open(mtm, state.store.settings(), cursor);
        }

        let display_changed = self.ivars().display_changed.replace(false);
        if display_changed {
            state.pet_menu = None;
            state.notice_card = None;
        }

        // 1. 推进软件与内容包更新后台消息
        if state.unconfirmed.is_some_and(|since| since.elapsed() > crate::update::HEALTHY_AFTER) {
            state.updates.confirm();
            state.unconfirmed = None;
        }
        if let Some(msg) = state.updates.poll() {
            state.pending_notice = Some(msg);
        }
        let mut content_click = false;
        let is_fs = notice::fullscreen(mtm);
        if !state.updates.show_card || is_fs {
            state.notice_card = None;
        } else {
            if state.notice_card.is_none() {
                state.notice_card = notice::Card::new(mtm, cursor).ok();
            }
            if let Some(card) = &mut state.notice_card {
                content_click = card.tick(&mut state.updates);
            } else {
                state.updates.show_card = false;
            }
        }
        if let Some(next_catalog) = state.updates.take_catalog() {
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
            if let Some(audio) = &state.audio {
                audio.reload(next_catalog.sounds.clone());
            }
            state.scene.reload(next_catalog.clone(), state.store.settings());
            state.studio.catalog(next_catalog.clone());
            state.catalog = Some(next_catalog);
        }
        match state.updates.status() {
            Status::Updated(_) => UNCONFIRMED.store(false, Ordering::SeqCst),
            Status::Broken(why) => {
                *self.ivars().exit_error.borrow_mut() = Some(format!("更新无效：{why}"));
                self.ivars().exit_reason.set(Some(Exit::Quit));
                state.stop(mtm, Exit::Quit);
                return None;
            }
            _ => {}
        }

        // 2. 收集本帧菜单栏、Carbon 快捷键、宠物自绘菜单和设置窗口产生的事件
        let mut studio_edits = Vec::new();
        let mut commands: Vec<(usize, bool)> = state.tray.take_commands().into_iter().map(|c| (c, false)).collect();
        for (cmd, hotkey) in state.keys.poll() {
            if state.studio.is_recording() && state.studio.forward_hotkey(hotkey, &mut studio_edits) {
                continue;
            }
            commands.push((cmd, false));
        }

        if let Some(pm) = &mut state.pet_menu {
            let (cmd, finished) = pm.tick(pointer::is_hidden());
            if let Some(c) = cmd {
                commands.push((c, true));
            }
            if finished {
                state.pet_menu = None;
            }
        }

        state.studio.info(&state.updates.info());
        state.studio.tick(&mut studio_edits);

        let mut jump = false;
        let mut check_update = false;
        let mut install_update = false;
        let mut edited = false;
        let mut dress = false;
        let mut keyboard_toggled_on = false;
        let was_follow = state.store.settings().follow_cursor;

        let cat_view = match &state.catalog {
            Some(c) => crate::studio::CatalogView::from_catalog(c),
            None => crate::studio::CatalogView::builtin(&state.builtins),
        };

        for (action, value, random) in studio_edits {
            use crate::studio::Action::*;
            if action == ContentAction {
                content_click = true;
                continue;
            }
            if let Bind(i, k) = action {
                let current = state.store.settings().hotkeys;
                let unchanged = current[i] == k && !state.keys.busy[i];
                let duplicate = k.is_some() && current[i] != k && current.contains(&k);
                let failed = !unchanged && (duplicate || !state.keys.replace(i, k));
                if !failed && current[i] != k {
                    if let Err(e) = state.store.update(|s| s.hotkeys[i] = k) {
                        log(&format!("保存快捷键失败：{e}"));
                    }
                }
                state.studio.key_result(state.store.settings().hotkeys, state.keys.busy, failed.then_some(i));
                continue;
            }
            if action == InstallUpdate {
                install_update = true;
                continue;
            }
            if action == CheckUpdate {
                check_update = true;
                continue;
            }
            if action == OpenFolder {
                reveal_in_finder();
                continue;
            }
            if let TryIdleMove(idx) = action {
                if state.store.settings().enabled {
                    if let Some(mv) = cat_view.moves.items().get(idx) {
                        state.scene.cat.try_idle_move(mv.clone());
                    }
                }
                continue;
            }
            let was_keys = state.store.settings().keyboard_interact;
            dress |= action.changes_outfit();
            if let Err(e) = state.store.update(|s| crate::studio::edit(s, cat_view, action, value, random)) {
                log(&format!("保存设置失败：{e}"));
            }
            if action == Toggle(crate::studio::Field::Keys) && !was_keys && state.store.settings().keyboard_interact {
                keyboard_toggled_on = true;
            }
            if action == Toggle(crate::studio::Field::AutoUpdate) {
                state.updates.set_auto(state.store.settings().auto_update);
            }
            if action == Toggle(crate::studio::Field::AutoContent) {
                state.updates.auto_content(state.store.settings().auto_content);
                if state.store.settings().auto_content
                    && state.store.settings().auto_update
                    && matches!(state.updates.content_status(), crate::update::ContentStatus::Available(_))
                {
                    state.updates.content_action();
                }
            }
            if matches!(action, Step(crate::studio::Field::Speed, _) | SetNumber(crate::studio::Field::Speed)) {
                state.options.follow = state.store.settings().follow_speed;
                state.options.follow_dragging = state.store.settings().drag_speed();
            }
            edited = true;
        }

        if edited {
            let s = state.store.settings();
            jump = state.scene.sync_settings(cat_view.characters, state.catalog.clone(), state.seed, s, dress);
            if s.follow_cursor != was_follow {
                state.scene.cat.set_home((!s.follow_cursor).then_some(state.scene.cat.pos));
            }
            if !jump && !s.follow_cursor {
                if let Err(e) = desktop::fit(mtm, &mut state.scene, &mut state.store) {
                    log(&format!("桌宠位置校正失败：{e}"));
                }
            }
        }

        // 3. 执行菜单/快捷键命令
        for (cmd, from_pet) in commands {
            match cmd {
                menu::STUDIO => state.studio.open(mtm, state.store.settings(), cursor),
                menu::ENABLE => {
                    let next = !state.store.settings().enabled;
                    if let Err(e) = state.store.update(|s| s.enabled = next) {
                        log(&format!("保存启用状态失败：{e}"));
                    }
                    state.overlay.set_visible(next);
                    if next {
                        jump = true;
                    } else {
                        state.overlay.set_interactive(false);
                        state.ball.hide();
                        state.fish.hide();
                        state.trail.clear();
                        state.pet_menu = None;
                        state.cursor_overlay.sync(mtm, false, false, cursor, 1.0);
                    }
                    state.studio.sync(state.store.settings());
                }
                menu::FOLLOW => {
                    let follow = !state.store.settings().follow_cursor;
                    state.scene.cat.set_home((!follow).then_some(state.scene.cat.pos));
                    if let Err(e) = state.store.update(|s| s.follow_cursor = follow) {
                        log(&format!("保存跟随模式失败：{e}"));
                    }
                    if !follow {
                        state.cursor_overlay.sync(mtm, false, false, cursor, 1.0);
                        if let Err(e) = desktop::fit(mtm, &mut state.scene, &mut state.store) {
                            log(&format!("桌宠位置校正失败：{e}"));
                        }
                    } else {
                        state.overlay.set_interactive(false);
                        state.pet_menu = None;
                    }
                    state.studio.sync(state.store.settings());
                }
                menu::FEED if state.store.settings().enabled => {
                    if let Err(e) = desktop::feed(mtm, &mut state.scene, cursor) {
                        log(&format!("暂时无法喂食：{e}"));
                    }
                }
                menu::BALL if state.ball.yarn.is_present() => state.ball.hide(),
                menu::BALL if state.store.settings().enabled => {
                    let start = if from_pet { state.scene.cat.pos } else { cursor };
                    let seed = state.seed ^ state.scene.cat.state.time.to_bits() as u64;
                    state.ball.toss(start, seed);
                }
                menu::RANDOM => {
                    let choice = Some(state.seed ^ state.scene.cat.state.time.to_bits() as u64);
                    if let Err(e) = state.store.update(|s| state.scene.dress(s, choice)) {
                        log(&format!("保存随机换装失败：{e}"));
                    }
                    state.studio.sync(state.store.settings());
                }
                menu::UPDATE => install_update = true,
                menu::CONTENT => content_click = true,
                menu::EXIT => {
                    self.ivars().exit_reason.set(Some(Exit::Quit));
                    state.stop(mtm, Exit::Quit);
                    return None;
                }
                _ => {}
            }
        }

        if content_click {
            if matches!(state.updates.content_status(), crate::update::ContentStatus::Updated(_)) {
                state.updates.show_card = false;
                state.studio.open(mtm, state.store.settings(), cursor);
                let mut jump_edits = Vec::new();
                state.studio.jump(
                    match state.updates.offer.as_ref().map(|o| o.first_kind.as_str()) {
                        Some("outfit" | "set") => crate::studio::PAGE_WARDROBE,
                        Some("move" | "toy") => crate::studio::PAGE_ACTIONS,
                        Some("track" | "sound") => crate::studio::PAGE_SETTINGS,
                        _ => crate::studio::PAGE_CHARACTERS,
                    },
                    &mut jump_edits,
                );
            } else {
                state.updates.content_action();
            }
        }

        let mut pending_modal: Option<PendingModal> = None;

        if check_update || install_update {
            let info = state.updates.info();
            match state.updates.status() {
                Status::Ready(_) if install_update => {
                    if ready_to_restart(&state.store) {
                        self.ivars().exit_reason.set(Some(Exit::Update));
                        state.stop(mtm, Exit::Update);
                        return None;
                    }
                    pending_modal = Some(PendingModal::Info(
                        "设置暂时无法保存，请检查磁盘空间和写入权限后再重启更新。",
                    ));
                }
                Status::Manual(_) => update::open_page(),
                _ if check_update && info.button().1 => state.updates.check(),
                _ => {}
            }
        }

        // 若上次发生了回滚或手动提示，在无更新卡片且非全屏时输出日志/必要提示
        if let Some(note) = state.pending_notice.take() {
            log(&format!("更新提示：{note}"));
        }

        // 4. 同步菜单栏状态与键盘区域监听
        let s_now = state.store.settings();
        state.tray.sync(
            menu::Menu {
                pet: false,
                enabled: s_now.enabled,
                follow: s_now.follow_cursor,
                ball: state.ball.yarn.is_present(),
                feeding: state.scene.cat.food().is_some(),
                dress: !matches!(state.scene.character.look, cat_core::Look::Picture(_)),
                ready: matches!(state.updates.status(), Status::Ready(_)),
            },
            state.updates.content_status().action(),
        );

        if state.keyboard.sync(s_now.enabled && s_now.keyboard_interact, keyboard_toggled_on) && pending_modal.is_none() {
            pending_modal = Some(PendingModal::InputMonitoring);
        }
        let (typed, key_zone) = state.keyboard.sample();

        let now = Instant::now();
        let dt = (now - state.before).as_secs_f64().clamp(0.0005, 0.05);
        state.before = now;

        if !state.store.settings().enabled {
            let _ = state.monitors.take();
            state.prev_pressed = NSEvent::pressedMouseButtons();
            state.overlay.set_visible(false);
            state.cursor_overlay.sync(mtm, false, false, cursor, 1.0);
            return pending_modal;
        }

        // 熟睡静止且无毛线球滚动时降频至 30fps，降低待机能耗。
        if state.scene.cat.state.act == cat_core::Act::Sleep
            && state.scene.cat.state.t > 45.0
            && !state.ball.yarn.is_moving()
            && state.pet_menu.is_none()
        {
            state.sleep_skip = !state.sleep_skip;
            if state.sleep_skip {
                return pending_modal;
            }
        } else {
            state.sleep_skip = false;
        }

        if jump {
            if let Err(e) = desktop::restore(mtm, &mut state.scene, &mut state.store, cursor) {
                log(&format!("恢复角色位置失败：{e}"));
            }
        } else if display_changed && !state.scene.cat.grabbed() {
            if let Err(e) = desktop::fit(mtm, &mut state.scene, &mut state.store) {
                log(&format!("显示器变更后位置校正失败：{e}"));
            }
        }

        // 5. 处理鼠标输入、自绘宠物右键菜单与可选光标隐藏
        let pressed = NSEvent::pressedMouseButtons();
        let (mut clicks, mut scroll, pet_right_click) = state.monitors.take();
        for (bit, slot_count) in clicks.iter_mut().enumerate() {
            let mask = 1usize << bit;
            if *slot_count == 0 && (pressed & mask) != 0 && (state.prev_pressed & mask) == 0 {
                *slot_count = 1;
            }
        }
        state.prev_pressed = pressed;

        if clicks.iter().any(|&c| c > 0) {
            if let Some(pm) = &mut state.pet_menu {
                pm.dismiss_if_outside(cursor);
            }
        }

        if let Some(rc_pt) = pet_right_click {
            let s = state.store.settings();
            if s.enabled && !s.follow_cursor && !state.scene.cat.grabbed() && state.scene.cat.hit_test(rc_pt) {
                state.pet_menu = None;
                let pet_menu_state = menu::Menu {
                    pet: true,
                    enabled: s.enabled,
                    follow: s.follow_cursor,
                    ball: state.ball.yarn.is_present(),
                    feeding: state.scene.cat.food().is_some(),
                    dress: !matches!(state.scene.character.look, cat_core::Look::Picture(_)),
                    ready: matches!(state.updates.status(), Status::Ready(_)),
                };
                match pet_menu::Session::open(mtm, rc_pt, state.scene.cat.pos, state.scene.cat.scale(), pet_menu_state) {
                    Ok(session) => state.pet_menu = Some(session),
                    Err(e) => log(&format!("打开自绘宠物菜单失败：{e}")),
                }
            }
        }

        let menu_open = state.tray.is_menu_open() || state.pet_menu.is_some();
        state.suppress |= menu_open;
        let mut left = (pressed & (1 << 0)) != 0;
        let mut right = (pressed & (1 << 1)) != 0;
        let mut other = (pressed & (1 << 2)) != 0;
        let mut eff_typed = typed;
        let mut eff_zone = key_zone;
        if state.suppress {
            state.suppress = menu_open || left || right || other;
            left = false;
            right = false;
            other = false;
            clicks = [0; 3];
            scroll = 0.0;
            eff_typed = false;
            eff_zone = None;
        }

        let follow = state.store.settings().follow_cursor;
        let hide_cursor = follow && state.store.settings().hide_pointer && !menu_open;
        let cursor_backing = desktop::scale_at(mtm, cursor);
        state.cursor_overlay.sync(mtm, hide_cursor, state.store.settings().show_dot, cursor, cursor_backing);

        // 6. 推进毛线球、角色状态机、喂食小鱼干与脚印
        let pet_win = state.overlay.window_number();
        if let Err(e) = state.ball.step(mtm, cursor, left, clicks[0] > 0, dt, pet_win) {
            state.ball.hide();
            log(&format!("已收起毛线球：{e}"));
        }
        let ball_area = state
            .ball
            .yarn
            .is_present()
            .then(|| {
                let ball_pt = state.ball.position_cocoa();
                let target_pt = if follow { cursor } else { state.scene.cat.pos };
                desktop::same_screen(mtm, &[ball_pt, state.scene.cat.pos, target_pt]).then_some(state.ball.area)
            })
            .flatten();
        state.scene.see_ball(&state.ball.yarn, ball_area);

        let mouse = MouseSample {
            p: cursor,
            typed: eff_typed,
            key_zone: eff_zone,
            left,
            right,
            other,
            left_clicks: clicks[0],
            right_clicks: clicks[1],
            other_clicks: clicks[2],
            scroll,
            ..Default::default()
        };

        let previous_home = state.scene.cat.home();
        if let Some(sound) = state.scene.step(dt, &mouse, state.options) {
            let s = state.store.settings();
            let bank = state.catalog.as_deref().map_or_else(|| cat_audio::SoundBank::builtin(), |c| &c.sounds);
            if let Some(audio) = state.audio.as_ref().filter(|_| crate::scene::audible(s, bank, &sound)) {
                audio.play(&sound, s.sound_volume as f32);
            }
        }
        if let Some((vx, vy)) = state.scene.ball_hit() {
            state.ball.yarn.hit(vx, vy);
        }
        if state.scene.cat.home() != previous_home {
            if let Err(e) = desktop::fit(mtm, &mut state.scene, &mut state.store) {
                log(&format!("拖动落点保存失败：{e}"));
            }
        }

        let accepts = !follow && (state.scene.cat.grabbed() || state.scene.cat.hit_test(cursor));
        state.overlay.set_interactive(accepts);
        state.overlay.set_alpha(state.scene.alpha);

        // 严格层级：宠物 > 毛线球 > 小鱼干 > 脚印
        let fish_anchor = state.ball.window_number().unwrap_or(pet_win);
        if let Err(e) = state.fish.show(mtm, &state.scene, fish_anchor) {
            state.fish.hide();
            log(&format!("暂时无法显示食物：{e}"));
        }
        let trail_anchor = state.fish.window_number().or_else(|| state.ball.window_number()).unwrap_or(pet_win);
        let footprints = state
            .catalog
            .as_deref()
            .map_or_else(|| cat_core::FootprintLibrary::builtin(), |c| &c.footprints);
        state.trail.update(mtm, trail_anchor, &state.scene, state.store.settings(), footprints, now, jump || display_changed);

        // 7. Metal 提交宠物帧
        let backing = desktop::scale_at(mtm, state.scene.cat.pos);
        let max_cat_scale = (cat_settings::MAX_SIZE / 100.0).max(state.scene.cat.scale());
        let layout = desktop::layout(max_cat_scale, backing);
        let render_scale_px = state.scene.cat.scale() * backing;

        let shown = match &mut state.presenter {
            Some(presenter) => presenter.show(&state.overlay, state.scene.cat.pos, layout, &state.scene, render_scale_px),
            None if state.backoff.ready(now) => Presenter::new(&state.overlay, layout)
                .and_then(|mut p| {
                    p.show(&state.overlay, state.scene.cat.pos, layout, &state.scene, render_scale_px)?;
                    Ok(p)
                })
                .map(|p| {
                    log(&format!("已重新准备 Metal 显示：{}", p.gpu_name()));
                    state.presenter = Some(p);
                    state.backoff.recovered(Instant::now());
                }),
            None => Ok(()),
        };
        if let Err(e) = shown {
            state.presenter = None;
            let Some(wait) = state.backoff.fail(Instant::now()) else {
                *self.ivars().exit_error.borrow_mut() = Some(format!("Metal 显示失败，程序已停止：{e}"));
                self.ivars().exit_reason.set(Some(Exit::Quit));
                state.stop(mtm, Exit::Quit);
                return None;
            };
            log(&format!("Metal 显示失败（第 {} 次，{} 毫秒后重试）：{e}", state.backoff.failures, wait.as_millis()));
        }

        state.overlay.set_visible(true);
        if !menu_open && state.raised.elapsed() > Duration::from_millis(250) {
            state.overlay.raise();
            state.raised = now;
        }
        pending_modal
    }
}

pub fn run(command: Command) -> Result<()> {
    let _ = exe();
    let dir = app_support_dir()?;
    match command {
        Command::Quit => SingleInstance::quit_running(&dir),
        Command::Restore => {
            pointer::restore();
            SingleInstance::quit_running(&dir)
        }
        Command::Open => {
            if SingleInstance::try_acquire(&dir)?.is_none() {
                if SingleInstance::wake_running_studio(&dir) {
                    log("DeskPaw 已在运行，已唤醒设置窗口");
                } else {
                    log("DeskPaw 已在运行，跳过重复启动");
                }
                return Ok(());
            }
            update::launch(Options::default(), update::Entry::Manual)
        }
        Command::Background(options) if options == Options::default() => {
            if SingleInstance::try_acquire(&dir)?.is_none() {
                return Ok(());
            }
            update::launch(options, update::Entry::Background)
        }
        Command::Background(options) => {
            SingleInstance::quit_running(&dir)?;
            update::launch(options, update::Entry::Background)
        }
        Command::Run(options) => {
            SingleInstance::quit_running(&dir)?;
            update::launch(options, update::Entry::Manual)
        }
        Command::Updated(options) => {
            SingleInstance::quit_running(&dir)?;
            update::launch(options, update::Entry::Updated)
        }
        Command::RolledBack(options, version) => {
            SingleInstance::quit_running(&dir)?;
            update::launch(options, update::Entry::RolledBack(version))
        }
        Command::Measure(..) | Command::LaunchGuard(_) | Command::Guard(_) => {
            Err("macOS 版暂不使用该 Windows 专用命令行模式".into())
        }
    }
}

fn install_main_menu(mtm: MainThreadMarker, app: &NSApplication, controller: &DeskPawController) {
    let main_menu = NSMenu::new(mtm);
    let app_item = NSMenuItem::new(mtm);
    main_menu.addItem(&app_item);

    let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("DeskPaw"));
    let settings_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            ns_string!("设置…"),
            Some(sel!(onOpenSettings:)),
            ns_string!(","),
        )
    };
    unsafe { settings_item.setTarget(Some(controller)) };
    app_menu.addItem(&settings_item);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));

    let quit_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            ns_string!("退出 DeskPaw"),
            Some(sel!(terminate:)),
            ns_string!("q"),
        )
    };
    app_menu.addItem(&quit_item);
    app_item.setSubmenu(Some(&app_menu));
    app.setMainMenu(Some(&main_menu));
}

pub(super) fn start_loop(mut options: Options, entry: &update::Entry) -> Result<Exit> {
    let mtm = MainThreadMarker::new().ok_or("DeskPaw 必须在 macOS 主线程运行")?;
    let app = NSApplication::sharedApplication(mtm);
    // 在程序坞显示图标（同时保留顶部菜单栏图标）；宠物悬浮窗均为 NonactivatingPanel 且不抢焦点。
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    // 手动从磁盘映像、下载目录或系统临时隔离位置直接打开时，在获取单实例锁前提示移到「应用程序」。
    if *entry == update::Entry::Manual && install::check_before_launch(mtm) == install::LaunchDecision::Exit {
        return Ok(Exit::Quit);
    }

    let dir = app_support_dir()?;
    let _lock = SingleInstance::try_acquire(&dir)?
        .ok_or("另一个 DeskPaw 实例正在启动，请稍后重试")?;
    let _restore_cursor = pointer::RestoreOnDrop;

    SIGNAL_QUIT.store(false, Ordering::SeqCst);
    SIGNAL_OPEN_STUDIO.store(false, Ordering::SeqCst);
    install_signal_handlers();

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        pointer::restore();
        let place = info.location().map_or(String::new(), |l| {
            format!("（{}:{}）", l.file().rsplit(['/', '\\']).next().unwrap_or_default(), l.line())
        });
        log(&format!("程序内部错误{place}：{}", info.payload_as_str().unwrap_or("原因未知")));
        default_hook(info);
    }));

    let mut store = Store::open(&dir)?;
    if options.follow == 24.0 {
        options.follow = store.settings().follow_speed;
    }
    if options.follow_dragging == 40.0 {
        options.follow_dragging = store.settings().drag_speed();
    }

    let builtins = cat_core::builtins();
    let mut catalog: Option<Arc<Catalog>> = None;
    let selected = builtins.iter().find(|c| c.id == store.settings().selected).unwrap_or(&builtins[0]);
    let seed = u64::from(std::process::id());
    let mut scene = Scene::new(selected, seed, store.settings());

    let mut updates = update::watch(store.settings().auto_update, &dir);
    updates.auto_content(store.settings().auto_content);
    let audio = cat_audio::Audio::new().map_err(|e| log(&e.to_string())).ok();

    // 存档用到内容包扩展资源时，首帧前短暂等待后台完成本地内容包加载（最多 500ms）。
    if store.settings().enabled && crate::scene::needs_content_pack(store.settings(), &builtins) {
        let deadline = Instant::now() + crate::update::CONTENT_STARTUP_WAIT;
        while !updates.initial_load_done() && Instant::now() < deadline {
            let _ = updates.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(next_catalog) = updates.take_catalog() {
            if let Some(audio) = &audio {
                audio.reload(next_catalog.sounds.clone());
            }
            scene.apply_initial_catalog(next_catalog.clone(), store.settings());
            catalog = Some(next_catalog);
        }
    }

    let raw_cursor = NSEvent::mouseLocation();
    let cursor = p2(raw_cursor.x, raw_cursor.y);
    desktop::restore(mtm, &mut scene, &mut store, cursor)?;

    let backing = desktop::scale_at(mtm, scene.cat.pos);
    let max_cat_scale = (cat_settings::MAX_SIZE / 100.0).max(scene.cat.scale());
    let layout = desktop::layout(max_cat_scale, backing);

    let overlay = Overlay::new(mtm, layout)?;
    let mut presenter = Presenter::new(&overlay, layout)?;
    let gpu_name = presenter.gpu_name().to_owned();
    let render_scale_px = scene.cat.scale() * backing;
    overlay.set_alpha(scene.alpha);
    presenter.show(&overlay, scene.cat.pos, layout, &scene, render_scale_px)?;
    overlay.set_visible(store.settings().enabled);

    let tray = Tray::new(mtm)?;
    let keys = hotkeys::Registry::new(store.settings().hotkeys);
    let mut studio = studio::Host::default();
    studio.busy = keys.busy;
    if let Some(loaded) = &catalog {
        studio.catalog(loaded.clone());
    }

    // 首帧就绪后后台核对 LaunchAgent 路径（若用户移动了 .app），不阻塞启动。
    if let Ok(path) = exe() {
        autostart::sync_moved_exe_async(path);
    }

    if *entry == update::Entry::Manual && store.settings().open_settings_on_start {
        studio.open(mtm, store.settings(), cursor);
    }

    let pending_notice = match entry {
        update::Entry::RolledBack(version) => {
            let msg = format!("新版本 {version} 启动失败，已换回 {}", crate::update::VERSION);
            show_info_alert(mtm, &msg);
            Some(msg)
        }
        _ => None,
    };

    let monitors = InputMonitors::new(overlay.window_number());
    log(&format!(
        "macOS 完整版已启动：{}，backing={backing:.1}x，跟随 {}/{}",
        gpu_name, options.follow, options.follow_dragging
    ));

    let state = RuntimeState {
        options,
        seed,
        store,
        builtins,
        catalog,
        scene,
        audio,
        presenter: Some(presenter),
        overlay,
        fish: props::Fish::new(),
        ball: props::Ball::new(mtm),
        trail: trail::Trail::default(),
        pet_menu: None,
        studio,
        keys,
        keyboard: keyboard::KeyboardMonitor::default(),
        cursor_overlay: pointer::CursorOverlay::new(),
        updates,
        notice_card: None,
        unconfirmed: (*entry == update::Entry::Updated).then(Instant::now),
        pending_notice,
        tray,
        monitors,
        backoff: Backoff::default(),
        before: Instant::now(),
        raised: Instant::now(),
        prev_pressed: NSEvent::pressedMouseButtons(),
        suppress: false,
        sleep_skip: false,
        exit: Exit::Quit,
        timer: None,
    };

    let controller = DeskPawController::new(mtm, state);
    install_main_menu(mtm, &app, &controller);
    app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));

    let timer = unsafe {
        NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
            TICK_INTERVAL,
            &controller,
            sel!(onTick:),
            None,
            true,
        )
    };
    unsafe {
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
    }
    if let Some(st) = controller.ivars().state.borrow_mut().as_mut() {
        st.timer = Some(timer);
    }

    app.run();

    app.setDelegate(None);
    let mut exit_reason = controller.ivars().exit_reason.get().unwrap_or(Exit::Quit);
    if let Some(mut st) = controller.ivars().state.borrow_mut().take() {
        exit_reason = st.exit;
        if let Some(timer) = st.timer.take() {
            timer.invalidate();
        }
        st.studio.close();
        st.pet_menu = None;
        st.notice_card = None;
        let _ = st.store.flush();
    }
    pointer::restore();
    if let Some(err) = controller.ivars().exit_error.borrow_mut().take() {
        return Err(err.into());
    }
    Ok(exit_reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_lock_prevents_second_acquire_until_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let first = SingleInstance::try_acquire(dir.path()).unwrap();
        assert!(first.is_some());
        assert!(SingleInstance::try_acquire(dir.path()).unwrap().is_none());
        assert_eq!(SingleInstance::read_pid(dir.path()), Some(std::process::id() as libc::pid_t));
        drop(first);
        assert!(SingleInstance::try_acquire(dir.path()).unwrap().is_some());
    }
}
