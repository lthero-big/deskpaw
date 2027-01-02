//! macOS 启动前检测安装位置：若直接从 `.dmg` / 下载目录 / 临时隔离路径打开，弹窗提示移到「应用程序」。
use super::{exe, log};
use crate::macos_install::{self, InstallError, InstallSource};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle, NSApplication,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchDecision {
    /// 继续在当前进程启动 DeskPaw。
    Continue,
    /// 退出当前进程（用户选择退出，或已完成移动并拉起「应用程序」中的新版）。
    Exit,
}

/// 在手动启动主循环、获取单实例锁之前调用；已位于 `/Applications` 或 `~/Applications` 时静默放行。
pub fn check_before_launch(mtm: MainThreadMarker) -> LaunchDecision {
    if std::env::var_os("DESKPAW_QUIET").is_some() || std::env::var_os("DESKPAW_SKIP_MOVE_PROMPT").is_some() {
        return LaunchDecision::Continue;
    }
    let Ok(current_exe) = exe() else {
        return LaunchDecision::Continue;
    };
    let Some(bundle) = cat_update::bundle::bundle_root(&current_exe) else {
        return LaunchDecision::Continue;
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let source = macos_install::classify_bundle(&bundle, home.as_deref());
    if !source.needs_move_prompt() {
        return LaunchDecision::Continue;
    }

    let app = NSApplication::sharedApplication(mtm);
    app.activate();

    let (title, body) = macos_install::prompt_copy(source);
    loop {
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(&body));
        let _ = alert.addButtonWithTitle(ns_string!("移到应用程序"));
        let _ = alert.addButtonWithTitle(ns_string!("这次先直接用"));
        let _ = alert.addButtonWithTitle(ns_string!("退出"));

        let choice = alert.runModal();
        if choice == NSAlertSecondButtonReturn {
            return LaunchDecision::Continue;
        }
        if choice != NSAlertFirstButtonReturn {
            return LaunchDecision::Exit;
        }

        let apps_dir = Path::new("/Applications");
        let target = apps_dir.join(bundle.file_name().unwrap_or_default());
        let mut allow_replace = false;
        if target.exists() {
            let confirm = NSAlert::new(mtm);
            confirm.setAlertStyle(NSAlertStyle::Warning);
            confirm.setMessageText(ns_string!("「应用程序」中已有 DeskPaw"));
            confirm.setInformativeText(ns_string!(
                "替换后将使用当前版本覆盖「应用程序」中的旧版 DeskPaw.app，原有设置与内容包会保留。是否继续替换？"
            ));
            let _ = confirm.addButtonWithTitle(ns_string!("替换"));
            let _ = confirm.addButtonWithTitle(ns_string!("取消"));
            if confirm.runModal() != NSAlertFirstButtonReturn {
                continue;
            }
            allow_replace = true;
        }

        let remove_source = source == InstallSource::Downloads;
        match macos_install::install_app_bundle(&bundle, apps_dir, allow_replace, remove_source) {
            Ok(result) => {
                log(&format!("已将 DeskPaw 安装到 {}", result.target.display()));
                // 尽量清除隔离属性，避免从「应用程序」重启时再次触发 AppTranslocation。
                let _ = Command::new("/usr/bin/xattr")
                    .args(["-dr", "com.apple.quarantine"])
                    .arg(&result.target)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                if relaunch_installed(&result.target) {
                    return LaunchDecision::Exit;
                }
                let info = NSAlert::new(mtm);
                info.setAlertStyle(NSAlertStyle::Informational);
                info.setMessageText(ns_string!("已移到「应用程序」"));
                info.setInformativeText(ns_string!("DeskPaw 已复制到「应用程序」文件夹，请从「应用程序」中打开使用。"));
                let _ = info.addButtonWithTitle(ns_string!("好"));
                info.runModal();
                return LaunchDecision::Exit;
            }
            Err(InstallError::AlreadyExists(_)) => continue,
            Err(err) => {
                log(&format!("自动移到应用程序失败：{err}"));
                let guide = macos_install::failure_guide(&err.to_string());
                let fail = NSAlert::new(mtm);
                fail.setAlertStyle(NSAlertStyle::Warning);
                fail.setMessageText(ns_string!("未能移到「应用程序」"));
                fail.setInformativeText(&NSString::from_str(&guide));
                let _ = fail.addButtonWithTitle(ns_string!("这次先直接用"));
                let _ = fail.addButtonWithTitle(ns_string!("退出"));
                return if fail.runModal() == NSAlertFirstButtonReturn {
                    LaunchDecision::Continue
                } else {
                    LaunchDecision::Exit
                };
            }
        }
    }
}

fn relaunch_installed(app_bundle: &Path) -> bool {
    let opened = Command::new("/usr/bin/open")
        .arg("-n")
        .arg(app_bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if opened {
        return true;
    }
    let bin = app_bundle.join("Contents/MacOS/deskpaw");
    Command::new(bin).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}
