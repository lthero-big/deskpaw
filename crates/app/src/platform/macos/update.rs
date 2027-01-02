//! macOS 软件更新启动交接、看护回滚与 7 类内容包后台监控。
//!
//! 换上新版本 `.app` 后，由旧进程先恢复光标并释放单实例锁，再用 `--updated` 拉起新版并看护；
//! 新版正常运行 10 秒后确认，失败/超时/版本不符则自动换回旧版 `.app` 并重启。
use super::{app_support_dir, exe, log, report, start_loop, Exit, Result, UNCONFIRMED};
use crate::options::Options;
use crate::update::{self, Timing, Updates};
use cat_update::{MacHttp, Startup, Updater, Version};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(PartialEq, Eq)]
pub enum Entry {
    /// 用户手动双击打开 `.app`。
    Manual,
    /// 开机自启或后台重启，不自动弹出设置窗口。
    Background,
    /// 刚换上新版 `.app`，等待 10 秒确认，由旧进程看护。
    Updated,
    /// 新版本启动失败，已换回旧版 `.app`。
    RolledBack(Version),
}

pub fn launch(options: Options, entry: Entry) -> Result<()> {
    let updating = entry == Entry::Updated;
    UNCONFIRMED.store(updating, Ordering::SeqCst);
    if !updating {
        if let Some(updater) = updater() {
            if installed(&updater) {
                return hand_over(&updater, options);
            }
        }
    }
    if start_loop(options, &entry)? == Exit::Update {
        if let Some(updater) = updater() {
            match updater.install() {
                Ok(_) => return hand_over(&updater, options),
                Err(error) => log(&format!("安装 macOS 更新失败：{error}")),
            }
        }
        // 未能换上新版，重新拉起当前版本
        let _ = spawn(options, &["--background"]);
    }
    Ok(())
}

fn updater() -> Option<Updater> {
    let created = update::updater(exe().ok()?)?;
    created.map_err(|e| log(&format!("无法使用自动更新：{e}"))).ok()
}

fn content_store(support_dir: &Path) -> Option<cat_update::content::Store> {
    let created = update::content_store_in(exe().ok()?, support_dir.join("content"))?;
    created.map_err(|e| log(&format!("无法使用内容包更新：{e}"))).ok()
}

fn installed(updater: &Updater) -> bool {
    match updater.recover() {
        Ok(Startup::AwaitingConfirm(_)) => return true,
        Ok(_) => {}
        Err(error) => {
            log(&format!("检查上次更新状态失败：{error}"));
            return false;
        }
    }
    if !wanted() || !matches!(updater.ready(), Ok(Some(_))) {
        return false;
    }
    updater.install().map_err(|e| log(&format!("安装更新失败：{e}"))).is_ok()
}

fn wanted() -> bool {
    let read = || {
        let dir = app_support_dir().ok()?;
        let path = dir.join("settings.json");
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).ok()?).ok()?.get("autoUpdate")?.as_bool()
    };
    read().unwrap_or(true)
}

fn hand_over(updater: &Updater, options: Options) -> Result<()> {
    match update::supervise(updater, || spawn(options, &["--updated"]), || false, log) {
        Ok(None) => {}
        Ok(Some(failed)) => {
            let _ = spawn(options, &["--rolled-back", &failed.to_string()]);
        }
        Err(error) => report(&format!("新版本启动失败，也没能换回旧版：{error}\n\n请重新下载：{}", update::page())),
    }
    Ok(())
}

fn spawn(options: Options, flags: &[&str]) -> std::io::Result<Child> {
    let exe = exe().map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut command = Command::new(exe);
    command.args(flags).args(options.args()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn()
}

/// 启动后台内容包加载与软件/内容更新检查（基于系统 `NSURLSession`）。
pub fn watch(auto: bool, support_dir: &Path) -> Updates {
    let Some(updater) = updater() else { return Updates::off() };
    let content = content_store(support_dir);
    let http = || Box::new(MacHttp::new(Duration::from_secs(30))) as Box<dyn cat_update::Http>;
    Updates::start_with_content(updater, content, http, auto, Timing::default(), log)
}

/// 用默认浏览器打开手动下载页面。
pub fn open_page() {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(update::page())) {
        let _ = NSWorkspace::sharedWorkspace().openURL(&url);
    }
}
