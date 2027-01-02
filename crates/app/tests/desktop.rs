//! 在真实的 Windows 桌面上运行 exe，检查窗口和系统箭头。
//!
//! 会移动鼠标、点击并替换系统箭头，所以默认跳过；CI 用 `--ignored` 运行。
//! 设置 `DESKPAW_SHOTS` 时另存截图。
#![cfg(windows)]

/// 只监听本机的更新服务器。
#[path = "../../update/src/bin/update-test-server/server.rs"]
mod server;

use cat_update::{Check, Config, Updater, Version, WinHttp};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex, MutexGuard, OnceLock,
};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, HWND, LPARAM,
    LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const EXE: &str = env!("CARGO_BIN_EXE_deskpaw");

thread_local!(static RIGHTS: Cell<u32> = const { Cell::new(0) });
thread_local!(static CLICKS: Cell<u32> = const { Cell::new(0) });

/// 垫在猫下面的白色窗口，用来检查透明和点击穿透。
struct Backdrop(HWND);

impl Backdrop {
    fn new() -> Self {
        extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if m == WM_RBUTTONUP {
                RIGHTS.set(RIGHTS.get() + 1);
            }
            if m == WM_LBUTTONDOWN {
                CLICKS.set(CLICKS.get() + 1);
            }
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe {
            let instance = GetModuleHandleW(None).unwrap().into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: instance,
                hbrBackground: CreateSolidBrush(COLORREF(0xFFFFFF)),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                lpszClassName: w!("DeskPawTestBackdrop"),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
            let size = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let hwnd = CreateWindowExW(
                style,
                class.lpszClassName,
                w!("test"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                size.0,
                size.1 - 1, // 默认留一行像素，只有全屏测试才铺满屏幕。
                None,
                None,
                Some(instance),
                None,
            )
            .unwrap();
            Self(hwnd)
        }
    }
}

/// 等待，同时处理测试窗口自己的消息。
fn pump(time: Duration) {
    let until = Instant::now() + time;
    while Instant::now() < until {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&msg) };
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for(what: &str, seconds: u64, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(seconds);
    while !ready() {
        assert!(Instant::now() < until, "等待超时：{what}");
        pump(Duration::from_millis(50));
    }
}

/// 把屏幕上的一块或一个图标读成 BGRA 像素。
fn pixels(width: i32, height: i32, draw: impl FnOnce(HDC)) -> Vec<[u8; 4]> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let previous = SelectObject(dc, bitmap.into());
        draw(dc);
        let _ = GdiFlush();
        let out = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (width * height) as usize).to_vec();
        SelectObject(dc, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        out
    }
}

/// 系统箭头现在的样子。
fn arrow() -> Vec<[u8; 4]> {
    pixels(64, 64, |dc| unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap();
        DrawIconEx(dc, 0, 0, cursor.into(), 64, 64, 0, None, DI_NORMAL).unwrap();
    })
}

fn overlay() -> Option<HWND> {
    unsafe { FindWindowW(w!("DeskPawOverlay"), None) }.ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool())
}

fn rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.unwrap();
    r
}

struct Shot {
    width: usize,
    height: usize,
    data: Vec<[u8; 4]>,
}

impl Shot {
    fn take(hwnd: HWND, name: &str) -> Self {
        let r = rect(hwnd);
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        let data = pixels(width, height, |dc| unsafe {
            let screen = GetDC(None);
            BitBlt(dc, 0, 0, width, height, Some(screen), r.left, r.top, SRCCOPY | CAPTUREBLT).unwrap();
            ReleaseDC(None, screen);
        });
        let mut shot = Self { width: width as usize, height: height as usize, data };
        // 小猫的窗口比小猫大，可能有一截在屏幕外面。那里截到的是黑色，不能当成小猫
        let screen = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        for (i, p) in (0..).zip(&mut shot.data) {
            let (x, y) = (r.left + i % width, r.top + i / width);
            if x < 0 || y < 0 || x >= screen.0 || y >= screen.1 {
                *p = [255; 4];
            }
        }
        shot.save(name);
        shot
    }
    fn save(&self, name: &str) {
        if let Some(dir) = std::env::var_os("DESKPAW_SHOTS") {
            let mut file = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
            self.data.iter().for_each(|p| file.extend([p[2], p[1], p[0]]));
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), file).unwrap();
        }
    }
    fn count(&self, test: impl Fn(&[u8; 4]) -> bool) -> usize {
        self.data.iter().filter(|p| test(p)).count()
    }
    fn dark(&self) -> usize {
        self.count(|p| p[0] < 60 && p[1] < 60 && p[2] < 60)
    }
    /// 白底上有一只默认大小的黑猫，且四角透明、没有黑框。窗口可能比小猫大很多，所以不按面积的比例算。
    fn assert_cat(&self, when: &str) {
        let dark = self.dark();
        let white = self.count(|p| p[0] > 250 && p[1] > 250 && p[2] > 250);
        let area = self.data.len();
        assert!(dark > 500, "{when}：看不到猫，深色像素 {dark}/{area}");
        assert!(area - white < 13_750, "{when}：背景不透明，白色像素 {white}/{area}");
        let (w, h) = (self.width, self.height);
        for i in [0, w - 1, w * (h - 1), w * h - 1] {
            assert!(self.data[i][..3].iter().all(|c| *c > 250), "{when}：角落不透明 {:?}", self.data[i]);
        }
    }
}

fn key(code: VIRTUAL_KEY, up: bool) -> INPUT {
    let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: code, dwFlags: flags, ..Default::default() } },
    }
}

fn button(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } }
}

fn send(inputs: &[INPUT]) {
    assert_eq!(unsafe { SendInput(inputs, size_of::<INPUT>() as i32) }, inputs.len() as u32, "桌面不接受模拟输入");
}

fn press_hotkey() {
    let keys = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_C];
    let down = keys.iter().map(|k| key(*k, false));
    let up = keys.iter().rev().map(|k| key(*k, true));
    send(&down.chain(up).collect::<Vec<_>>());
}

fn copies() -> usize {
    let out = Command::new("tasklist").args(["/FI", "IMAGENAME eq deskpaw.exe", "/FO", "CSV", "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).matches("deskpaw.exe").count()
}

fn exe_in(local_appdata: &Path, args: &[&str]) -> Child {
    run_file(Path::new(EXE), local_appdata, args)
}

fn run_file(file: &Path, local_appdata: &Path, args: &[&str]) -> Child {
    run_file_env(file, local_appdata, args, &[])
}

fn log_starts() -> &'static Mutex<HashMap<u32, usize>> {
    static STARTS: OnceLock<Mutex<HashMap<u32, usize>>> = OnceLock::new();
    STARTS.get_or_init(Default::default)
}

fn run_file_env(file: &Path, local_appdata: &Path, args: &[&str], envs: &[(&str, &str)]) -> Child {
    // 记录启动前日志文件长度，防止 Windows 复用旧 PID 时把更早进程的日志混入本次检查。
    let offset = std::fs::metadata(std::env::temp_dir().join("deskpaw.log"))
        .map(|m| m.len() as usize)
        .unwrap_or(0);
    let mut cmd = Command::new(file);
    cmd.env("LOCALAPPDATA", local_appdata).args(args).env("DESKPAW_QUIET", "1");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let child = cmd.spawn().unwrap();
    log_starts().lock().unwrap().insert(child.id(), offset);
    child
}

/// 隔离的开机自动启动测试键名，测试结束或失败时自动从 HKCU 清理干净，绝不改动真实的 `DeskPaw`。
struct TestAutostartKey {
    name: String,
}

impl TestAutostartKey {
    const RUN_KEY: &'static str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED_KEY: &'static str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    fn new(tag: &str) -> Self {
        let key = Self { name: format!("DeskPawDesktopTest.{tag}.{}", std::process::id()) };
        key.cleanup();
        key
    }

    fn read_run(&self) -> Option<String> {
        let (kind, bytes) = Self::read_raw(Self::RUN_KEY, &self.name)?;
        if kind != REG_SZ {
            return None;
        }
        let mut wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        while wide.last() == Some(&0) {
            wide.pop();
        }
        Some(String::from_utf16_lossy(&wide))
    }

    fn write_run(&self, command: &str) {
        let mut h = HKEY::default();
        let sub = HSTRING::from(Self::RUN_KEY);
        assert_eq!(
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &sub,
                    Some(0),
                    None,
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut h,
                    None,
                )
            },
            ERROR_SUCCESS
        );
        let val = HSTRING::from(&self.name);
        let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes: Vec<u8> = wide.into_iter().flat_map(u16::to_le_bytes).collect();
        let err = unsafe { RegSetValueExW(h, &val, Some(0), REG_SZ, Some(&bytes)) };
        let _ = unsafe { RegCloseKey(h) };
        assert_eq!(err, ERROR_SUCCESS);
    }

    fn read_approved(&self) -> Option<Vec<u8>> {
        let (kind, bytes) = Self::read_raw(Self::APPROVED_KEY, &self.name)?;
        (kind == REG_BINARY).then_some(bytes)
    }

    fn set_approved_disabled(&self, bytes: &[u8]) {
        let mut h = HKEY::default();
        let sub = HSTRING::from(Self::APPROVED_KEY);
        assert_eq!(
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &sub,
                    Some(0),
                    None,
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut h,
                    None,
                )
            },
            ERROR_SUCCESS
        );
        let val = HSTRING::from(&self.name);
        let err = unsafe { RegSetValueExW(h, &val, Some(0), REG_BINARY, Some(bytes)) };
        let _ = unsafe { RegCloseKey(h) };
        assert_eq!(err, ERROR_SUCCESS);
    }

    /// 统计当前测试前缀下指向指定 exe 路径的 Run 条目数，确认更新/回滚后不会出现两份。
    fn count_run_entries_for(&self, exe: &Path) -> usize {
        let needle = exe.to_string_lossy().to_ascii_lowercase();
        let mut h = HKEY::default();
        let sub = HSTRING::from(Self::RUN_KEY);
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &sub, Some(0), KEY_QUERY_VALUE, &mut h) } != ERROR_SUCCESS {
            return 0;
        }
        let mut count = 0usize;
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let mut kind = 0u32;
            let mut data_buf = [0u8; 2048];
            let mut data_len = data_buf.len() as u32;
            let err = unsafe {
                RegEnumValueW(
                    h,
                    idx,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if err != ERROR_SUCCESS {
                break;
            }
            idx += 1;
            if kind == REG_SZ.0 {
                let mut wide: Vec<u16> =
                    data_buf[..data_len as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                while wide.last() == Some(&0) {
                    wide.pop();
                }
                let text = String::from_utf16_lossy(&wide).to_ascii_lowercase();
                if text.contains(&needle) {
                    count += 1;
                }
            }
        }
        let _ = unsafe { RegCloseKey(h) };
        count
    }

    fn read_raw(subkey: &str, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        let mut h = HKEY::default();
        let sub = HSTRING::from(subkey);
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &sub, Some(0), KEY_QUERY_VALUE, &mut h) } != ERROR_SUCCESS {
            return None;
        }
        let val = HSTRING::from(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let err = unsafe { RegQueryValueExW(h, &val, None, Some(&mut kind), None, Some(&mut size)) };
        if err != ERROR_SUCCESS && err != ERROR_MORE_DATA {
            let _ = unsafe { RegCloseKey(h) };
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let err = unsafe { RegQueryValueExW(h, &val, None, Some(&mut kind), Some(buf.as_mut_ptr()), Some(&mut size)) };
        let _ = unsafe { RegCloseKey(h) };
        if err != ERROR_SUCCESS {
            return None;
        }
        buf.truncate(size as usize);
        Some((kind, buf))
    }

    fn delete(subkey: &str, name: &str) {
        let mut h = HKEY::default();
        let sub = HSTRING::from(subkey);
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &sub, Some(0), KEY_SET_VALUE, &mut h) } == ERROR_SUCCESS {
            let val = HSTRING::from(name);
            let err = unsafe { RegDeleteValueW(h, &val) };
            assert!(
                err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND,
                "清理测试键 {subkey}\\{name} 失败：{err:?}"
            );
            let _ = unsafe { RegCloseKey(h) };
        }
    }

    fn cleanup(&self) {
        Self::delete(Self::RUN_KEY, &self.name);
        Self::delete(Self::APPROVED_KEY, &self.name);
    }
}

impl Drop for TestAutostartKey {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// 拆分注册表里保存的带引号命令行：`"C:\...\deskpaw.exe" --background`。
fn parse_registered_command(cmd: &str) -> (PathBuf, Vec<String>) {
    let trimmed = cmd.trim();
    let after = trimmed.strip_prefix('"').expect("注册表命令应使用双引号包裹路径");
    let end = after.find('"').expect("注册表命令缺少闭合双引号");
    let exe = PathBuf::from(&after[..end]);
    let args = after[end + 1..].split_whitespace().map(str::to_owned).collect();
    (exe, args)
}

fn exe(args: &[&str]) -> Child {
    exe_in(&test_dir(), args)
}

fn launch_in(local_appdata: &Path, display: &str, own: &[[u8; 4]]) -> Child {
    let mut child = exe_in(local_appdata, &["--display", display]);
    wait_for("程序启动", 30, || {
        if let Some(status) = child.try_wait().unwrap() {
            panic!(
                "程序提前退出：{status}，日志：{}",
                std::fs::read_to_string(std::env::temp_dir().join("deskpaw.log")).unwrap_or_default()
            );
        }
        if let Ok(hwnd) = unsafe { FindWindowW(w!("DeskPawOverlay"), None) } {
            assert!(!unsafe { IsHungAppWindow(hwnd) }.as_bool(), "启动时窗口无响应");
        }
        overlay().is_some() && arrow() != own
    });
    child
}

fn launch(display: &str, own: &[[u8; 4]]) -> Child {
    launch_in(&test_dir(), display, own)
}

fn assert_all_gone(own: &[[u8; 4]], how: &str) {
    wait_for(&format!("{how}后恢复箭头"), 5, || arrow() == own);
    wait_for(&format!("{how}后没有残留进程"), 5, || copies() == 0);
}

/// 隔离用户设置，保证测试从默认角色开始。
fn test_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("deskpaw-desktop-{}", std::process::id()))
}

/// 启动 30 秒后会自动检查更新，测试时关掉，避免访问外网。
/// 也不自动打开设置窗口，以免挡住其他检查；这一项由 `opens_settings_on_start` 单独检查。
fn quiet_settings() {
    let mut store = cat_settings::Store::open(test_dir().join("DeskPaw")).unwrap();
    store
        .update(|s| {
            s.auto_update = false;
            s.open_settings_on_start = false;
        })
        .unwrap();
    store.flush().unwrap();
}

/// 测试失败时也要还原桌面。
struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = Command::new("taskkill").args(["/F", "/IM", "deskpaw.exe"]).output();
        let _ = exe(&["--restore"]).wait();
    }
}

fn check(display: &str, own: &[[u8; 4]], backdrop: HWND) {
    let foreground = unsafe { GetForegroundWindow() };
    unsafe { SetCursorPos(200, 200) }.unwrap();
    let launched = Instant::now();
    let mut child = launch(display, own);
    // 保留窗口显示后的原始计时，另计包含后台预热的总耗时
    let start = Instant::now();
    wait_for("猫出现在画面上", 30, || overlay().is_some_and(|cat| Shot::take(cat, "first").dark() > 0));
    println!("{display}：等了 {:?} 才看到猫，含进程启动和预热共 {:?}", start.elapsed(), launched.elapsed());
    for line in log_of(&child).lines().filter(|l| l.contains("后台设备和管线")) {
        println!("{display}：{line}");
    }

    // 移动并跟随
    for i in 0..40 {
        unsafe { SetCursorPos(200 + i * 8, 200 + i * 5) }.unwrap();
        pump(Duration::from_millis(16));
    }
    let at = POINT { x: 512, y: 395 };
    pump(Duration::from_millis(700));
    let cat = overlay().unwrap();
    let r = rect(cat);
    assert!(near_feet(cat, at), "猫没有跟到指针旁：{r:?}");
    Shot::take(cat, &format!("{display}-follow")).assert_cat("跟随后");

    // 不挡点击、不抢焦点、不进任务栏
    let style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(cat, GWL_EXSTYLE) } as u32);
    for flag in [WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW] {
        assert!(style.contains(flag), "缺少窗口样式 {flag:?}");
    }
    for (x, y) in [(r.left + 60, r.bottom - 30), (r.left + 4, r.top + 4), (at.x, at.y)] {
        assert_ne!(unsafe { WindowFromPoint(POINT { x, y }) }, cat, "猫挡住了 ({x}, {y})");
    }
    assert_eq!(unsafe { GetForegroundWindow() }, foreground, "抢了焦点");

    // 点击落到下面的窗口，同时正式角色有落爪反应
    let before = CLICKS.get();
    let still = Shot::take(cat, "before-click");
    send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
    pump(Duration::from_millis(120));
    let clicked = Shot::take(cat, &format!("{display}-click"));
    let changed = clicked.data.iter().zip(&still.data).filter(|(p, q)| p[0].abs_diff(q[0]) > 50).count();
    assert_eq!(CLICKS.get(), before + 1, "点击没有穿透");
    assert!(changed > 20, "落爪画面未变化：{changed}");

    // 静止 10 秒：不被当作无响应，没有黑框
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        assert!(!unsafe { IsHungAppWindow(cat) }.as_bool(), "窗口被系统判定为无响应");
        pump(Duration::from_millis(100));
    }
    Shot::take(cat, &format!("{display}-rest")).assert_cat("静止后");

    // 系统重新加载指针后重新替换
    let dot = arrow();
    unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.unwrap();
    wait_for("重新加载指针后再次替换", 5, || arrow() == dot);

    // 用刚刚接收点击的无边框窗口模拟全屏，验证恢复和手动关闭的优先级。
    let resize = |full: bool| unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN) - i32::from(!full);
        SetWindowPos(backdrop, None, 0, 0, w, h, SWP_NOZORDER).unwrap();
    };
    resize(true);
    wait_for("全屏隐藏并还原箭头", 3, || overlay().is_none() && arrow() == own);
    resize(false);
    wait_for("退出全屏后恢复", 3, || overlay().is_some() && arrow() == dot);
    resize(true);
    wait_for("再次全屏", 3, || overlay().is_none() && arrow() == own);
    press_hotkey();
    pump(Duration::from_millis(300));
    resize(false);
    pump(Duration::from_millis(1100));
    assert!(overlay().is_none() && arrow() == own, "退出全屏覆盖了手动关闭");
    press_hotkey();
    wait_for("重新启用", 3, || overlay().is_some() && arrow() == dot);

    // 快捷键
    press_hotkey();
    wait_for("快捷键关闭", 3, || overlay().is_none() && arrow() == own);
    press_hotkey();
    wait_for("快捷键打开", 3, || overlay().is_some() && arrow() == dot);

    // 正常退出
    assert!(exe(&["--quit"]).wait().unwrap().success());
    assert!(child.wait().unwrap().success());
    assert_all_gone(own, "正常退出");

    // 只结束主进程
    let mut child = launch(display, own);
    child.kill().unwrap();
    child.wait().unwrap();
    assert_all_gone(own, "强制结束主进程");

    // 连同子进程一起结束
    let mut child = launch(display, own);
    let done = Command::new("taskkill").args(["/F", "/T", "/PID", &child.id().to_string()]).output().unwrap();
    assert!(done.status.success());
    child.wait().unwrap();
    assert_all_gone(own, "强制结束进程树");
}

/// 播放内置操作并生成性能日志：自己退出，不动光标和系统箭头，日志里没有用户名和路径。
fn plays_back_and_logs(own: &[[u8; 4]]) {
    let file = std::env::temp_dir().join(format!("deskpaw-perf-{}.txt", std::process::id()));
    unsafe { SetCursorPos(37, 41) }.unwrap();
    let mut child = exe(&["--perf-log", file.to_str().unwrap(), "--playback", "ci"]);
    wait_for("播放结束", 60, || {
        assert!(arrow() == own, "播放时替换了系统箭头");
        assert!(studio().is_none(), "播放时打开了设置窗口");
        child.try_wait().unwrap().is_some()
    });
    assert!(child.wait().unwrap().success());
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.unwrap();
    assert_eq!((at.x, at.y), (37, 41), "播放时移动了真实光标");
    let text = std::fs::read_to_string(&file).unwrap();
    for field in ["MakeCode", "VKey", "KeyZone", "key_zone", "扫描码"] {
        assert!(!text.contains(field) && !app_log().contains(field));
    }
    println!("{text}");
    if let Some(dir) = std::env::var_os("DESKPAW_SHOTS") {
        std::fs::copy(&file, std::path::Path::new(&dir).join("perf-log.txt")).unwrap();
    }
    std::fs::remove_file(&file).unwrap();
    assert!(!text.contains("读不到"), "最后一段没有读到显卡占用");
    for part in
        ["==== ci ====", "刷新率", "跟随", "停手", "点击", "翻滚", "气泡", "穿满服装", "玩玩具", "踩键盘", "毛线球停住"]
    {
        assert!(text.contains(part), "日志缺少 {part}");
    }
    assert!(!text.contains(":\\") && !text.contains(&std::env::var("USERNAME").unwrap()), "日志里有路径或用户名");
    assert_all_gone(own, "播放后");
}

/// 程序到目前为止写的日志，只含 `child` 这一个进程的。
fn log_of(child: &Child) -> String {
    let text = std::fs::read(std::env::temp_dir().join("deskpaw.log")).unwrap_or_default();
    let start = log_starts().lock().unwrap().get(&child.id()).copied().unwrap_or(0).min(text.len());
    let mine = format!("[{}] ", child.id());
    String::from_utf8_lossy(&text[start..])
        .lines()
        .filter(|l| l.starts_with(&mine))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// 等日志里第 `times` 次出现 `text`，期间小猫一直在运行。
fn wait_log(child: &mut Child, text: &str, times: usize) {
    let until = Instant::now() + Duration::from_secs(60);
    while log_of(child).matches(text).count() < times {
        assert!(Instant::now() < until, "日志里没有等到第 {times} 次“{text}”：\n{}", log_of(child));
        assert_running(child);
        pump(Duration::from_millis(50));
    }
}

fn assert_running(child: &mut Child) {
    assert_eq!(child.try_wait().unwrap(), None, "小猫退出了，日志：\n{}", log_of(child));
    let cat = overlay().expect("小猫的窗口不见了");
    assert!(!unsafe { IsHungAppWindow(cat) }.as_bool(), "小猫被系统判定为无响应");
}

/// 小猫脚底的位置。窗口可能比小猫大很多，不能只看窗口范围。
fn feet(cat: HWND) -> POINT {
    let r = rect(cat);
    // 与 `cat_core::CANVAS`、`ORIGIN` 的比例一致
    POINT { x: (r.left + r.right) / 2, y: r.top + (r.bottom - r.top) * 162 / 220 }
}

fn near_feet(cat: HWND, at: POINT) -> bool {
    let feet = feet(cat);
    (feet.x - at.x).abs() < 80 && (feet.y - at.y).abs() < 80
}

/// 移动光标，小猫应跟过来，说明它还在正常运行。
fn assert_follows(child: &mut Child) {
    for at in [POINT { x: 250, y: 300 }, POINT { x: 700, y: 500 }] {
        unsafe { SetCursorPos(at.x, at.y) }.unwrap();
        wait_for("小猫跟到光标旁", 15, || {
            assert_running(child);
            near_feet(overlay().unwrap(), at)
        });
    }
}

fn studio() -> Option<HWND> {
    unsafe { FindWindowW(w!("DeskPawStudio"), None) }.ok()
}

/// 与双击托盘图标相同。
fn open_studio() {
    let tray = WM_APP + 1;
    unsafe { PostMessageW(overlay(), tray, WPARAM(0), LPARAM(WM_LBUTTONDBLCLK as isize)) }.unwrap();
}

fn popup_window() -> Option<HWND> {
    unsafe { FindWindowW(w!("#32768"), None) }.ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool())
}

fn pet_menu_window() -> Option<HWND> {
    unsafe { FindWindowW(w!("DeskPawPetMenu"), None) }.ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool())
}

fn pet_menu_count() -> usize {
    let (mut count, mut last) = (0, None);
    while let Ok(next) = unsafe { FindWindowExW(None, last, w!("DeskPawPetMenu"), None) } {
        count += usize::from(unsafe { IsWindowVisible(next) }.as_bool());
        last = Some(next);
    }
    count
}

fn open_pet_menu(h: HWND) -> HWND {
    wait_for("鼠标命中宠物身体", 10, || {
        let feet = feet(h);
        let at = POINT { y: feet.y - 22, ..feet };
        unsafe { SetCursorPos(at.x, at.y) }.unwrap();
        pump(Duration::from_millis(100));
        (unsafe { WindowFromPoint(at) }) == h
    });
    send(&[button(MOUSEEVENTF_RIGHTDOWN), button(MOUSEEVENTF_RIGHTUP)]);
    wait_for("自绘宠物菜单出现", 10, || pet_menu_window().is_some());
    pump(Duration::from_millis(250));
    pet_menu_window().unwrap()
}

fn pet_menu_row_center(menu: HWND, row: i32) -> POINT {
    let r = rect(menu);
    let h = r.bottom - r.top;
    let w = r.right - r.left;
    // 与 `pet_menu.rs` 的阴影边距、卡片内边距和分隔线比例一致（总高 235dp）。
    let y_dp = match row {
        0 => 34,
        1 => 72,
        2 => 110,
        3 => 155,
        _ => 193,
    };
    POINT { x: r.left + w / 2, y: r.top + h * y_dp / 235 }
}

fn choose_menu(owner: HWND, pet: bool, row: i32) {
    if pet {
        let menu = open_pet_menu(owner);
        let normal = Shot::take(menu, "pet-menu");
        let pt = pet_menu_row_center(menu, row);
        unsafe { SetCursorPos(pt.x, pt.y) }.unwrap();
        pump(Duration::from_millis(200));
        let hovered = Shot::take(menu, "pet-menu-hover");
        assert!(differs(&normal.data, &hovered.data) > 0, "悬停自绘宠物菜单项应有高亮变化");
        send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
        wait_for("自绘宠物菜单关闭", 10, || pet_menu_window().is_none());
        pump(Duration::from_millis(250));
        return;
    }
    unsafe { SetCursorPos(400, 400) }.unwrap();
    pump(Duration::from_millis(300));
    unsafe { PostMessageW(Some(owner), WM_APP + 1, WPARAM(0), LPARAM(WM_RBUTTONUP as isize)) }.unwrap();
    wait_for("菜单出现", 10, || popup_window().is_some());
    pump(Duration::from_millis(500));
    let menu = popup_window().unwrap();
    Shot::take(menu, "tray-menu");
    let r = rect(menu);
    let count = 6;
    unsafe { SetCursorPos(r.left + 50, r.top + (r.bottom - r.top) * (2 * row + 1) / (2 * count)) }.unwrap();
    pump(Duration::from_millis(200));
    send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
    wait_for("菜单关闭", 10, || popup_window().is_none());
    pump(Duration::from_millis(250));
}

fn custom_hotkeys(own: &[[u8; 4]]) {
    use cat_settings::{Hotkey, Store};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("DeskPaw");
    measure_windows_startup(Path::new(EXE), root.path(), "keys-default", "midnight", false, false, own);
    let mut store = Store::open(&dir).unwrap();
    store.update(|s| {
        s.auto_update = false;
        s.open_settings_on_start = false;
        for (i, k) in s.hotkeys.iter_mut().enumerate().skip(1) {
            *k = Some(Hotkey { mods: 7, vk: b'0' + i as u8 });
        }
    }).unwrap();
    store.flush().unwrap();
    drop(store);
    measure_windows_startup(Path::new(EXE), root.path(), "keys-six", "midnight", false, false, own);
    let combo = |n: u16| {
        let keys = [VK_CONTROL, VK_MENU, VK_SHIFT, VIRTUAL_KEY(48 + n)];
        let down = keys.iter().map(|k| key(*k, false));
        let up = keys.iter().rev().map(|k| key(*k, true));
        send(&down.chain(up).collect::<Vec<_>>());
    };
    let mut child = launch_in(root.path(), "layered", own);
    combo(1);
    let first = wait_studio_shown(&mut child, 1, "keys-open");
    click_studio(704, 34);
    wait_for("快捷键设置页", 60, || differs(&studio_page("keys-top"), &first) > 10);
    let top = studio_page("keys-top");
    // 将快捷键标题滚到首行，让两次 (620, 218) 都命中「显示 / 隐藏宠物」。
    let down = WPARAM(((-120 * 23i32) << 16) as u32 as usize);
    unsafe { PostMessageW(studio(), WM_MOUSEWHEEL, down, LPARAM(0)) }.unwrap();
    wait_for("快捷键分组", 60, || differs(&studio_page("keys-group"), &top) > 2);
    let group = studio_page("keys-group");
    click_studio(620, 218);
    wait_for("录制快捷键", 10, || differs(&studio_page("keys-record"), &group) > 1);
    combo(2);
    pump(Duration::from_millis(500));
    assert_ne!(arrow(), own, "录制时误触发切换跟随");
    click_studio(620, 218);
    pump(Duration::from_millis(300));
    send(&[key(VK_F8, false), key(VK_F8, true)]);
    wait_for("新键保存", 10, || {
        std::fs::read(dir.join("settings.json")).ok()
            .and_then(|b| serde_json::from_slice::<cat_settings::Settings>(&b).ok())
            .is_some_and(|s| s.hotkeys[0] == Some(Hotkey { mods: 0, vk: 119 }))
    });
    unsafe { PostMessageW(studio(), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    wait_for("关闭设置", 10, || studio().is_none());
    press_hotkey();
    pump(Duration::from_millis(400));
    assert!(overlay().is_some(), "旧键仍生效");
    let toggle = || send(&[key(VK_F8, false), key(VK_F8, true)]);
    toggle();
    wait_for("新键隐藏", 5, || overlay().is_none());
    toggle();
    wait_for("新键恢复", 5, || overlay().is_some());
    combo(2);
    wait_for("切换为桌宠", 5, || arrow() == own);
    combo(3);
    let food = || unsafe { FindWindowW(w!("DeskPawFood"), None) }.is_ok_and(|w| unsafe { IsWindowVisible(w) }.as_bool());
    wait_for("快捷键喂食", 5, food);
    wait_for("进食结束", 30, || !food());
    combo(4);
    wait_for("快捷键扔球", 5, || unsafe { FindWindowW(w!("DeskPawYarn"), None) }
        .is_ok_and(|w| unsafe { IsWindowVisible(w) }.as_bool()));
    combo(5);
    pump(Duration::from_millis(300));
    combo(2);
    wait_for("恢复跟随", 5, || arrow() != own);
    pump(Duration::from_millis(500));
    quit(child, own, "快捷键退出");
    assert!(!Store::open(&dir).unwrap().settings().outfits.is_empty());
    // 模拟其他应用占用已保存的快捷键，验证退出释放、启动降级和其余功能。
    unsafe { RegisterHotKey(None, 77, HOT_KEY_MODIFIERS(0), 119) }.unwrap();
    let mut child = launch_in(root.path(), "layered", own);
    toggle();
    pump(Duration::from_millis(400));
    assert!(overlay().is_some());
    combo(1);
    wait_studio_ready(&mut child, 1);
    quit(child, own, "快捷键占用");
    unsafe { UnregisterHotKey(None, 77) }.unwrap();
}

fn quick_menus(own: &[[u8; 4]]) {
    let mut store = cat_settings::Store::open(test_dir().join("DeskPaw")).unwrap();
    store
        .update(|s| {
            s.track = cat_settings::Track::Snow;
            s.set_track_seconds(30);
        })
        .unwrap();
    store.flush().unwrap();
    drop(store);
    let mut child = launch("wgpu", own);
    assert_follows(&mut child);
    let h = overlay().unwrap();
    let tray = |i| choose_menu(h, false, i);
    let through = |x, y| {
        unsafe { SetCursorPos(x, y) }.unwrap();
        pump(Duration::from_millis(400));
        let before = RIGHTS.get();
        send(&[button(MOUSEEVENTF_RIGHTDOWN), button(MOUSEEVENTF_RIGHTUP)]);
        wait_for("右键穿透到底层窗口", 5, || RIGHTS.get() > before);
        assert!(popup_window().is_none());
    };
    through(700, 500);
    tray(1);
    wait_for("关闭桌宠", 5, || overlay().is_none());
    wait_for("隐藏后清空脚印", 5, || track_windows().is_empty());
    tray(1);
    wait_for("启用桌宠", 5, || overlay().is_some());
    tray(2);
    wait_for("停止跟随", 5, || arrow() == own);
    let r = rect(h);
    through(r.left + 3, r.top + 3);
    let pet = |i| choose_menu(h, true, i);
    let food =
        || unsafe { FindWindowW(w!("DeskPawFood"), None) }.is_ok_and(|w| unsafe { IsWindowVisible(w) }.as_bool());
    let ball =
        || unsafe { FindWindowW(w!("DeskPawYarn"), None) }.is_ok_and(|w| unsafe { IsWindowVisible(w) }.as_bool());
    pet(0);
    wait_for("宠物菜单喂食", 5, food);
    wait_for("进食结束", 30, || !food());
    pet(1);
    wait_for("宠物菜单扔球", 5, ball);
    tray(4);
    wait_for("托盘收球", 5, || !ball());
    // 键盘操作：Esc 关闭；方向键下两次 + 回车选中“扔出毛线球”
    let _ = open_pet_menu(h);
    send(&[key(VK_ESCAPE, false), key(VK_ESCAPE, true)]);
    wait_for("Esc 关闭宠物菜单", 5, || pet_menu_window().is_none());
    let _ = open_pet_menu(h);
    send(&[
        key(VK_DOWN, false),
        key(VK_DOWN, true),
        key(VK_DOWN, false),
        key(VK_DOWN, true),
        key(VK_RETURN, false),
        key(VK_RETURN, true),
    ]);
    wait_for("回车触发扔球", 5, || pet_menu_window().is_none() && ball());
    tray(4);
    wait_for("再次收球", 5, || !ball());
    // 点菜单外面关闭
    let menu = open_pet_menu(h);
    let mr = rect(menu);
    let out_x = if mr.left > 40 { mr.left - 30 } else { mr.right + 30 };
    unsafe { SetCursorPos(out_x, mr.top + 30) }.unwrap();
    pump(Duration::from_millis(100));
    send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
    wait_for("点菜单外关闭", 5, || pet_menu_window().is_none());
    // 连续快速右键不崩溃、不留多个残影窗口
    for _ in 0..4 {
        let f = feet(h);
        unsafe { SetCursorPos(f.x, f.y - 22) }.unwrap();
        pump(Duration::from_millis(60));
        send(&[button(MOUSEEVENTF_RIGHTDOWN), button(MOUSEEVENTF_RIGHTUP)]);
        pump(Duration::from_millis(80));
    }
    wait_for("快速右键后最多一个菜单", 5, || pet_menu_count() <= 1);
    assert_running(&mut child);
    // 菜单开着时停用桌宠，菜单应一并关闭且无残留
    if pet_menu_window().is_none() {
        let _ = open_pet_menu(h);
    }
    press_hotkey();
    wait_for("停用桌宠时菜单关闭", 5, || overlay().is_none() && pet_menu_window().is_none());
    press_hotkey();
    wait_for("恢复桌宠", 5, || overlay().is_some());
    tray(4);
    wait_for("托盘扔球", 5, ball);
    tray(4);
    wait_for("托盘再次收球", 5, || !ball());
    tray(3);
    wait_for("托盘喂食", 5, food);
    tray(2);
    wait_for("恢复跟随", 5, || arrow() != own);
    assert_running(&mut child);
    tray(5);
    wait_for("菜单退出", 10, || child.try_wait().unwrap().is_some_and(|s| s.success()));
    assert_all_gone(own, "菜单退出");
    let mut store = cat_settings::Store::open(test_dir().join("DeskPaw")).unwrap();
    store.update(|s| s.track = cat_settings::Track::Off).unwrap();
    store.flush().unwrap();
}

/// 设置窗口右边的内容，不含标题栏和会动的预览。
fn studio_page(name: &str) -> Vec<[u8; 4]> {
    let shot = Shot::take(studio().expect("设置窗口不见了"), name);
    let at = |v: usize| v * shot.width / 960;
    (at(160)..at(600)).flat_map(|y| shot.data[y * shot.width..][at(340)..at(940)].to_vec()).collect()
}

/// 有多少像素明显不同，百分比。
fn differs(a: &[[u8; 4]], b: &[[u8; 4]]) -> usize {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 8)).count() * 100 / a.len()
}

fn click_studio(x: i32, y: i32) {
    let r = rect(studio().unwrap());
    let at = |v: i32| v * (r.right - r.left) / 960;
    unsafe { SetCursorPos(r.left + at(x), r.top + at(y)) }.unwrap();
    pump(Duration::from_millis(50));
    send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
}

/// 等设置窗口第 `times` 次完成创建、显示与首帧绘制。
///
/// 必须等日志出现「设置窗口：已显示」，不能只等 `studio().is_some()`：
/// 窗口创建时不可见且非置顶，若在 `ShowWindow` / `SetForegroundWindow` 完成前就由测试线程调用
/// `SetWindowPos(HWND_TOPMOST)`，竞态会使设置窗口留在测试用全屏置顶白窗（`Backdrop`）下方。
fn wait_studio_ready(child: &mut Child, times: usize) -> HWND {
    wait_log(child, "设置窗口：已显示", times);
    studio().expect("设置窗口已显示但找不到窗口句柄")
}

/// 让设置窗口在白色窗口上面，并确认画出了内容。
fn studio_shown(child: &mut Child, name: &str) -> Vec<[u8; 4]> {
    let hwnd = studio().expect("没有设置窗口");
    unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE) }.unwrap();
    wait_for("设置窗口有画面", 60, || {
        assert_running(child);
        let page = studio_page(name);
        differs(&page, &vec![page[0]; page.len()]) > 20
    });
    studio_page(name)
}

/// 等设置窗口第 `times` 次显示完成，置到白色背景之上并确认有画面。
fn wait_studio_shown(child: &mut Child, times: usize, name: &str) -> Vec<[u8; 4]> {
    wait_studio_ready(child, times);
    studio_shown(child, name)
}

fn quit(mut child: Child, own: &[[u8; 4]], how: &str) {
    let log = log_of(&child);
    assert!(
        !log.contains(":\\") && !log.contains(&std::env::var("USERNAME").unwrap()),
        "日志里有路径或用户名：\n{log}"
    );
    assert!(exe(&["--quit"]).wait().unwrap().success());
    assert!(child.wait().unwrap().success());
    assert_all_gone(own, how);
}

/// 从托盘菜单打开设置窗口，切换各页，关闭后双击图标再打开一次，小猫一直在运行。
fn settings_window(own: &[[u8; 4]]) {
    let mut child = launch("wgpu", own);
    for round in 1..=2 {
        // 两种打开方式走的代码不同：菜单会经过各个编号的处理
        if round == 1 {
            choose_menu(overlay().unwrap(), false, 0);
            assert_running(&mut child);
        } else {
            open_studio();
        }
        let mut before = wait_studio_shown(&mut child, round, &format!("studio-{round}-0"));
        for (page, x) in [(1, 480), (2, 592), (3, 704), (0, 368)] {
            click_studio(x, 34);
            let name = format!("studio-{round}-{page}");
            wait_for("设置窗口换页", 60, || {
                assert_running(&mut child);
                differs(&studio_page(&name), &before) > 10
            });
            pump(Duration::from_millis(500));
            before = studio_page(&name);
        }
        assert_follows(&mut child);
        click_studio(922, 34);
        // 窗口一消失就立刻再打开，不等它收尾
        wait_for("设置窗口关闭", 10, || studio().is_none());
        assert_running(&mut child);
    }
    wait_log(&mut child, "设置窗口：已关闭", 2);
    assert_follows(&mut child);
    let log = log_of(&child);
    println!("{log}");
    let gpus = log.lines().filter(|l| l.contains("设置窗口：使用 ")).collect::<Vec<_>>();
    assert!(gpus.len() == 2 && gpus.iter().all(|l| l.contains("Dx12")), "设置窗口没有使用 DX12：{gpus:?}");
    quit(child, own, "打开设置后退出");
}

/// 屏幕上的一帧里，小猫的深色像素：多少个、最高和最低在哪一行。
#[derive(Clone, Copy, Debug)]
struct Seen {
    dark: usize,
    top: i32,
    bottom: i32,
}

impl Seen {
    fn height(&self) -> i32 {
        self.bottom - self.top + 1
    }
}

/// 拖动设置窗口里的“大小”，同时不停截屏：每一帧都有完整的小猫，大小连续变化，脚底不动。
fn resizes_smoothly(display: &str, own: &[[u8; 4]]) {
    const FEET: POINT = POINT { x: 250, y: 262 };
    // 最大时整张画布占的范围
    const AREA: RECT = RECT { left: 66, top: 15, right: 434, bottom: 353 };
    let root = std::env::temp_dir().join(format!("deskpaw-resize-{}-{display}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut store = cat_settings::Store::open(root.join("DeskPaw")).unwrap();
    store
        .update(|s| {
            s.auto_update = false;
            // 坐着不动，画面里只有大小在变
            s.follow_cursor = false;
            s.pet_position = Some([FEET.x.into(), (-FEET.y).into()]);
            s.toy = cat_settings::Plaything::None;
            s.naps = false;
            s.bat_cursor = false;
            s.idle_moves = false;
            s.open_settings_on_start = false;
            s.size = 36.;
        })
        .unwrap();
    store.flush().unwrap();
    drop(store);

    let mut child = exe_in(&root, &["--display", display]);
    let look = || {
        let (width, height) = (AREA.right - AREA.left, AREA.bottom - AREA.top);
        let data = pixels(width, height, |dc| unsafe {
            let screen = GetDC(None);
            BitBlt(dc, 0, 0, width, height, Some(screen), AREA.left, AREA.top, SRCCOPY | CAPTUREBLT).unwrap();
            ReleaseDC(None, screen);
        });
        let shot = Shot { width: width as usize, height: height as usize, data };
        let dark = |p: &[u8; 4]| p[..3].iter().all(|c| *c < 60);
        let mut rows = shot.data.chunks(shot.width).enumerate().filter(|(_, row)| row.iter().any(dark)).map(|r| r.0);
        let top = rows.next().unwrap_or(0) as i32;
        let bottom = rows.next_back().map_or(top, |y| y as i32);
        (Seen { dark: shot.dark(), top: AREA.top + top, bottom: AREA.top + bottom }, shot)
    };
    wait_for("小猫出现", 60, || {
        assert_eq!(child.try_wait().unwrap(), None, "程序提前退出：{}", log_of(&child));
        overlay().is_some() && look().0.dark > 200
    });
    open_studio();
    // 设置窗口放在小猫下方，不挡住它
    let settings = wait_studio_ready(&mut child, 1);
    unsafe { SetWindowPos(settings, Some(HWND_TOPMOST), 0, 400, 0, 0, SWP_NOSIZE) }.unwrap();
    let page = studio_page(&format!("{display}-resize-studio"));
    click_studio(704, 34);
    wait_for("换到设置页", 60, || {
        assert_running(&mut child);
        differs(&studio_page(&format!("{display}-resize-studio")), &page) > 10
    });

    // 滑块从最左拖到最右再拖回来，每步约一格
    let r = rect(settings);
    let unit = |v: i32| v * (r.right - r.left) / 960;
    let slide = |x: i32| unsafe { SetCursorPos(r.left + unit(x), r.top + unit(218)) }.unwrap();
    let steps = 121;
    let place = |step: i32| 565 + 2 * if step <= steps { step } else { 2 * steps - step };
    slide(place(0));
    pump(Duration::from_millis(300));
    send(&[button(MOUSEEVENTF_LEFTDOWN)]);
    pump(Duration::from_millis(300));
    let mut seen: Vec<(Seen, Shot)> = Vec::new();
    let start = Instant::now();
    let end = Duration::from_millis(500);
    let pace = Duration::from_millis(30);
    while start.elapsed() < pace * (2 * steps as u32) + end {
        let step = ((start.elapsed().as_millis() / pace.as_millis()) as i32).min(2 * steps);
        slide(place(step));
        seen.push(look());
        unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.unwrap();
    }
    send(&[button(MOUSEEVENTF_LEFTUP)]);

    let sizes: Vec<Seen> = seen.iter().map(|s| s.0).collect();
    let heights = sizes.iter().filter(|s| s.dark > 0).map(Seen::height);
    let (small, large) = (heights.clone().min().unwrap_or(0), heights.max().unwrap_or(0));
    println!("{display}：截了 {} 帧，小猫高 {small} 到 {large}", sizes.len());
    let mut bad = Vec::new();
    for (i, now) in sizes.iter().enumerate() {
        let last = sizes[i.max(1) - 1];
        // 深色像素约占高度平方的三成，随姿势变化；大小突变改按深色面积比开方判断，避免伸懒腰竖尾引起高度误报
        let dark = now.dark as f64 / f64::from(now.height().pow(2));
        let what = if now.dark < 200 || dark < 0.18 {
            "小猫不完整"
        } else if dark > 0.6 {
            "有黑框或残影"
        } else if last.dark > 0 && (now.bottom - last.bottom).abs() > 5 {
            "脚底跳动"
        } else if last.dark > 0 && !(0.8..1.25).contains(&(now.dark as f64 / last.dark as f64).sqrt()) {
            "大小突变"
        } else {
            continue;
        };
        bad.push(format!("第 {i} 帧{what}：{last:?} → {now:?}"));
        if bad.len() <= 3 {
            seen[i].1.save(&format!("{display}-resize-bad-{}", bad.len()));
        }
    }
    assert!(sizes.len() > 100, "截到的帧太少：{}", sizes.len());
    assert!(large > 3 * small, "大小没有跟着滑块变化");
    assert!(bad.is_empty(), "{display}：{} 帧有问题：\n{}", bad.len(), bad.join("\n"));

    // 窗口比小猫大得多时，仍然只有身体点得中，旁边的点击落到下面的窗口
    let under = |x: i32, y: i32| {
        unsafe { SetCursorPos(x, y) }.unwrap();
        pump(Duration::from_millis(300));
        unsafe { WindowFromPoint(POINT { x, y }) }
    };
    wait_for("身体点得中", 10, || Some(under(FEET.x, FEET.y - 16)) == overlay());
    for (x, y) in [(FEET.x + 60, FEET.y - 16), (FEET.x, FEET.y - 90), (FEET.x - 100, FEET.y - 100)] {
        assert_ne!(Some(under(x, y)), overlay(), "小猫旁边的空白挡住了 ({x}, {y})");
        let before = CLICKS.get();
        send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
        pump(Duration::from_millis(150));
        assert_eq!(CLICKS.get(), before + 1, "空白处的点击没有穿透 ({x}, {y})");
    }
    quit(child, own, "调整大小后退出");
    let _ = std::fs::remove_dir_all(&root);
}

/// 手动打开时带出设置窗口；再次打开只是把它叫出来；可以在设置里关掉。
fn opens_settings_on_start(own: &[[u8; 4]]) {
    let root = std::env::temp_dir().join(format!("deskpaw-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("DeskPaw")).unwrap();
    // 旧设置文件里没有这个开关，按打开处理
    std::fs::write(root.join("DeskPaw").join("settings.json"), r#"{"autoUpdate": false}"#).unwrap();
    let start = |args: &[&str]| {
        let child = exe_in(&root, args);
        wait_for("程序启动", 30, || overlay().is_some() && arrow() != own);
        child
    };
    // 与再次双击程序相同：新进程自己退出，原来的继续运行
    let open_again = |child: &mut Child| {
        let mut second = exe_in(&root, &[]);
        wait_for("第二个进程退出", 10, || second.try_wait().unwrap().is_some());
        assert!(second.wait().unwrap().success());
        assert_running(child);
        assert_eq!((overlays(), copies()), (1, 2), "应只有原来的小猫和它的守护进程");
    };
    let close = |child: &mut Child| {
        click_studio(922, 34);
        wait_for("设置窗口关闭", 10, || studio().is_none());
        assert_running(child);
    };

    let mut child = start(&[]);
    wait_studio_ready(&mut child, 1);
    let log = log_of(&child);
    assert!(log.find("已启动").unwrap() < log.find("设置窗口：").unwrap(), "设置窗口抢在小猫前面：\n{log}");
    studio_shown(&mut child, "open-on-start");
    close(&mut child);
    assert_follows(&mut child);

    // 窗口关着：重新打开。窗口开着但最小化了：恢复，不另开一个
    open_again(&mut child);
    wait_studio_shown(&mut child, 2, "open-again");
    let _ = unsafe { ShowWindow(studio().unwrap(), SW_MINIMIZE) };
    wait_for("设置窗口最小化", 10, || unsafe { IsIconic(studio().unwrap()) }.as_bool());
    open_again(&mut child);
    wait_for("设置窗口恢复", 10, || !unsafe { IsIconic(studio().unwrap()) }.as_bool());
    assert_eq!(log_of(&child).matches("设置窗口：已显示").count(), 2);

    // 滚到底部，关闭“启动时打开设置”
    let page = studio_shown(&mut child, "open-restored");
    click_studio(704, 34);
    wait_for("换到设置页", 60, || differs(&studio_page("open-settings"), &page) > 10);
    let top = studio_page("open-settings");
    let down = WPARAM(((-120 * 40i32) << 16) as u32 as usize);
    unsafe { PostMessageW(studio(), WM_MOUSEWHEEL, down, LPARAM(0)) }.unwrap();
    wait_for("滚到底部", 60, || differs(&studio_page("open-settings"), &top) > 2);
    click_studio(890, 264);
    pump(Duration::from_millis(500));
    Shot::take(studio().unwrap(), "open-switched-off");
    close(&mut child);
    quit(child, own, "关掉开关后退出");
    assert!(!cat_settings::Store::open(root.join("DeskPaw")).unwrap().settings().open_settings_on_start);

    // 关掉后启动时不弹，再次打开仍会打开设置
    let mut child = start(&[]);
    pump(Duration::from_secs(3));
    assert!(studio().is_none() && !log_of(&child).contains("设置窗口"), "关掉开关后仍然弹出设置");
    open_again(&mut child);
    wait_studio_ready(&mut child, 1);
    quit(child, own, "开着设置窗口时退出");

    // 开关打开，但不是手动打开的
    let mut store = cat_settings::Store::open(root.join("DeskPaw")).unwrap();
    store.update(|s| s.open_settings_on_start = true).unwrap();
    store.flush().unwrap();
    drop(store);
    let child = start(&["--background"]);
    pump(Duration::from_secs(3));
    assert!(studio().is_none() && !log_of(&child).contains("设置窗口"), "后台启动时弹出了设置");
    quit(child, own, "后台启动后退出");
    let _ = std::fs::remove_dir_all(&root);
}

/// 人为制造故障，见 `platform/windows/fault.rs`。
fn launch_with_fault(fault: &str, own: &[[u8; 4]]) -> Child {
    std::env::set_var("DESKPAW_FAULT", fault);
    let child = launch("wgpu", own);
    std::env::remove_var("DESKPAW_FAULT");
    child
}

fn survives_faults(own: &[[u8; 4]]) {
    {
        let mut child = launch_with_fault("props", own);
        for (row, reason) in [(3, "暂时无法喂食"), (4, "已收起毛线球")] {
            choose_menu(overlay().unwrap(), false, row);
            wait_log(&mut child, reason, 1);
            assert_follows(&mut child);
        }
        quit(child, own, "工作区不可用");
    }
    {
        let path = test_dir().join("DeskPaw");
        let mut store = cat_settings::Store::open(&path).unwrap();
        store.update(|s| s.track = cat_settings::Track::Snow).unwrap();
        drop(store);
        let mut child = launch_with_fault("prop-windows", own);
        assert_follows(&mut child);
        wait_log(&mut child, "暂时无法显示脚印", 1);
        choose_menu(overlay().unwrap(), false, 3);
        wait_log(&mut child, "暂时无法显示食物", 1);
        assert_follows(&mut child);
        quit(child, own, "附属窗口不可用");
        let mut store = cat_settings::Store::open(&path).unwrap();
        store.update(|s| s.track = cat_settings::Track::Off).unwrap();
    }
    // 设置窗口打不开：小猫和圆点不受影响，有日志，可以再次打开
    for (fault, reason) in [("studio-error", "测试：启动失败"), ("studio-panic", "测试：启动时 panic")] {
        let mut child = launch_with_fault(fault, own);
        let dot = arrow();
        for times in 1..=2 {
            open_studio();
            wait_log(&mut child, "设置窗口出错，已关闭", times);
            assert_eq!(log_of(&child).matches(reason).count(), times);
            assert!(studio().is_none());
            assert!(arrow() == dot, "{fault}：系统箭头变了");
        }
        assert_follows(&mut child);
        quit(child, own, fault);
    }
    // 显卡不能用：改用软件渲染，窗口照常显示
    for fault in ["studio-gpu", "studio-lost"] {
        let mut child = launch_with_fault(fault, own);
        open_studio();
        wait_log(&mut child, "改用软件渲染", 1);
        wait_log(&mut child, "设置窗口：使用 ", if fault == "studio-lost" { 2 } else { 1 });
        let before = wait_studio_shown(&mut child, 1, fault);
        click_studio(480, 34);
        wait_for("改用软件渲染后换页", 60, || {
            assert_running(&mut child);
            differs(&studio_page(fault), &before) > 10
        });
        assert_eq!(log_of(&child).matches("改用软件渲染").count(), 1);
        assert_follows(&mut child);
        quit(child, own, fault);
    }
    // 自绘宠物菜单创建失败时自动退回系统菜单，功能保持可用
    {
        let mut child = launch_with_fault("pet-menu-error", own);
        let h = overlay().unwrap();
        // 切到桌面宠物模式
        choose_menu(h, false, 2);
        wait_for("停止跟随以测试退回菜单", 5, || arrow() == own);
        wait_for("鼠标命中宠物身体", 10, || {
            let f = feet(h);
            let at = POINT { y: f.y - 22, ..f };
            unsafe { SetCursorPos(at.x, at.y) }.unwrap();
            pump(Duration::from_millis(100));
            (unsafe { WindowFromPoint(at) }) == h
        });
        send(&[button(MOUSEEVENTF_RIGHTDOWN), button(MOUSEEVENTF_RIGHTUP)]);
        wait_for("退回原生菜单显示", 10, || popup_window().is_some());
        wait_log(&mut child, "自绘宠物菜单创建失败", 1);
        let menu = popup_window().unwrap();
        let r = rect(menu);
        // 选第 2 项（扔出毛线球）
        unsafe { SetCursorPos(r.left + 50, r.top + (r.bottom - r.top) * 3 / 10) }.unwrap();
        pump(Duration::from_millis(200));
        send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
        wait_for("原生退回菜单关闭并扔出毛线球", 10, || {
            popup_window().is_none()
                && unsafe { FindWindowW(w!("DeskPawYarn"), None) }
                    .is_ok_and(|w| unsafe { IsWindowVisible(w) }.as_bool())
        });
        // 恢复跟随模式，避免影响后续测试对默认启动后替换箭头的检查
        choose_menu(h, false, 2);
        wait_for("退回菜单测试后恢复跟随", 5, || arrow() != own);
        quit(child, own, "pet-menu-error");
    }
    // 小猫自己丢失显卡：几次重建失败后恢复
    let mut child = launch_with_fault("display", own);
    wait_log(&mut child, "显示失败（第 4 次", 1);
    // 后台重建时窗口也要保持响应
    wait_for("重建显示", 60, || {
        assert_running(&mut child);
        log_of(&child).contains("已重新准备显示")
    });
    pump(Duration::from_millis(500));
    assert_eq!(log_of(&child).matches("显示失败").count(), 4, "{}", log_of(&child));
    let start = Instant::now();
    assert_follows(&mut child);
    wait_for("重建后画面上有小猫", 30, || Shot::take(overlay().unwrap(), "display-recovered").dark() > 0);
    println!("重建后等了 {:?} 才看到猫", start.elapsed());
    pump(Duration::from_millis(700));
    Shot::take(overlay().unwrap(), "display-recovered").assert_cat("重建显示后");
    quit(child, own, "重建显示后退出");
    // 等待重建时也能马上退出
    let mut child = launch_with_fault("display", own);
    wait_log(&mut child, "显示失败（第 4 次", 1);
    let start = Instant::now();
    assert!(exe(&["--quit"]).wait().unwrap().success());
    assert!(child.wait().unwrap().success());
    assert!(start.elapsed() < Duration::from_millis(1500), "等待重建时退出太慢：{:?}", start.elapsed());
    assert!(!log_of(&child).contains("已重新准备显示"));
    assert_all_gone(own, "等待重建时退出");
}

/// 开机自动启动完整桌面测试：设置页点开关读写/清除、按登记命令启动不弹设置且单实例、
/// 移动含空格中文目录后自动更新路径、任务管理器禁用不自改回、写入失败回退提示，以及开机未就绪重试。
fn autostart_on_desktop(own: &[[u8; 4]]) {
    let key = TestAutostartKey::new("main");
    let root = std::env::temp_dir().join(format!("deskpaw-autostart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    {
        let mut store = cat_settings::Store::open(root.join("DeskPaw")).unwrap();
        store
            .update(|s| {
                s.auto_update = false;
                // 保持启动时打开设置开启，用于验证按登记的 `--background` 命令启动时不会弹设置窗口。
                s.open_settings_on_start = true;
            })
            .unwrap();
        store.flush().unwrap();
    }
    let env_key = [("DESKPAW_AUTOSTART_NAME", key.name.as_str())];
    let open_bottom_settings = |child: &mut Child, auto_open: bool, tag: &str| {
        if !auto_open {
            open_studio();
        }
        let first = wait_studio_shown(child, 1, &format!("{tag}-open"));
        click_studio(704, 34);
        wait_for("换到设置页", 60, || differs(&studio_page(&format!("{tag}-settings")), &first) > 10);
        let top = studio_page(&format!("{tag}-settings"));
        let down = WPARAM(((-120 * 40i32) << 16) as u32 as usize);
        unsafe { PostMessageW(studio(), WM_MOUSEWHEEL, down, LPARAM(0)) }.unwrap();
        wait_for("滚到启动一栏", 60, || differs(&studio_page(&format!("{tag}-bottom")), &top) > 2);
    };

    // 1. 打开设置页点「开机自动启动」：登记正确；再点一次：登记消失且不留残余；再点一次开启供后续启动测试。
    let mut child = run_file_env(Path::new(EXE), &root, &["--display", "layered"], &env_key);
    wait_for("程序启动", 30, || overlay().is_some() && arrow() != own);
    open_bottom_settings(&mut child, true, "autostart-1");
    assert_eq!(key.read_run(), None, "默认不应有开机启动登记");
    let expected_exe = format!("\"{EXE}\" --background");

    // 滚到底后「开机自动启动」在 y=218，「启动时打开设置」在 y=264。
    click_studio(890, 218);
    wait_for("点击开关写入 Run", 10, || key.read_run().as_deref() == Some(expected_exe.as_str()));
    Shot::take(studio().unwrap(), "autostart-enabled");
    let settings_text = std::fs::read_to_string(root.join("DeskPaw").join("settings.json")).unwrap_or_default();
    assert!(
        !settings_text.contains("autostart") && !settings_text.contains("autoStart"),
        "设置文件不应另存开机启动状态"
    );

    click_studio(890, 218);
    wait_for("再次点击删除 Run", 10, || key.read_run().is_none() && key.read_approved().is_none());

    click_studio(890, 218);
    wait_for("重新开启 Run", 10, || key.read_run().as_deref() == Some(expected_exe.as_str()));
    let registered_cmd = key.read_run().unwrap();
    click_studio(922, 34);
    wait_for("关闭设置窗口", 10, || studio().is_none());
    quit(child, own, "切换开机启动后退出");

    // 2. 用登记的命令启动：宠物出现、不弹设置窗口；已在运行时再执行一次不会开出第二只。
    let (cmd_exe, cmd_args) = parse_registered_command(&registered_cmd);
    let arg_refs: Vec<&str> = cmd_args.iter().map(String::as_str).collect();
    let mut child = run_file_env(&cmd_exe, &root, &arg_refs, &env_key);
    wait_for("按登记命令启动后出现宠物", 30, || overlay().is_some() && arrow() != own);
    pump(Duration::from_secs(2));
    assert!(studio().is_none() && !log_of(&child).contains("设置窗口"), "开机启动不应弹出设置窗口");
    assert_follows(&mut child);

    let mut second = run_file_env(&cmd_exe, &root, &arg_refs, &env_key);
    wait_for("重复后台启动自行退出", 10, || second.try_wait().unwrap().is_some());
    assert!(second.wait().unwrap().success());
    assert_running(&mut child);
    assert_eq!((overlays(), copies()), (1, 2), "程序已在运行时不应再开出第二只");
    quit(child, own, "登记命令启动后退出");

    // 3. 把程序移到含空格和中文的文件夹后打开：自动把登记改成新路径，且用新登记命令可正常启动。
    let moved_dir = root.join("中文 路径").join("DeskPaw 移动版");
    std::fs::create_dir_all(&moved_dir).unwrap();
    let moved_exe = moved_dir.join("deskpaw.exe");
    std::fs::copy(EXE, &moved_exe).unwrap();
    let expected_moved = format!("\"{}\" --background", moved_exe.display());

    let child = run_file_env(&moved_exe, &root, &["--background", "--display", "layered"], &env_key);
    wait_for("移动目录后启动", 30, || overlay().is_some() && arrow() != own);
    wait_for("已开启时登记自动更新为新路径", 10, || {
        key.read_run().as_deref() == Some(expected_moved.as_str())
    });
    quit(child, own, "移动目录同步后退出");

    let (moved_cmd_exe, moved_cmd_args) = parse_registered_command(&key.read_run().unwrap());
    let moved_arg_refs: Vec<&str> = moved_cmd_args.iter().map(String::as_str).collect();
    let child = run_file_env(&moved_cmd_exe, &root, &moved_arg_refs, &env_key);
    wait_for("含空格中文路径按登记命令启动", 30, || overlay().is_some() && arrow() != own);
    pump(Duration::from_secs(2));
    assert!(studio().is_none(), "含空格中文路径开机启动不应弹设置窗口");
    quit(child, own, "含空格中文路径启动后退出");

    // 4. 在任务管理器「启动应用」里禁用：程序不得自己改回；设置页显示关闭，用户点击后才恢复并写入当前路径。
    let disabled_blob = [0x03u8, 0, 0, 0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    key.set_approved_disabled(&disabled_blob);
    let mut child = run_file_env(Path::new(EXE), &root, &["--background", "--display", "layered"], &env_key);
    wait_for("任务管理器禁用后启动", 30, || overlay().is_some() && arrow() != own);
    pump(Duration::from_secs(1));
    assert_eq!(key.read_approved().as_deref(), Some(disabled_blob.as_slice()), "程序不得自己解除任务管理器禁用");
    assert_eq!(key.read_run().as_deref(), Some(expected_moved.as_str()), "被禁用时不得自动改写路径");
    open_bottom_settings(&mut child, false, "autostart-tm");
    click_studio(890, 218);
    wait_for("设置里重新打开后恢复启动项", 10, || {
        key.read_approved().is_none() && key.read_run().as_deref() == Some(expected_exe.as_str())
    });
    click_studio(922, 34);
    wait_for("关闭设置窗口", 10, || studio().is_none());
    quit(child, own, "任务管理器恢复后退出");

    // 5. 写入失败：开关回到原状态并显示简短原因，不改动实际登记。
    let err_env = [("DESKPAW_AUTOSTART_NAME", key.name.as_str()), ("DESKPAW_FAULT", "autostart-error")];
    let mut child = run_file_env(Path::new(EXE), &root, &["--background", "--display", "layered"], &err_env);
    wait_for("写入失败测试启动", 30, || overlay().is_some() && arrow() != own);
    open_bottom_settings(&mut child, false, "autostart-err");
    let before_err = studio_page("autostart-before-err");
    click_studio(890, 218);
    wait_log(&mut child, "开机自动启动修改失败：", 1);
    wait_for("界面显示写入失败原因", 10, || {
        let after = studio_page("autostart-after-err");
        after.iter().zip(&before_err).filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 8)).count() > 50
    });
    assert_eq!(key.read_run().as_deref(), Some(expected_exe.as_str()), "写入失败后登记应保持原状");
    click_studio(922, 34);
    wait_for("关闭设置窗口", 10, || studio().is_none());
    quit(child, own, "写入失败测试退出");

    // 6. 开机时桌面/显示设备或任务栏暂未就绪：能等到可用，不闪退、不丢指针。
    for (fault_name, expected_log) in [
        ("startup-display", "启动等待显示设备就绪（第 2 次"),
        ("startup-tray", "托盘图标已就绪"),
    ] {
        let mut child = run_file_env(
            Path::new(EXE),
            &root,
            &["--background", "--display", "layered"],
            &[("DESKPAW_AUTOSTART_NAME", key.name.as_str()), ("DESKPAW_FAULT", fault_name)],
        );
        wait_for(&format!("{fault_name} 等到就绪并出现宠物"), 30, || overlay().is_some() && arrow() != own);
        wait_log(&mut child, expected_log, 1);
        assert_follows(&mut child);
        quit(child, own, fault_name);
    }

    let _ = std::fs::remove_dir_all(&root);
}

/// 真实启动流程下，旧目录 `CatCursorRs` 的设置、换装与自定义角色会被迁移到 `DeskPaw`，且旧目录保持原样。
fn migrates_legacy_settings_on_desktop(own: &[[u8; 4]]) {
    let root = std::env::temp_dir().join(format!("deskpaw-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let old_dir = root.join("CatCursorRs");
    let new_dir = root.join("DeskPaw");
    let img_key = {
        let mut store = cat_settings::Store::open(&old_dir).unwrap();
        store
            .update(|s| {
                s.auto_update = false;
                s.open_settings_on_start = false;
                s.selected = "marmalade".into();
                s.size = 96.;
                s.outfits.insert(
                    "marmalade".into(),
                    serde_json::json!({"schema_version": 1, "head": {"item": "beanie", "colors": ["2F8F83"]}}),
                );
                s.presets.push(serde_json::json!({"name": "秋日出游", "schema_version": 1}));
            })
            .unwrap();
        let src = root.join("pet.png");
        std::fs::write(&src, b"\x89PNG\r\n\x1a\ndeskpaw-migrate").unwrap();
        let key = store.import_image(&src).unwrap();
        store.add("旧版角色", serde_json::json!({"kind": "picture", "image": key})).unwrap();
        store.flush().unwrap();
        key
    };
    let old_settings = std::fs::read(old_dir.join("settings.json")).unwrap();
    let old_chars = std::fs::read(old_dir.join("characters.json")).unwrap();

    let mut child = launch_in(&root, "layered", own);
    assert!(exe_in(&root, &["--quit"]).wait().unwrap().success());
    assert!(child.wait().unwrap().success());
    assert_all_gone(own, "迁移启动后退出");

    assert!(new_dir.join("settings.json").is_file(), "新目录缺少迁移后的 settings.json");
    assert_eq!(std::fs::read(old_dir.join("settings.json")).unwrap(), old_settings, "旧目录 settings.json 被改动");
    assert_eq!(std::fs::read(old_dir.join("characters.json")).unwrap(), old_chars, "旧目录 characters.json 被改动");
    let migrated = cat_settings::Store::open(&new_dir).unwrap();
    assert_eq!(migrated.settings().selected, "marmalade");
    assert_eq!(migrated.settings().size, 96.);
    assert!(migrated.settings().outfits.contains_key("marmalade"));
    assert_eq!(migrated.settings().presets.len(), 1);
    assert_eq!(migrated.characters().len(), 1);
    assert_eq!(migrated.characters()[0].name, "旧版角色");
    assert_eq!(migrated.image(&img_key).unwrap(), b"\x89PNG\r\n\x1a\ndeskpaw-migrate");
    let _ = std::fs::remove_dir_all(&root);
}

/// 旧名称的程序在运行时启动新版：旧程序收到退出信号并释放锁，旧守护进程不会误恢复箭头，最终退出后系统箭头恢复。
fn takes_over_from_legacy_instance(own: &[[u8; 4]]) {
    let (ready_tx, ready_rx) = mpsc::channel();
    let legacy_quit_seen = Arc::new(AtomicBool::new(false));
    let guard_claimed_legacy = Arc::new(AtomicBool::new(false));
    let quit_flag = Arc::clone(&legacy_quit_seen);
    let guard_flag = Arc::clone(&guard_claimed_legacy);

    let legacy = std::thread::spawn(move || unsafe {
        let quit = CreateEventW(None, false, false, w!("Local\\CatCursorRs.Quit")).unwrap();
        let mutex = CreateMutexW(None, false, w!("Local\\CatCursorRs.App")).unwrap();
        assert_eq!(WaitForSingleObject(mutex, 5000), WAIT_OBJECT_0, "未能占住旧版互斥锁");
        ready_tx.send(()).unwrap();
        if WaitForSingleObject(quit, 15000) == WAIT_OBJECT_0 {
            quit_flag.store(true, Ordering::SeqCst);
        }
        let _ = ReleaseMutex(mutex);
        let _ = CloseHandle(mutex);
        let _ = CloseHandle(quit);

        // 模拟旧版守护进程在旧主进程退出后尝试抢旧锁；新版已接替并持有旧锁，应抢不到。
        std::thread::sleep(Duration::from_millis(200));
        let check = CreateMutexW(None, false, w!("Local\\CatCursorRs.App")).unwrap();
        if WaitForSingleObject(check, 0) == WAIT_OBJECT_0 {
            guard_flag.store(true, Ordering::SeqCst);
            let _ = ReleaseMutex(check);
        }
        let _ = CloseHandle(check);
    });
    ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let mut child = launch("layered", own);
    legacy.join().unwrap();
    assert!(legacy_quit_seen.load(Ordering::SeqCst), "新版启动时未通知旧版退出");
    assert!(!guard_claimed_legacy.load(Ordering::SeqCst), "新版未持续持有旧版互斥锁，旧守护进程可能误恢复箭头");
    assert_eq!(copies(), 2, "应只剩新版主程序和它的守护进程");
    assert!(arrow() != own, "接替旧版后圆点被撤掉");

    assert!(exe(&["--quit"]).wait().unwrap().success());
    assert!(child.wait().unwrap().success());
    assert_all_gone(own, "接替旧版后退出");
}

/// 桌面只有一个，测试要轮流使用。
fn desktop() -> MutexGuard<'static, ()> {
    static DESKTOP: Mutex<()> = Mutex::new(());
    DESKTOP.lock().unwrap_or_else(|e| e.into_inner())
}

/// 现在显示着几只桌宠。
fn overlays() -> usize {
    let (mut count, mut last) = (0, None);
    while let Ok(next) = unsafe { FindWindowExW(None, last, w!("DeskPawOverlay"), None) } {
        count += usize::from(unsafe { IsWindowVisible(next) }.as_bool());
        last = Some(next);
    }
    count
}

/// 一次升级试验：旧版 0.1.0 放在单独的目录里，设置也单独存放。
struct Upgrade {
    root: PathBuf,
    /// CI 编译好的各个版本，见 `.github/workflows/ci.yml`。
    trial: PathBuf,
    site: PathBuf,
}

impl Upgrade {
    fn new(trial: &Path, site: &Path, name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("deskpaw-update-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::copy(trial.join("old/deskpaw.exe"), root.join("app/deskpaw.exe")).unwrap();
        Self { root, trial: trial.into(), site: site.into() }
    }
    fn exe(&self) -> PathBuf {
        self.root.join("app").join("deskpaw.exe")
    }
    fn state(&self, file: &str) -> PathBuf {
        self.root.join("app").join("deskpaw.update").join(file)
    }
    fn is_old(&self) -> bool {
        std::fs::read(self.exe()).unwrap() == std::fs::read(self.trial.join("old/deskpaw.exe")).unwrap()
    }
    /// 在服务器上放出一个版本。
    fn publish(&self, name: &str) {
        for file in std::fs::read_dir(self.trial.join(name)).unwrap().flatten() {
            std::fs::copy(file.path(), self.site.join(file.file_name())).unwrap();
        }
    }
    /// 直接下载好，省去等程序自己检查的时间。
    fn stage(&self, base_url: &str) {
        let key = std::env::var("DESKPAW_UPDATE_KEY").unwrap();
        let updater = Updater::new(Config {
            app: "deskpaw".into(),
            exe: self.exe(),
            current: Version(0, 1, 0),
            base_url: base_url.into(),
            public_key: cat_update::parse_public_key(&key).unwrap(),
            download_timeout: Duration::from_secs(60),
        })
        .unwrap();
        let http = WinHttp::new(Duration::from_secs(10));
        let Check::Available(update) = updater.check(&http).unwrap() else { panic!("服务器上没有新版本") };
        updater.download(&http, &update).unwrap();
    }
    fn start(&self) -> Child {
        run_file(&self.exe(), &self.root, &["--display", "layered"])
    }
    fn start_with_env(&self, envs: &[(&str, &str)]) -> Child {
        run_file_env(&self.exe(), &self.root, &["--display", "layered"], envs)
    }
    fn quit(self, own: &[[u8; 4]]) {
        assert!(run_file(&self.exe(), &self.root, &["--quit"]).wait().unwrap().success());
        assert_all_gone(own, "更新后退出");
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn app_log() -> String {
    std::fs::read_to_string(std::env::temp_dir().join("deskpaw.log")).unwrap_or_default()
}

/// 自动检查、下载，点提示重启；设置保留，箭头中途恢复，从不同时出现两只。
fn upgrades_when_the_balloon_is_clicked(trial: &Path, site: &Path, own: &[[u8; 4]]) {
    let run = Upgrade::new(trial, site, "good");
    run.publish("good");
    let settings = run.root.join("DeskPaw");
    let image = {
        let mut store = cat_settings::Store::open(&settings).unwrap();
        store
            .update(|s| {
                s.selected = "marmalade".into();
                s.size = 96.;
                s.outfits.insert(
                    "marmalade".into(),
                    serde_json::json!({"schema_version": 1, "head": {"item": "beanie", "colors": ["2F8F83"]}}),
                );
            })
            .unwrap();
        let source = run.root.join("pet.png");
        std::fs::write(&source, b"\x89PNG\r\n\x1a\ndeskpaw-update").unwrap();
        let image = store.import_image(&source).unwrap();
        store.add("自定义角色", serde_json::json!({"kind": "picture", "image": image})).unwrap();
        store.flush().unwrap();
        image
    };
    let autostart = TestAutostartKey::new("upgrade");
    let expected_cmd = format!("\"{}\" --background", run.exe().display());
    autostart.write_run(&expected_cmd);
    let mut old = run.start_with_env(&[("DESKPAW_AUTOSTART_NAME", &autostart.name)]);
    wait_for("旧版启动", 30, || overlay().is_some() && arrow() != own);
    wait_for("自动检查并下载", 60, || run.state("new.manifest").exists());
    assert!(run.is_old(), "重启之前不应替换");
    // 手动打开的旧版带着设置窗口，换新版时要一起关掉，新版也不再弹
    wait_studio_ready(&mut old, 1);
    assert!(old.try_wait().unwrap().is_none(), "不应自己重启");

    // 相当于点了托盘弹出的提示。旧版确认新版本正常后才退出
    let (mut most, mut restored) = (0, false);
    wait_for("升级并确认", 90, || {
        let shown = overlays();
        most = most.max(shown);
        restored |= shown == 0 && arrow() == own;
        if run.is_old() {
            if let Some(cat) = overlay() {
                let click = LPARAM(windows::Win32::UI::Shell::NIN_BALLOONUSERCLICK as isize);
                let _ = unsafe { PostMessageW(Some(cat), WM_APP + 1, WPARAM(0), click) };
            }
        }
        old.try_wait().unwrap().is_some_and(|status| {
            assert!(status.success(), "{status}\n{}", app_log());
            true
        })
    });
    assert_eq!(std::fs::read(run.exe()).unwrap(), std::fs::read(trial.join("good/deskpaw-0.2.0.exe")).unwrap());
    assert_eq!(most, 1, "同时出现了两只");
    assert!(restored, "重启期间没有恢复系统箭头");
    assert!(arrow() != own && overlays() == 1, "升级后没有正常显示");
    assert!(studio().is_none(), "更新后的重启弹出了设置窗口，或旧版的没有关掉");
    wait_for("只剩新程序和它的守护进程", 5, || copies() == 2);

    let store = cat_settings::Store::open(&settings).unwrap();
    assert_eq!((store.settings().selected.as_str(), store.settings().size), ("marmalade", 96.));
    assert!(store.settings().outfits.contains_key("marmalade"));
    assert_eq!(store.characters()[0].name, "自定义角色");
    assert_eq!(store.image(&image).unwrap(), b"\x89PNG\r\n\x1a\ndeskpaw-update");
    drop(store);
    assert_eq!(autostart.read_run().as_deref(), Some(expected_cmd.as_str()), "自动更新后开机启动登记应保持有效");
    assert_eq!(autostart.count_run_entries_for(&run.exe()), 1, "自动更新后不应出现两份开机启动项");
    run.quit(own);
}

/// 新版本有问题时，下次启动会先装上再自动换回旧版，并且不再安装。
fn returns_to_the_old_version(trial: &Path, site: &Path, base_url: &str, kind: &str, own: &[[u8; 4]]) {
    let run = Upgrade::new(trial, site, kind);
    let autostart = TestAutostartKey::new(&format!("rollback-{kind}"));
    let expected_cmd = format!("\"{}\" --background", run.exe().display());
    autostart.write_run(&expected_cmd);
    run.publish(kind);
    run.stage(base_url);
    let mut first = run.start_with_env(&[("DESKPAW_AUTOSTART_NAME", &autostart.name)]);
    wait_for(&format!("{kind}：换回旧版"), 90, || first.try_wait().unwrap().is_some());
    wait_for(&format!("{kind}：旧版重新启动"), 30, || overlays() == 1 && arrow() != own);
    assert!(run.is_old(), "{kind}：没有换回旧版\n{}", app_log());
    pump(Duration::from_secs(3));
    assert!(studio().is_none(), "{kind}：换回旧版后弹出了设置窗口");
    let state = std::fs::read_to_string(run.state("state.json")).unwrap();
    assert!(state.contains("0.9.0") && state.contains("\"pending\":null"), "{kind}：{state}");
    wait_for("只剩旧程序和它的守护进程", 5, || copies() == 2);
    assert_eq!(autostart.read_run().as_deref(), Some(expected_cmd.as_str()), "{kind}：换回旧版后开机启动登记应仍有效");
    assert_eq!(autostart.count_run_entries_for(&run.exe()), 1, "{kind}：换回旧版后不应出现两份开机启动项");
    run.quit(own);
}

/// 关闭自动更新后，过了检查时间也没有任何请求（软件与内容包都不联网）。
fn stays_offline_when_turned_off(trial: &Path, server: &server::Server, site: &Path, own: &[[u8; 4]]) {
    let run = Upgrade::new(trial, site, "off");
    clear_site(site);
    run.publish("good");
    run.publish("content");
    let mut store = cat_settings::Store::open(run.root.join("DeskPaw")).unwrap();
    store.update(|s| s.auto_update = false).unwrap();
    store.flush().unwrap();
    drop(store);
    let before = server.requests.lock().unwrap().len();
    let mut child = run.start();
    wait_for("启动", 30, || overlay().is_some() && arrow() != own);
    pump(Duration::from_secs(35)); // 启动 30 秒后本该检查
    assert_eq!(server.requests.lock().unwrap().len(), before, "关闭后仍然联网");
    assert!(child.try_wait().unwrap().is_none());
    run.quit(own);
}

fn clear_site(site: &Path) {
    for entry in std::fs::read_dir(site).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(entry.path());
    }
}

/// 读取进程工作集内存（KiB），供 Windows 启动对比日志使用。
fn working_set_kib(pid: u32) -> Option<u64> {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .ok()?;
    let line = String::from_utf8_lossy(&out.stdout);
    // CSV 列用 `","` 分隔，避免把内存数字里的千位逗号（如 `"45,400 K"`）误当成列分隔符。
    let mem = line.trim().rsplit("\",\"").next()?.trim_matches('"');
    let digits: String = mem.chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// 测量真实 Windows 桌面上从启动到首帧可见的耗时与常驻内存（取 3 次中位数）。
/// `expect_teal` 为真时断言首帧已直接显示青色扩展角色 `pack-cat`，未先闪出内置黑猫。
fn measure_windows_startup(
    exe_path: &Path,
    root: &Path,
    label: &str,
    selected: &str,
    expect_content: bool,
    expect_teal: bool,
    own: &[[u8; 4]],
) -> (Duration, u64) {
    let mut store = cat_settings::Store::open(root.join("DeskPaw")).unwrap();
    store
        .update(|s| {
            s.auto_update = false;
            s.open_settings_on_start = false;
            s.selected = selected.into();
        })
        .unwrap();
    store.flush().unwrap();
    drop(store);
    let mut times = Vec::new();
    let mut mems = Vec::new();
    for round in 0..3 {
        let launched = Instant::now();
        let mut child = run_file(exe_path, root, &["--display", "layered"]);
        let mut first_shot = None;
        wait_for("首帧可见", 30, || {
            assert_eq!(child.try_wait().unwrap(), None, "启动退出：{}", log_of(&child));
            let Some(cat) = overlay() else { return false };
            let shot = Shot::take(cat, &format!("startup-{label}-{round}"));
            let visible = shot.count(|p| p[0] < 240 || p[1] < 240 || p[2] < 240) > 500;
            if visible {
                first_shot = Some(shot);
            }
            visible
        });
        let first_frame = launched.elapsed();
        if expect_teal {
            // BGRA：青色 #4FA3A5 => B≈165, G≈163, R≈79；首帧即应可见，绝不先闪出黑猫。
            let shot = first_shot.as_ref().unwrap();
            let teal = shot.count(|p| p[0] > 120 && p[1] > 120 && p[2] < 120);
            assert!(teal > 300, "{label} 首帧未直接显示扩展角色（青色像素 {teal}）");
        }
        if expect_content {
            wait_log(&mut child, "已加载内容包 1.0.0", 1);
        } else {
            pump(Duration::from_millis(500));
        }
        let kib = working_set_kib(child.id()).unwrap_or(0);
        times.push(first_frame);
        mems.push(kib);
        assert!(run_file(exe_path, root, &["--quit"]).wait().unwrap().success());
        assert!(child.wait().unwrap().success());
        assert_all_gone(own, label);
    }
    times.sort();
    mems.sort();
    println!(
        "[Windows 启动测量] {label}: 首帧 {:?} (三次 {:?})，工作集 {} KiB (三次 {:?})",
        times[1], times, mems[1], mems
    );
    (times[1], mems[1])
}

/// Windows 完整内容包流程：手动点击检查更新安装新角色与新衣服，不重启直接选用并截屏，并对比有无包及选中扩展角色的启动表现。
fn installs_content_pack_without_restart(trial: &Path, site: &Path, own: &[[u8; 4]]) {
    let run = Upgrade::new(trial, site, "content");
    clear_site(site);
    let (base_ms, base_kib) = measure_windows_startup(&run.exe(), &run.root, "no-content", "midnight", false, false, own);

    // 仅发布内容包，不发布软件 update.manifest，同时验证软件 404 不算失败、内容包直接生效。
    run.publish("content");
    let settings_dir = run.root.join("DeskPaw");
    let mut store = cat_settings::Store::open(&settings_dir).unwrap();
    store
        .update(|s| {
            s.auto_update = false;
            s.open_settings_on_start = false;
            s.selected = "midnight".into();
        })
        .unwrap();
    store.flush().unwrap();
    drop(store);

    let mut child = run.start();
    let pid = child.id();
    wait_for("内容包测试启动", 30, || overlay().is_some() && arrow() != own);
    // The test executable lives under the real temporary directory. Closing its
    // unpack notice must not dismiss a later content offer or exit the pet.
    let unpack = || unsafe { FindWindowW(w!("DeskPawUnpack"), None) }
        .ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool());
    wait_for("临时目录解压提示", 15, || unpack().is_some());
    let hwnd = unpack().unwrap();
    let bounds = rect(hwnd);
    let x = (bounds.right - bounds.left) / 2;
    let y = (bounds.bottom - bounds.top) * 232 / 278;
    unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(((y << 16) | x) as isize)) }.unwrap();
    wait_for("关闭解压提示", 5, || unpack().is_none());
    assert_running(&mut child);
    open_studio();
    let initial = wait_studio_shown(&mut child, 1, "content-open");
    // 切到设置页并滚到底部「更新」一栏（角色/换装/动作/设置 四个顶栏标签，设置在 x=704）
    click_studio(704, 34);
    wait_for("切到设置页", 60, || differs(&studio_page("content-settings-top"), &initial) > 10);
    let top = studio_page("content-settings-top");
    let down = WPARAM(((-120 * 40i32) << 16) as u32 as usize);
    unsafe { PostMessageW(studio(), WM_MOUSEWHEEL, down, LPARAM(0)) }.unwrap();
    wait_for("滚到更新一栏", 60, || differs(&studio_page("content-before-check"), &top) > 2);
    Shot::take(studio().unwrap(), "content-before-check");

    click_studio(888, 310);
    let notice =
        || unsafe { FindWindowW(w!("DeskPawNotice"), None) }.ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool());
    wait_for("显示新内容提醒", 60, || notice().is_some());
    assert!(unpack().is_none());
    assert!(!run.root.join("app/deskpaw.content/a.pack").exists());
    let card = notice().unwrap();
    Shot::take(card, "content-offer");
    let r = rect(card);
    unsafe { SetCursorPos(r.left + 277 * (r.right - r.left) / 384, r.top + 232 * (r.bottom - r.top) / 278) }.unwrap();
    pump(Duration::from_millis(80));
    send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
    wait_for("内容包下载并安装", 60, || {
        assert_running(&mut child);
        let log = log_of(&child);
        run.root.join("app").join("deskpaw.content").join("a.pack").is_file()
            && log.contains("已加载内容包 1.0.0")
            && log.contains("14 组声音")
    });
    assert_eq!(child.id(), pid, "安装内容包不应重启进程");
    pump(Duration::from_millis(600));
    wait_for("显示更新结果", 20, || notice().is_some());
    let card = notice().unwrap();
    Shot::take(card, "content-installed");
    let r = rect(card);
    unsafe { SetCursorPos(r.left + 107 * (r.right - r.left) / 384, r.top + 232 * (r.bottom - r.top) / 278) }.unwrap();
    pump(Duration::from_millis(80));
    send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]);
    wait_for("关闭内容提醒", 20, || notice().is_none());
    Shot::take(studio().unwrap(), "content-after-check");

    // 不重启，切到角色页底部直接选中新角色 `pack-cat`
    let before_chars = studio_page("content-after-check");
    click_studio(368, 34);
    wait_for("切到角色页", 60, || differs(&studio_page("content-chars-top"), &before_chars) > 10);
    let chars_top = studio_page("content-chars-top");
    let scroll_chars = WPARAM(((-120 * 10i32) << 16) as u32 as usize);
    unsafe { PostMessageW(studio(), WM_MOUSEWHEEL, scroll_chars, LPARAM(0)) }.unwrap();
    wait_for("滚到角色页底部", 60, || differs(&studio_page("content-chars-bottom"), &chars_top) > 2);
    pump(Duration::from_millis(400));
    Shot::take(studio().unwrap(), "content-new-character");
    // 新增内容包角色位于内置角色末尾（按 5 列网格滚动到底部后落在最后一行第 builtins.len()%5 列，中心 y=560）
    let pack_x = 344 + (cat_core::builtins().len() % 5) as i32 * 121 + 54;
    click_studio(pack_x, 560);
    wait_for("不重启选中新角色", 15, || {
        std::fs::read_to_string(settings_dir.join("settings.json"))
            .is_ok_and(|s| s.contains("\"pack-cat\""))
    });

    // 不重启，切到换装页头饰标签，点「帽饰」分组后直接穿上新衣服 `pack-hat`（第 2 行第 4 列，中心 (761, 514)）
    let before_wardrobe = studio_page("content-chars-bottom");
    click_studio(480, 34);
    wait_for("切到换装页", 60, || differs(&studio_page("content-wardrobe-top"), &before_wardrobe) > 10);
    pump(Duration::from_millis(400));
    click_studio(514, 272);
    pump(Duration::from_millis(300));
    click_studio(761, 514);
    wait_for("不重启穿上新衣服", 15, || {
        std::fs::read_to_string(settings_dir.join("settings.json"))
            .is_ok_and(|s| s.contains("\"pack-hat\""))
    });
    pump(Duration::from_millis(500));
    Shot::take(studio().unwrap(), "content-new-garment");

    // 不重启，切到换装页「套装」标签 (856, 218)，一键穿上内容包新套装 `pack-set`（第 3 行第 1 列中心 (439, 545)）
    let before_sets = studio_page("content-new-garment");
    click_studio(856, 218);
    wait_for("切到套装标签", 60, || differs(&studio_page("content-sets-tab"), &before_sets) > 2);
    pump(Duration::from_millis(300));
    click_studio(439, 545);
    wait_for("不重启一键穿上新套装", 15, || {
        std::fs::read_to_string(settings_dir.join("settings.json"))
            .is_ok_and(|s| s.contains("\"pack-hat\"") && s.contains("\"cape\""))
    });
    pump(Duration::from_millis(400));
    Shot::take(studio().unwrap(), "content-new-set");

    // 不重启，切到动作页（顶栏第 3 个标签中心 (592, 34)），验证新动作 `pack-look` 立刻出现并可开关与「试一下」
    let before_actions = studio_page("content-new-set");
    click_studio(592, 34);
    wait_for("切到动作页", 60, || differs(&studio_page("content-actions"), &before_actions) > 10);
    pump(Duration::from_millis(400));
    Shot::take(studio().unwrap(), "content-new-move");
    // `pack-look` 归属安静分组第 4 张卡片（第 2 行第 1 列：x=344..532, y=416..586）
    // 开关命中区中心 (501, 532)
    click_studio(501, 532);
    wait_for("不重启关闭新动作写入设置", 15, || {
        std::fs::read_to_string(settings_dir.join("settings.json"))
            .is_ok_and(|s| s.contains("\"pack-look\""))
    });
    // 再次点击开关重新开启
    click_studio(501, 532);
    wait_for("不重启重新开启新动作", 15, || {
        std::fs::read_to_string(settings_dir.join("settings.json"))
            .is_ok_and(|s| !s.contains("\"pack-look\""))
    });
    // 点击「试一下」按钮中心 (485, 564) 立即播放新动作
    let before_try = studio_page("content-new-move-ready");
    click_studio(485, 564);
    wait_for("不重启点击新动作试一下播放", 15, || differs(&studio_page("content-new-move-playing"), &before_try) > 1);
    pump(Duration::from_millis(350));
    Shot::take(studio().unwrap(), "content-new-move-playing");

    // 不重启，滚到动作页底部，直接选用内容包新玩具 `pack-bell`（第 2 行第 1 列中心 (400, 578)）
    let before_toy_scroll = studio_page("content-new-move-playing");
    let scroll_toys = WPARAM(((-120 * 20i32) << 16) as u32 as usize);
    unsafe { PostMessageW(studio(), WM_MOUSEWHEEL, scroll_toys, LPARAM(0)) }.unwrap();
    wait_for("滚到动作页底部闲置玩具", 60, || differs(&studio_page("content-new-toy"), &before_toy_scroll) > 2);
    pump(Duration::from_millis(300));
    click_studio(400, 578);
    wait_for("不重启选中新玩具写入设置", 15, || {
        std::fs::read_to_string(settings_dir.join("settings.json"))
            .is_ok_and(|s| s.contains("\"pack-bell\""))
    });
    pump(Duration::from_millis(300));
    Shot::take(studio().unwrap(), "content-new-toy");

    // 不重启，切到设置页并滚到「脚印」一行（滚 3 行），直接选用内容包新脚印地面 `pack-sand`（第 5 张卡中心 (802, 517)）
    let before_tracks = studio_page("content-new-toy");
    click_studio(704, 34);
    wait_for("切回设置页检查脚印", 60, || differs(&studio_page("content-settings-tracks-top"), &before_tracks) > 10);
    let tracks_top = studio_page("content-settings-tracks-top");
    let scroll_tracks = WPARAM(((-120 * 3i32) << 16) as u32 as usize);
    unsafe { PostMessageW(studio(), WM_MOUSEWHEEL, scroll_tracks, LPARAM(0)) }.unwrap();
    wait_for("滚到设置页脚印一行", 60, || differs(&studio_page("content-new-track"), &tracks_top) > 2);
    pump(Duration::from_millis(300));
    click_studio(802, 517);
    wait_for("不重启选中新脚印地面写入设置", 15, || {
        std::fs::read_to_string(settings_dir.join("settings.json"))
            .is_ok_and(|s| s.contains("\"pack-sand\""))
    });
    pump(Duration::from_millis(300));
    Shot::take(studio().unwrap(), "content-new-track");

    assert_eq!(child.try_wait().unwrap(), None, "全流程中程序不应重启或退出");
    assert_follows(&mut child);
    click_studio(922, 34);
    wait_for("关闭设置窗口", 10, || studio().is_none());
    assert!(run_file(&run.exe(), &run.root, &["--quit"]).wait().unwrap().success());
    assert!(child.wait().unwrap().success());
    assert_all_gone(own, "内容包流程后退出");

    // 已安装内容包状态下复测：1) 仍用内置角色启动；2) 选中扩展角色 `pack-cat` 启动（首帧直接是青色扩展角色）。
    let (pack_ms, pack_kib) =
        measure_windows_startup(&run.exe(), &run.root, "with-content", "midnight", true, false, own);
    let (ext_ms, ext_kib) =
        measure_windows_startup(&run.exe(), &run.root, "with-content-pack-char", "pack-cat", true, true, own);
    println!(
        "[Windows 启动对比汇总] 无内容包(内置): {:?} / {} KiB | 有内容包(内置): {:?} / {} KiB | 有内容包(选中扩展角色): {:?} / {} KiB",
        base_ms, base_kib, pack_ms, pack_kib, ext_ms, ext_kib
    );
    let _ = std::fs::remove_dir_all(&run.root);
}

/// 需要先编译几个版本，步骤见 CI 的 `update` 作业。
#[test]
#[ignore = "会控制鼠标并替换系统箭头，且需要 DESKPAW_UPDATE_TRIAL"]
fn updates_on_a_real_desktop() {
    let _desktop = desktop();
    let trial = PathBuf::from(std::env::var_os("DESKPAW_UPDATE_TRIAL").expect("先设置 DESKPAW_UPDATE_TRIAL"));
    assert_eq!(copies(), 0, "请先退出正在运行的 DeskPaw");
    let own = arrow();
    let _cleanup = Cleanup;
    let site = std::env::temp_dir().join(format!("deskpaw-update-site-{}", std::process::id()));
    std::fs::create_dir_all(&site).unwrap();
    let server = server::Server::start(&site, 8765, server::Fault::None).unwrap();

    clear_site(&site);
    upgrades_when_the_balloon_is_clicked(&trial, &site, &own);
    clear_site(&site);
    returns_to_the_old_version(&trial, &site, &server.base_url, "crash", &own);
    clear_site(&site);
    returns_to_the_old_version(&trial, &site, &server.base_url, "wrong", &own);
    installs_content_pack_without_restart(&trial, &site, &own);
    stays_offline_when_turned_off(&trial, &server, &site, &own);
    // 程序发出的请求不含版本号和设备信息
    for request in server.requests.lock().unwrap().iter() {
        let line = |name: &str| request.lines().any(|l| l.to_ascii_lowercase().starts_with(name));
        assert!(request.starts_with("GET ") && !line("cookie:") && !line("authorization:"), "{request}");
        assert!(request.contains("updater"), "{request}");
    }
    let _ = std::fs::remove_dir_all(&site);
}

/// 穿着女仆套装启动：验证扩展管线在后台预热完成后可正常显示，并记录启动耗时。
fn maid_set_startup(own: &[[u8; 4]]) {
    let root = std::env::temp_dir().join(format!("deskpaw-maid-start-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let maid = cat_core::builtin_sets().into_iter().find(|s| s.id == "maid").expect("内置套装含女仆");
    {
        let mut store = cat_settings::Store::open(root.join("DeskPaw")).unwrap();
        store
            .update(|s| {
                s.auto_update = false;
                s.open_settings_on_start = false;
                s.outfits.insert("midnight".into(), maid.outfit.to_json());
            })
            .unwrap();
        store.flush().unwrap();
    }
    unsafe { SetCursorPos(200, 200) }.unwrap();
    let launched = Instant::now();
    let mut child = launch_in(&root, "wgpu", own);
    let start = Instant::now();
    wait_for("穿女仆装的猫出现在画面上", 30, || {
        overlay().is_some_and(|cat| Shot::take(cat, "maid-first").dark() > 0)
    });
    println!("wgpu(maid)：等了 {:?} 才看到猫，含进程启动和预热共 {:?}", start.elapsed(), launched.elapsed());
    for line in log_of(&child).lines().filter(|l| l.contains("后台设备和管线")) {
        println!("wgpu(maid)：{line}");
    }
    assert_follows(&mut child);
    // 只检查白色背景上的桌面宠物，排除设置窗口里的缩略图和动画造成的误判。
    let purple = |name| {
        Shot::take(overlay().unwrap(), name)
            .count(|&[b, g, r, _]| b > 65 && b > r.saturating_add(28) && b > g.saturating_add(32) && r < 95)
    };
    let before = purple("before-wizard");
    open_studio();
    let first = wait_studio_shown(&mut child, 1, "wizard-studio");
    click_studio(480, 34);
    wait_for("换装页", 60, || differs(&studio_page("wizard-wardrobe"), &first) > 10);
    let hats = studio_page("wizard-wardrobe");
    click_studio(856, 218);
    wait_for("套装页", 60, || differs(&studio_page("wizard-sets"), &hats) > 2);
    click_studio(630, 330);
    pump(Duration::from_millis(500));
    click_studio(922, 34);
    wait_for("关闭设置", 10, || studio().is_none());
    assert_follows(&mut child);
    wait_for("点击巫师套装后桌面宠物出现紫色", 15, || purple("after-wizard") > before + 120);
    assert!(exe_in(&root, &["--quit"]).wait().unwrap().success());
    assert!(child.wait().unwrap().success());
    assert_all_gone(own, "女仆套装启动后退出");
    let _ = std::fs::remove_dir_all(&root);
}

/// 各项检查放在同一个测试里依次进行。
#[test]
#[ignore = "会控制鼠标并替换系统箭头"]
fn works_on_a_real_desktop() {
    let _desktop = desktop();
    assert_eq!(copies(), 0, "请先退出正在运行的 DeskPaw");
    let own = arrow();
    let _cleanup = Cleanup;
    let backdrop = Backdrop::new();
    pump(Duration::from_millis(300));
    assert!(unsafe { IsWindowVisible(backdrop.0) }.as_bool());
    quiet_settings();

    migrates_legacy_settings_on_desktop(&own);
    takes_over_from_legacy_instance(&own);
    plays_back_and_logs(&own);
    footprint_cost(&own);
    check("wgpu", &own, backdrop.0);
    check("layered", &own, backdrop.0);
    maid_set_startup(&own);
    settings_window(&own);
    for display in ["wgpu", "layered"] {
        resizes_smoothly(display, &own);
    }
    custom_hotkeys(&own);
    quick_menus(&own);
    opens_settings_on_start(&own);
    autostart_on_desktop(&own);
    survives_faults(&own);

    // 新启动的程序接替旧的，且旧程序的守护进程不会撤掉新的圆点
    let mut first = launch("wgpu", &own);
    let mut second = exe(&["--display", "layered"]);
    assert!(first.wait().unwrap().success());
    wait_for("接替", 15, || overlay().is_some() && arrow() != own);
    pump(Duration::from_secs(1));
    assert!(arrow() != own, "接替后圆点被撤掉");
    assert_eq!(copies(), 2, "应只剩新程序和它的守护进程");
    assert!(exe(&["--quit"]).wait().unwrap().success());
    assert!(second.wait().unwrap().success());
    assert_all_gone(&own, "接替后退出");
}

/// Sample live layered windows while the real cursor drives the normal follow loop.
fn track_windows() -> Vec<HWND> {
    let mut out = Vec::new();
    while let Ok(w) = unsafe { FindWindowExW(None, out.last().copied(), w!("DeskPawTrack"), None) } {
        out.push(w);
        assert!(out.len() <= 320);
    }
    out
}

// 脚印先作为隐藏的置顶窗口创建，首次 below() 才同时显示并排到宠物下方。
// 先取已显示的候选，再一次枚举桌面顺序，避免逐个追踪正在移动或销毁的窗口。
fn top_visible_track() -> HWND {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        // EnumWindows 同步调用，列表在返回前始终有效。
        unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(hwnd);
        true.into()
    }
    let tracks = visible_tracks(track_windows(), |w| unsafe { IsWindowVisible(w) }.as_bool());
    let pet = overlay().unwrap();
    let mut order = Vec::<HWND>::new();
    unsafe { EnumWindows(Some(collect), LPARAM(&raw mut order as isize)) }.unwrap();
    check_track_order(&order, pet, &tracks)
}

fn visible_tracks(mut tracks: Vec<HWND>, visible: impl Fn(HWND) -> bool) -> Vec<HWND> {
    tracks.retain(|w| visible(*w));
    tracks
}

fn check_track_order(order: &[HWND], pet: HWND, tracks: &[HWND]) -> HWND {
    let pet_index = order.iter().position(|w| *w == pet).expect("visible pet");
    let index = order.iter().position(|w| tracks.contains(w)).expect("visible footprints");
    assert!(pet_index < index, "脚印排在宠物上方：pet={pet_index}, track={index}");
    order[index]
}

#[test]
fn hidden_stamp_above_pet_is_not_yet_a_visible_footprint() {
    let [hidden, pet, expired, shown] = [1usize, 2, 3, 4].map(|id| HWND(id as _));
    let tracks = visible_tracks(vec![hidden, expired, shown], |w| w != hidden);
    assert_eq!(check_track_order(&[hidden, pet, shown], pet, &tracks), shown);
}

#[test]
#[should_panic(expected = "脚印排在宠物上方")]
fn visible_stamp_above_pet_still_fails() {
    let [shown, pet, lower] = [1usize, 2, 3].map(|id| HWND(id as _));
    check_track_order(&[shown, pet, lower], pet, &[lower, shown]);
}

fn footprint_cost(own: &[[u8; 4]]) {
    use cat_settings::{Store, Track};
    for (label, style, seconds) in [("off", Track::Off, 0), ("default", Track::Wet, 4), ("long", Track::Wet, 30)] {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open(root.path().join("DeskPaw")).unwrap();
        store
            .update(|s| {
                s.auto_update = false;
                s.open_settings_on_start = false;
                s.track = style.clone();
                if seconds == 30 {
                    s.set_track_seconds(30);
                }
            })
            .unwrap();
        store.flush().unwrap();
        drop(store);
        let file = root.path().join("timing.txt");
        let child = exe_in(root.path(), &["--perf-log", file.to_str().unwrap()]);
        wait_for("计时窗口", 30, || overlay().is_some() && arrow() != own);
        let start = Instant::now();
        let mut peak = 0;
        let mut sample = 0;
        while start.elapsed().as_secs() < 33 {
            let t = start.elapsed().as_secs_f64();
            // Continuous 450 px/s circle, avoiding sudden repositioning.
            let (s, c) = (2.25 * t).sin_cos();
            unsafe { SetCursorPos(410 + (200. * c) as i32, 330 + (200. * s) as i32) }.unwrap();
            pump(Duration::from_millis(12));
            if start.elapsed().as_secs() > sample {
                sample += 1;
                peak = peak.max(track_windows().len());
            }
        }
        assert_eq!(peak == 0, style == Track::Off, "{label}: {peak}");
        if style != Track::Off {
            let w = top_visible_track();
            let flags = unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32;
            for bit in [WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_EX_LAYERED] {
                assert_ne!(flags & bit.0, 0);
            }
            let r = rect(w);
            let p = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            assert_ne!(unsafe { WindowFromPoint(p) }, w);
        }
        quit(child, own, label);
        assert!(track_windows().is_empty());
        let log = std::fs::read_to_string(file).unwrap();
        assert!(log.contains("帧间隔毫秒") && log.contains("CPU 占整机"));
        println!("footprints {label} peak={peak} software rendering\n{log}");
    }
}
