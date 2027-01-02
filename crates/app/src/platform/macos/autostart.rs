//! macOS 开机自动启动（用户级 LaunchAgent：`~/Library/LaunchAgents/<label>.plist`）。
//!
//! 开关状态以系统里的实际 LaunchAgent 登记与系统禁用表为准，不另存一份到设置文件；
//! 对 `AppTranslocation`、只读磁盘映像、`.update` 临时目录及系统「登录项」禁用状态均做安全处理。
use super::log;
use crate::autostart::{is_inside_update_dir, shorten_reason, AutostartState, ARG_BACKGROUND};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_LABEL: &str = "cat.lthero.deskpaw";

pub fn label() -> String {
    std::env::var("DESKPAW_AUTOSTART_NAME")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.contains(['/', '\\', '\0']))
        .unwrap_or_else(|| DEFAULT_LABEL.to_owned())
}

fn launch_agents_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or_else(|| "找不到用户主目录".to_owned())?;
    Ok(PathBuf::from(home).join("Library/LaunchAgents"))
}

fn plist_path_in(dir: &Path, label: &str) -> PathBuf {
    dir.join(format!("{label}.plist"))
}

/// 防止把 Gatekeeper 随机挂载的 `AppTranslocation` 路径、只读 `/Volumes/` 映像或 `.update` 临时文件写入自启动项。
pub fn validate_exe_for_autostart(exe: &Path) -> Result<(), String> {
    let raw = exe.to_string_lossy();
    if is_inside_update_dir(exe) {
        return Err("更新中暂不可修改".into());
    }
    if raw.contains("/AppTranslocation/") {
        return Err("请先将应用移至应用程序目录".into());
    }
    if raw.starts_with("/Volumes/") {
        return Err("请先将应用拖到本地磁盘".into());
    }
    if !exe.is_absolute() {
        return Err("程序路径无效".into());
    }
    Ok(())
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&apos;", "'")
        .replace("&quot;", "\"")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

/// 生成标准 LaunchAgent XML plist 内容。
pub fn render_plist(label: &str, exe: &Path) -> String {
    let label_esc = xml_escape(label);
    let exe_esc = xml_escape(&exe.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label_esc}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe_esc}</string>
        <string>{ARG_BACKGROUND}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#
    )
}

/// 从已存在的 LaunchAgent plist 中提取 `ProgramArguments` 首项（可执行文件路径）。
pub fn parse_plist_exe(xml: &str) -> Option<String> {
    let after_key = xml.split("<key>ProgramArguments</key>").nth(1)?;
    let array_body = after_key.split("<array>").nth(1)?.split("</array>").next()?;
    let first_str = array_body.split("<string>").nth(1)?.split("</string>").next()?;
    let decoded = xml_unescape(first_str.trim());
    (!decoded.is_empty()).then_some(decoded)
}

/// 解析 `launchctl print-disabled gui/<uid>` 输出，判断指定 `label` 是否被用户在「系统设置 → 登录项」中禁用。
pub fn parse_launchctl_disabled(output: &str, label: &str) -> bool {
    let quoted = format!("\"{label}\"");
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&quoted) {
            let rhs = rest.trim().strip_prefix("=>").map(str::trim).unwrap_or("");
            if rhs.eq_ignore_ascii_case("disabled") || rhs.eq_ignore_ascii_case("true") {
                return true;
            }
            if rhs.eq_ignore_ascii_case("enabled") || rhs.eq_ignore_ascii_case("false") {
                return false;
            }
        }
    }
    false
}

fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

fn query_disabled_by_system(label: &str) -> bool {
    let domain = format!("gui/{}", current_uid());
    let Ok(out) = Command::new("/bin/launchctl").args(["print-disabled", &domain]).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    parse_launchctl_disabled(&String::from_utf8_lossy(&out.stdout), label)
}

fn enable_in_launchctl(label: &str) -> Result<(), String> {
    let target = format!("gui/{}/{label}", current_uid());
    let out = Command::new("/bin/launchctl")
        .args(["enable", &target])
        .output()
        .map_err(|e| format!("无法调用 launchctl：{e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(shorten_reason(err.trim()))
    }
}

fn write_plist_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("plist.tmp");
    let mut file = File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

fn read_state_in(dir: &Path, label: &str, disabled_by_system: bool) -> AutostartState {
    let path = plist_path_in(dir, label);
    match fs::read_to_string(&path) {
        Ok(xml) if parse_plist_exe(&xml).is_some() => {
            if disabled_by_system {
                AutostartState::disabled_by_system()
            } else {
                AutostartState::on()
            }
        }
        Ok(_) => AutostartState::off(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => AutostartState::off(),
        Err(e) => AutostartState::off().with_error(format!("读取失败：{}", shorten_reason(&e.to_string()))),
    }
}

pub fn read_state() -> AutostartState {
    let Ok(dir) = launch_agents_dir() else {
        return AutostartState::off().with_error("找不到启动项目录");
    };
    let lbl = label();
    read_state_in(&dir, &lbl, query_disabled_by_system(&lbl))
}

pub fn set_enabled(enable: bool) -> AutostartState {
    let Ok(dir) = launch_agents_dir() else {
        return AutostartState::off().with_error("找不到启动项目录");
    };
    let lbl = label();
    let path = plist_path_in(&dir, &lbl);
    if enable {
        let exe = match super::exe() {
            Ok(p) => p,
            Err(e) => return read_state().with_error(format!("无法开启：{}", shorten_reason(&e.to_string()))),
        };
        if let Err(reason) = validate_exe_for_autostart(&exe) {
            return read_state().with_error(reason);
        }
        let xml = render_plist(&lbl, &exe);
        if let Err(why) = write_plist_atomic(&path, &xml) {
            return read_state().with_error(format!("无法开启：{}", shorten_reason(&why)));
        }
        if query_disabled_by_system(&lbl) {
            if let Err(why) = enable_in_launchctl(&lbl) {
                return read_state().with_error(format!("无法恢复：{why}"));
            }
        }
        read_state()
    } else {
        match fs::remove_file(&path) {
            Ok(()) => read_state(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => read_state(),
            Err(e) => read_state().with_error(format!("无法关闭：{}", shorten_reason(&e.to_string()))),
        }
    }
}

fn sync_moved_exe_in(dir: &Path, label: &str, exe: &Path, disabled_by_system: bool) -> Result<bool, String> {
    if validate_exe_for_autostart(exe).is_err() || disabled_by_system {
        return Ok(false);
    }
    let path = plist_path_in(dir, label);
    let xml = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let Some(existing) = parse_plist_exe(&xml) else {
        return Ok(false);
    };
    let expected = exe.to_string_lossy();
    if existing != expected {
        write_plist_atomic(&path, &render_plist(label, exe))?;
        return Ok(true);
    }
    Ok(false)
}

/// 启动后在后台线程静默核对 `.app` 路径，仅当已开启且未被系统禁用且路径变化时刷新 plist。
pub fn sync_moved_exe_async(exe: PathBuf) {
    let _ = std::thread::Builder::new().name("autostart-sync".into()).spawn(move || {
        let Ok(dir) = launch_agents_dir() else { return };
        let lbl = label();
        let disabled = query_disabled_by_system(&lbl);
        match sync_moved_exe_in(&dir, &lbl, &exe, disabled) {
            Ok(true) => log("开机自动启动路径已同步为当前应用位置"),
            Ok(false) => {}
            Err(why) => log(&format!("同步开机自动启动路径失败：{why}")),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_renders_escapes_and_parses_unicode_paths() {
        let exe = Path::new("/Applications/我的 & 桌爪/DeskPaw.app/Contents/MacOS/deskpaw");
        let xml = render_plist("cat.lthero.deskpaw.test", exe);
        assert!(xml.contains("<key>RunAtLoad</key>"));
        assert!(xml.contains("--background"));
        assert_eq!(parse_plist_exe(&xml).as_deref(), Some(exe.to_str().unwrap()));
    }

    #[test]
    fn parses_launchctl_disabled_table() {
        let sample = r#"
disabled services = {
    "com.apple.example" => disabled
    "cat.lthero.deskpaw" => disabled
    "cat.lthero.other" => enabled
}
"#;
        assert!(parse_launchctl_disabled(sample, "cat.lthero.deskpaw"));
        assert!(!parse_launchctl_disabled(sample, "cat.lthero.other"));
        assert!(!parse_launchctl_disabled(sample, "cat.lthero.missing"));
    }

    #[test]
    fn guards_translocation_readonly_and_syncs_moved_app() {
        assert!(validate_exe_for_autostart(Path::new("/private/var/folders/x/AppTranslocation/123/d/DeskPaw.app/Contents/MacOS/deskpaw")).is_err());
        assert!(validate_exe_for_autostart(Path::new("/Volumes/DeskPaw/DeskPaw.app/Contents/MacOS/deskpaw")).is_err());
        assert!(validate_exe_for_autostart(Path::new("/Applications/DeskPaw.update/old")).is_err());

        let dir = tempfile::tempdir().unwrap();
        let lbl = "cat.lthero.deskpaw.unit";
        let old_exe = Path::new("/Users/me/Desktop/DeskPaw.app/Contents/MacOS/deskpaw");
        let new_exe = Path::new("/Applications/DeskPaw.app/Contents/MacOS/deskpaw");

        // 未开启时不写 plist
        assert_eq!(sync_moved_exe_in(dir.path(), lbl, old_exe, false), Ok(false));
        assert_eq!(read_state_in(dir.path(), lbl, false), AutostartState::off());

        // 写入 plist 并验证读取
        write_plist_atomic(&plist_path_in(dir.path(), lbl), &render_plist(lbl, old_exe)).unwrap();
        assert_eq!(read_state_in(dir.path(), lbl, false), AutostartState::on());
        assert_eq!(read_state_in(dir.path(), lbl, true), AutostartState::disabled_by_system());

        // 被系统禁用时不私自改写
        assert_eq!(sync_moved_exe_in(dir.path(), lbl, new_exe, true), Ok(false));
        let xml = fs::read_to_string(plist_path_in(dir.path(), lbl)).unwrap();
        assert_eq!(parse_plist_exe(&xml).as_deref(), Some(old_exe.to_str().unwrap()));

        // 未禁用且路径变更时自动更新
        assert_eq!(sync_moved_exe_in(dir.path(), lbl, new_exe, false), Ok(true));
        let xml2 = fs::read_to_string(plist_path_in(dir.path(), lbl)).unwrap();
        assert_eq!(parse_plist_exe(&xml2).as_deref(), Some(new_exe.to_str().unwrap()));
    }
}
