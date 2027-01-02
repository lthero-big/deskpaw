//! 透明、置顶、点击穿透、不抢焦点、不进任务栏的窗口；同时负责接收鼠标输入和快捷键。
use super::Result;
use crate::options::Display;
use std::cell::Cell;
use std::ffi::c_void;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK,
    RIDEV_REMOVE, RID_INPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};
use windows::Win32::UI::Shell::NIN_BALLOONUSERCLICK;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("DeskPawOverlay");

/// 窗口过程收到、等待主循环处理的消息。
#[derive(Clone, Copy, Default)]
pub struct Inbox {
    pub notice: Option<(i32, i32)>,
    /// 物理按键新按下的次数：左、右、中。
    pub mouse_event: bool,
    pub zone: Option<cat_core::KeyZone>,
    pub clicks: [u32; 3],
    pub scroll: f64,
    pub hotkey: i32,
    pub display_changed: bool,
    pub settings_changed: bool,
    pub quit: bool,
    pub menu: bool,
    pub studio: bool,
    /// 点了托盘弹出的提示。
    pub balloon: bool,
    pub restart: bool,
}

thread_local! {
    static RAW_KEYS: Cell<bool> = const { Cell::new(false) };
    pub static RESTART: Cell<u32> = const { Cell::new(0) };
    /// 再次打开程序时发来的消息，见 [`open_message`]。为 0 时不接受。
    pub static OPEN: Cell<u32> = const { Cell::new(0) };
    static NOTICE: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    pub static INBOX: Cell<Inbox> = Cell::new(Inbox::default());
}

/// 收到 [`open_message`] 后的答复。不认识这条消息的程序会答 0。
pub const OPENED: isize = 0x4450;

/// 请正在运行的程序打开设置窗口。编号随版本和构建变化，其他版本不认识，也就不会答应。
pub fn open_message() -> u32 {
    let build = option_env!("GITHUB_SHA").unwrap_or_default();
    unsafe { RegisterWindowMessageW(&HSTRING::from(format!("DeskPaw.Open.{}.{build}", crate::update::VERSION))) }
}

fn note(change: impl FnOnce(&mut Inbox)) {
    let mut inbox = INBOX.get();
    change(&mut inbox);
    INBOX.set(inbox);
}

pub struct Overlay {
    pub hwnd: HWND,
}

impl Overlay {
    /// 创建窗口，但不显示。
    pub fn new(display: Display, (width, height): (u32, u32)) -> Result<Self> {
        Self::create(display, width, height, CLASS, false)
    }
    pub fn notice(temporary: bool) -> Result<Self> {
        let class = if temporary { w!("DeskPawUnpack") } else { w!("DeskPawNotice") };
        Self::create(Display::Layered, 1, 1, class, true).inspect(|w| NOTICE.set(w.hwnd))
    }
    pub fn stamp() -> Result<Self> {
        Self::create(Display::Layered, 1, 1, w!("DeskPawTrack"), false)
    }
    pub fn below(&self, pet: &Self) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(pet.hwnd),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?
        };
        Ok(())
    }
    pub fn ball() -> Result<Self> {
        Self::create(Display::Layered, 64, 64, w!("DeskPawYarn"), true)
    }
    pub fn food() -> Result<Self> {
        Self::create(Display::Layered, 64, 64, w!("DeskPawFood"), false)
    }

    pub fn interactive(&self, on: bool) -> Result<()> {
        unsafe {
            let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT.0 as i32;
            let next = if on { style & !flag } else { style | flag };
            if next != style && SetWindowLongW(self.hwnd, GWL_EXSTYLE, next) == 0 {
                return Err(windows::core::Error::from_thread().into());
            }
        }
        Ok(())
    }

    fn create(display: Display, width: u32, height: u32, name: PCWSTR, interactive: bool) -> Result<Self> {
        let mut style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if !interactive {
            style |= WS_EX_TRANSPARENT;
        }
        if display == Display::Wgpu {
            // 画面由 DirectComposition 提供，不要系统再准备一张不透明的底图。
            style |= WS_EX_NOREDIRECTIONBITMAP;
        }
        unsafe {
            let instance = GetModuleHandleW(None)?.into();

            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: instance,
                lpszClassName: name,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0
                && windows::Win32::Foundation::GetLastError() != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS
            {
                return Err(windows::core::Error::from_thread().into());
            }
            let hwnd = CreateWindowExW(
                style,
                name,
                &HSTRING::from(crate::studio::NAME),
                WS_POPUP,
                0,
                0,
                width as i32,
                height as i32,
                None,
                None,
                Some(instance),
                None,
            )?;
            let overlay = Self { hwnd };
            if display == Display::Wgpu {
                // 分层窗口在设置透明度之前不会显示。贴图方式由 UpdateLayeredWindow 设置，两者不能混用。
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            }
            Ok(overlay)
        }
    }

    pub fn show(&self, on: bool) {
        let _ = unsafe { ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }

    pub fn raise(&self) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
    }

    pub fn place(&self, at: POINT, (width, height): (u32, u32)) -> Result<()> {
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOREDRAW;
        Ok(unsafe { SetWindowPos(self.hwnd, None, at.x, at.y, width as i32, height as i32, flags) }?)
    }

    /// 在后台接收鼠标输入。键盘另由互动开关控制。
    pub fn listen(&self, enabled: bool) -> Result<()> {
        let mouse = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: if enabled { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if enabled { self.hwnd } else { HWND::default() },
        };
        Ok(unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) }?)
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if NOTICE.get() == self.hwnd {
            NOTICE.set(HWND::default());
        }
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        super::tray::CALLBACK if lparam.0 as u32 == WM_LBUTTONDBLCLK => note(|i| i.studio = true),
        super::tray::CALLBACK if lparam.0 as u32 == WM_RBUTTONUP => note(|i| i.menu = true),
        super::tray::CALLBACK if lparam.0 as u32 == NIN_BALLOONUSERCLICK => note(|i| i.balloon = true),
        m if m >= 0xc000 && m == RESTART.get() => note(|i| i.restart = true),
        m if m >= 0xc000 && m == OPEN.get() => {
            note(|i| i.studio = true);
            return LRESULT(OPENED);
        }
        WM_LBUTTONUP if NOTICE.get() == hwnd => {
            note(|i| i.notice = Some(((lparam.0 as i16) as i32, ((lparam.0 >> 16) as i16) as i32)))
        }
        WM_INPUT => read_input(lparam),
        WM_HOTKEY => {
            if !super::studio::forward_key(lparam) {
                note(|i| i.hotkey = wparam.0 as i32)
            }
        }
        WM_DISPLAYCHANGE => note(|i| i.display_changed = true),
        WM_SETTINGCHANGE | WM_THEMECHANGED => note(|i| i.settings_changed = true),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST if unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT.0 != 0 => {
            return LRESULT(HTTRANSPARENT as isize)
        }
        // 大小由主循环按猫所在的屏幕计算，不用系统建议的大小。
        WM_DPICHANGED => {
            note(|i| i.display_changed = true);
            return LRESULT(0);
        }
        WM_CLOSE if NOTICE.get() == hwnd => {
            note(|i| i.notice = Some((-1, -1)));
            return LRESULT(0);
        }
        WM_CLOSE => {
            note(|i| i.quit = true);
            return LRESULT(0);
        }
        // 注销或关机：这条消息返回后进程随时会被结束，所以立即恢复。
        WM_ENDSESSION if wparam.0 != 0 => {
            super::pointer::restore();
            note(|i| i.quit = true);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn read_input(lparam: LPARAM) {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let read = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as *mut c_void),
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || read < size_of::<RAWINPUTHEADER>() as u32 {
        return;
    }
    if raw.header.dwType == RIM_TYPEKEYBOARD.0 && RAW_KEYS.get() {
        let key = unsafe { raw.data.keyboard };
        let flags = u32::from(key.Flags);
        if flags & RI_KEY_BREAK == 0 {
            if let Some(zone) =
                super::super::zones::physical(key.MakeCode, flags & RI_KEY_E0 != 0, flags & RI_KEY_E1 != 0)
            {
                note(|i| i.zone = Some(zone));
            }
        }
        return;
    }
    if raw.header.dwType != RIM_TYPEMOUSE.0 {
        return;
    }
    let buttons = unsafe { raw.data.mouse.Anonymous.Anonymous };
    let has = |flag: u32| u32::from(buttons.usButtonFlags) & flag != 0;
    note(|i| {
        i.mouse_event = true;
        for (count, flag) in i.clicks.iter_mut().zip([
            RI_MOUSE_LEFT_BUTTON_DOWN,
            RI_MOUSE_RIGHT_BUTTON_DOWN,
            RI_MOUSE_MIDDLE_BUTTON_DOWN,
        ]) {
            *count += u32::from(has(flag));
        }
        if has(RI_MOUSE_WHEEL) {
            i.scroll += f64::from(buttons.usButtonData as i16) / f64::from(WHEEL_DELTA);
        }
    });
}

#[derive(Default)]
pub(super) struct Keyboard {
    mode: Mode,
}

#[derive(Default)]
enum Mode {
    #[default]
    Off,
    Raw,
    Fallback(Option<u32>),
}

pub fn input_time() -> Option<u32> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, ..Default::default() };
    unsafe { GetLastInputInfo(&mut info) }.as_bool().then_some(info.dwTime)
}

impl Keyboard {
    pub fn sample(&mut self, news: &Inbox) -> (bool, Option<cat_core::KeyZone>) {
        match &mut self.mode {
            Mode::Off => (false, None),
            Mode::Raw => (news.zone.is_some(), news.zone),
            Mode::Fallback(last) => {
                let typed = input_time().is_some_and(|time| last.replace(time).is_some_and(|prev| prev != time))
                    && !news.mouse_event
                    && !INBOX.get().mouse_event;
                (typed, None)
            }
        }
    }

    pub fn sync(&mut self, hwnd: HWND, enabled: bool) -> Result<()> {
        let active = !matches!(self.mode, Mode::Off);
        if enabled == active {
            return Ok(());
        }
        if enabled || matches!(self.mode, Mode::Raw) {
            let device = RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 6,
                dwFlags: if enabled { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
                hwndTarget: if enabled { hwnd } else { HWND::default() },
            };
            let result = unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) };
            if enabled && result.is_err() {
                super::log("键盘互动注册失败，改用最后输入时间");
                self.mode = Mode::Fallback(None);
                return Ok(());
            }
            result?;
        }
        RAW_KEYS.set(enabled);
        note(|i| i.zone = None);
        self.mode = if enabled { Mode::Raw } else { Mode::Off };
        Ok(())
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        let _ = self.sync(HWND::default(), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::{GetRegisteredRawInputDevices, KeyboardAndMouse::*};

    fn registered(usage: u16) -> bool {
        let mut devices = [RAWINPUTDEVICE::default(); 16];
        let mut n = devices.len() as u32;
        let count = unsafe {
            GetRegisteredRawInputDevices(Some(devices.as_mut_ptr()), &mut n, size_of::<RAWINPUTDEVICE>() as u32)
        };
        assert_ne!(count, u32::MAX);
        devices[..count as usize].iter().any(|d| d.usUsagePage == 1 && d.usUsage == usage)
    }

    #[test]
    fn keyboard_lifetime_and_desktop_input() {
        let overlay = Overlay::new(Display::Layered, (64, 64)).unwrap();
        for listen in [true, false, true] {
            overlay.listen(listen).unwrap();
            assert_eq!(registered(2), listen);
            assert!(!registered(6));
        }
        let mut keyboard = Keyboard::default();
        for enabled in [false, true, false, true] {
            keyboard.sync(overlay.hwnd, enabled).unwrap();
            assert_eq!(registered(6), enabled);
            // 仅在 CI 专用桌面发送模拟输入，避免影响本地前台程序。
            if std::env::var_os("GITHUB_ACTIONS").is_none() {
                continue;
            }
            for (scan, zone) in [(0x10, 0), (0x26, 10), (0x39, 13)] {
                let key = |flags| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT { wScan: scan, dwFlags: KEYEVENTF_SCANCODE | flags, ..Default::default() },
                    },
                };
                let pair = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
                assert_eq!(unsafe { SendInput(&pair, size_of::<INPUT>() as i32) }, 2);
                for _ in 0..50 {
                    let mut msg = MSG::default();
                    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                        unsafe {
                            DispatchMessageW(&msg);
                        }
                    }
                    if INBOX.get().zone.is_some() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let news = INBOX.take();
                let (typed, actual) = keyboard.sample(&news);
                assert_eq!(typed, enabled);
                assert_eq!(actual, news.zone);
                assert_eq!(actual, enabled.then_some(cat_core::KeyZone::ALL[zone]));
                let all = cat_core::builtins();
                let mut settings = cat_settings::Settings::default();
                settings.keyboard_interact = enabled;
                let mut scene = crate::scene::Scene::new(&all[0], 1, &settings);
                let p = cat_core::math::p2(500., 500.);
                scene.cat.jump(p);
                // 等初始跟随停稳，移动时打字按规则会让位。
                for frame in 0..101 {
                    let key_zone = actual.filter(|_| frame == 90 || frame == 98);
                    scene.step(
                        1. / 60.,
                        &cat_core::MouseSample { p, typed: key_zone.is_some(), key_zone, ..Default::default() },
                        crate::options::Options { display: Display::Layered, follow: 24., follow_dragging: 40. },
                    );
                }
                if let Some(zone) = actual {
                    let kb = scene.keyboard().unwrap();
                    let i = usize::from(!zone.left());
                    assert_eq!(kb.zones[i], zone);
                    assert!([kb.left_press, kb.right_press][i] > 0.9);
                } else {
                    assert!(scene.keyboard().is_none());
                }
            }
        }
        drop(keyboard);
        assert!(!registered(6));
    }
}
