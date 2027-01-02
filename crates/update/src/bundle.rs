//! macOS `.app` 整包更新支持：识别应用包目录、纯 Rust 解包 `.tar.gz`（无外部 CLI 依赖）及原子目录替换。
use crate::{files, Error, Result};
use flate2::read::GzDecoder;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

/// 单个解包后 `.app` 的总大小上限（256 MiB），防止恶意压缩炸弹耗尽磁盘。
const MAX_EXTRACTED_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

/// 当可执行文件位于 `<Name>.app/Contents/MacOS/<exe>` 内时，返回 `<Name>.app` 目录路径。
pub fn bundle_root(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let name = app_dir.file_name()?.to_str()?;
    (name.ends_with(".app") && name.len() > 4).then(|| app_dir.to_path_buf())
}

/// 将验签后的 `.tar.gz` 解包到 `dest_app`（一个干净的新 `.app` 目录）。
/// 要求归档内所有条目都归属于同一个顶层 `*.app/` 目录，并严格拦截路径穿越和越界符号链接。
pub fn extract_app_bundle(archive: &Path, dest_app: &Path) -> Result<()> {
    if dest_app.exists() {
        fs::remove_dir_all(dest_app)?;
    }
    fs::create_dir_all(dest_app)?;

    let result = extract_inner(archive, dest_app);
    if result.is_err() {
        let _ = fs::remove_dir_all(dest_app);
    }
    result
}

fn extract_inner(archive: &Path, dest_app: &Path) -> Result<()> {
    let file = File::open(archive)?;
    let mut reader = GzDecoder::new(file);
    let mut header = [0u8; 512];
    let mut root_name: Option<String> = None;
    let mut pending_long_name: Option<String> = None;
    let mut pending_long_link: Option<String> = None;
    let mut total_bytes: u64 = 0;
    let mut entries: usize = 0;

    loop {
        if !read_block(&mut reader, &mut header)? {
            break;
        }
        if header.iter().all(|&b| b == 0) {
            break;
        }
        if !verify_tar_checksum(&header) {
            return Err(Error::Corrupt);
        }
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err(Error::Corrupt);
        }

        let size = parse_tar_octal(&header[124..136])?;
        let mode = parse_tar_octal(&header[100..108]).unwrap_or(0o644) as u32;
        let typeflag = header[156];
        let padded = ((size + 511) / 512) * 512;

        // 处理 GNU 长文件名/长链接名与 PAX 扩展头
        match typeflag {
            b'L' => {
                let data = read_exact_capped(&mut reader, size, 64 * 1024)?;
                skip_bytes(&mut reader, padded - size)?;
                pending_long_name = Some(trim_nul_utf8(&data)?);
                continue;
            }
            b'K' => {
                let data = read_exact_capped(&mut reader, size, 64 * 1024)?;
                skip_bytes(&mut reader, padded - size)?;
                pending_long_link = Some(trim_nul_utf8(&data)?);
                continue;
            }
            b'x' => {
                let data = read_exact_capped(&mut reader, size, 64 * 1024)?;
                skip_bytes(&mut reader, padded - size)?;
                parse_pax_records(&data, &mut pending_long_name, &mut pending_long_link);
                continue;
            }
            b'g' => {
                skip_bytes(&mut reader, padded)?;
                continue;
            }
            _ => {}
        }

        let raw_name = pending_long_name.take().unwrap_or_else(|| tar_entry_name(&header));
        let raw_link = pending_long_link.take().unwrap_or_else(|| trim_nul_lossy(&header[157..257]));

        let rel = strip_bundle_prefix(&raw_name, &mut root_name)?;
        let Some(rel) = rel else {
            // 归档顶层 `DeskPaw.app/` 目录本身
            skip_bytes(&mut reader, padded)?;
            continue;
        };
        let target = dest_app.join(&rel);

        match typeflag {
            b'5' => {
                fs::create_dir_all(&target)?;
                skip_bytes(&mut reader, padded)?;
            }
            0 | b'0' => {
                total_bytes = total_bytes.checked_add(size).ok_or(Error::Corrupt)?;
                if total_bytes > MAX_EXTRACTED_BYTES {
                    return Err(Error::Corrupt);
                }
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out = File::create(&target)?;
                let mut remaining = size;
                let mut buf = [0u8; 32 * 1024];
                while remaining > 0 {
                    let want = remaining.min(buf.len() as u64) as usize;
                    reader.read_exact(&mut buf[..want]).map_err(|_| Error::Corrupt)?;
                    out.write_all(&buf[..want])?;
                    remaining -= want as u64;
                }
                skip_bytes(&mut reader, padded - size)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let perm = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
                    out.set_permissions(fs::Permissions::from_mode(perm))?;
                }
                #[cfg(not(unix))]
                let _ = mode;
                out.sync_all()?;
            }
            b'2' => {
                // 符号链接目标必须保留在 `.app` 包内部，禁止指向外部路径
                validate_symlink_target(&rel, &raw_link)?;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                #[cfg(unix)]
                std::os::unix::fs::symlink(&raw_link, &target)?;
                #[cfg(not(unix))]
                return Err(Error::Corrupt);
                skip_bytes(&mut reader, padded)?;
            }
            _ => {
                // 拒绝设备节点、FIFO 等非常规条目
                return Err(Error::Corrupt);
            }
        }
    }

    if root_name.is_none() {
        return Err(Error::Corrupt);
    }
    Ok(())
}

fn read_block(reader: &mut impl Read, buf: &mut [u8; 512]) -> Result<bool> {
    let mut filled = 0;
    while filled < 512 {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(false);
                }
                return Err(Error::Corrupt);
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Error::Corrupt),
        }
    }
    Ok(true)
}

fn read_exact_capped(reader: &mut impl Read, size: u64, limit: u64) -> Result<Vec<u8>> {
    if size > limit {
        return Err(Error::Corrupt);
    }
    let mut buf = vec![0u8; size as usize];
    reader.read_exact(&mut buf).map_err(|_| Error::Corrupt)?;
    Ok(buf)
}

fn skip_bytes(reader: &mut impl Read, mut count: u64) -> Result<()> {
    let mut sink = [0u8; 4096];
    while count > 0 {
        let want = count.min(sink.len() as u64) as usize;
        reader.read_exact(&mut sink[..want]).map_err(|_| Error::Corrupt)?;
        count -= want as u64;
    }
    Ok(())
}

fn verify_tar_checksum(header: &[u8; 512]) -> bool {
    let Ok(expected) = parse_tar_octal(&header[148..156]) else {
        return false;
    };
    let mut unsigned_sum: u64 = 0;
    let mut signed_sum: i64 = 0;
    for (i, &b) in header.iter().enumerate() {
        let byte = if (148..156).contains(&i) { b' ' } else { b };
        unsigned_sum += u64::from(byte);
        signed_sum += i64::from(byte as i8);
    }
    unsigned_sum == expected || (signed_sum >= 0 && signed_sum as u64 == expected)
}

fn parse_tar_octal(field: &[u8]) -> Result<u64> {
    if field.first().copied() == Some(0x80) {
        let mut val = 0u64;
        for &b in &field[1..] {
            val = val.checked_shl(8).ok_or(Error::Corrupt)? | u64::from(b);
        }
        return Ok(val);
    }
    let text = std::str::from_utf8(field).map_err(|_| Error::Corrupt)?;
    let trimmed = text.trim_matches(|c| c == '\0' || c == ' ');
    if trimmed.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(trimmed, 8).map_err(|_| Error::Corrupt)
}

fn trim_nul_utf8(bytes: &[u8]) -> Result<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).map(str::to_owned).map_err(|_| Error::Corrupt)
}

fn trim_nul_lossy(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn tar_entry_name(header: &[u8; 512]) -> String {
    let name = trim_nul_lossy(&header[0..100]);
    let prefix = trim_nul_lossy(&header[345..500]);
    if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    }
}

fn parse_pax_records(data: &[u8], path: &mut Option<String>, linkpath: &mut Option<String>) {
    let mut rest = data;
    while !rest.is_empty() {
        let Some(sp) = rest.iter().position(|&b| b == b' ') else { break };
        let Ok(len) = std::str::from_utf8(&rest[..sp]).ok().and_then(|s| s.parse::<usize>().ok()).ok_or(()) else {
            break;
        };
        if len == 0 || len > rest.len() || sp + 1 >= len {
            break;
        }
        let rec = &rest[sp + 1..len];
        let rec = rec.strip_suffix(b"\n").unwrap_or(rec);
        if let Some(eq) = rec.iter().position(|&b| b == b'=') {
            let key = &rec[..eq];
            if let Ok(val) = std::str::from_utf8(&rec[eq + 1..]) {
                if key == b"path" {
                    *path = Some(val.to_owned());
                } else if key == b"linkpath" {
                    *linkpath = Some(val.to_owned());
                }
            }
        }
        rest = &rest[len..];
    }
}

/// 剥离顶层 `*.app/` 前缀并校验剩余相对路径安全无穿越。
fn strip_bundle_prefix(raw: &str, root_name: &mut Option<String>) -> Result<Option<PathBuf>> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(Error::Corrupt);
    }
    let mut comps = Path::new(raw).components().peekable();
    while matches!(comps.peek(), Some(Component::CurDir)) {
        comps.next();
    }
    let Some(Component::Normal(first)) = comps.next() else {
        return Err(Error::Corrupt);
    };
    let first_str = first.to_str().ok_or(Error::Corrupt)?;
    if !first_str.ends_with(".app") || first_str.len() <= 4 {
        return Err(Error::Corrupt);
    }
    match root_name {
        Some(expected) if expected != first_str => return Err(Error::Corrupt),
        None => *root_name = Some(first_str.to_owned()),
        _ => {}
    }
    let mut rel = PathBuf::new();
    for c in comps {
        match c {
            Component::Normal(seg) => rel.push(seg),
            Component::CurDir => {}
            _ => return Err(Error::Corrupt),
        }
    }
    if rel.as_os_str().is_empty() {
        Ok(None)
    } else {
        Ok(Some(rel))
    }
}

fn validate_symlink_target(link_rel: &Path, target: &str) -> Result<()> {
    if target.is_empty() || target.starts_with('/') || target.contains('\0') {
        return Err(Error::Corrupt);
    }
    let mut depth: isize = link_rel.parent().map_or(0, |p| p.components().count() as isize);
    for comp in Path::new(target).components() {
        match comp {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(Error::Corrupt);
                }
            }
            _ => return Err(Error::Corrupt),
        }
    }
    Ok(())
}

/// 原子目录替换：先将现有 `app` 移到 `backup`，再将 `new_app` 移到 `app`；失败时立刻恢复。
pub fn swap_dirs(new_app: &Path, app: &Path, backup: &Path) -> Result<()> {
    discard_dir(backup)?;
    if !app.exists() {
        files::rename(new_app, app)?;
        return Ok(());
    }
    files::rename(app, backup)?;
    if let Err(error) = files::rename(new_app, app) {
        let _ = files::rename(backup, app);
        return Err(error.into());
    }
    Ok(())
}

/// 删除目录；若因占用删不掉则改名为 `trash-N` 留到下次清理。
pub fn discard_dir(path: &Path) -> io::Result<()> {
    files::step();
    if !path.exists() {
        return Ok(());
    }
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            files::rename(path, &files::unused_trash(path.parent().unwrap()))
        }
        _ => Ok(()),
    }
}

/// 同时清理残留的旧文件与旧目录 `trash-*`。
pub fn empty_trash_dirs(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("trash-") {
            files::step();
            let path = entry.path();
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Check, Config, Http, Startup, Updater, Version};
    use ed25519_dalek::{Signer, SigningKey};
    use flate2::{write::GzEncoder, Compression};
    use sha2::{Digest, Sha256};
    use std::time::Duration;

    fn tar_header(name: &str, size: u64, mode: u32, typeflag: u8, linkname: &str) -> [u8; 512] {
        let mut h = [0u8; 512];
        let nb = name.as_bytes();
        h[..nb.len()].copy_from_slice(nb);
        let write_oct = |dst: &mut [u8], val: u64| {
            let s = format!("{val:0width$o}\0", width = dst.len() - 1);
            dst.copy_from_slice(s.as_bytes());
        };
        write_oct(&mut h[100..108], u64::from(mode));
        write_oct(&mut h[108..116], 0);
        write_oct(&mut h[116..124], 0);
        write_oct(&mut h[124..136], size);
        write_oct(&mut h[136..148], 0);
        h[148..156].fill(b' ');
        h[156] = typeflag;
        let lb = linkname.as_bytes();
        h[157..157 + lb.len()].copy_from_slice(lb);
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let sum: u64 = h.iter().map(|&b| u64::from(b)).sum();
        let chk = format!("{sum:06o}\0 ");
        h[148..156].copy_from_slice(chk.as_bytes());
        h
    }

    fn make_tgz(entries: &[(&str, u8, u32, &[u8], &str)]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        for &(name, typeflag, mode, data, link) in entries {
            enc.write_all(&tar_header(name, data.len() as u64, mode, typeflag, link)).unwrap();
            enc.write_all(data).unwrap();
            let rem = data.len() % 512;
            if rem != 0 {
                enc.write_all(&vec![0u8; 512 - rem]).unwrap();
            }
        }
        enc.write_all(&[0u8; 1024]).unwrap();
        enc.finish().unwrap()
    }

    struct MemHttp {
        files: Vec<(String, Vec<u8>)>,
    }

    impl Http for MemHttp {
        fn get(&self, url: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
            let name = url.rsplit('/').next().unwrap_or("");
            let Some((_, data)) = self.files.iter().find(|(k, _)| k == name) else {
                return Err(Error::Http(404));
            };
            for chunk in data.chunks(1024) {
                sink(chunk)?;
            }
            Ok(())
        }
    }

    #[test]
    fn detects_app_bundle_root() {
        let exe = Path::new("/Applications/DeskPaw.app/Contents/MacOS/deskpaw");
        assert_eq!(bundle_root(exe).as_deref(), Some(Path::new("/Applications/DeskPaw.app")));
        assert_eq!(bundle_root(Path::new("/usr/local/bin/deskpaw")), None);
        assert_eq!(bundle_root(Path::new("/Applications/DeskPaw.app/Contents/deskpaw")), None);
    }

    #[test]
    fn rejects_traversal_and_escaping_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let bad_path = make_tgz(&[("DeskPaw.app/../evil", b'0', 0o644, b"x", "")]);
        let p = dir.path().join("bad1.tar.gz");
        fs::write(&p, bad_path).unwrap();
        assert!(matches!(extract_app_bundle(&p, &dir.path().join("out.app")), Err(Error::Corrupt)));

        let bad_link = make_tgz(&[("DeskPaw.app/Contents/link", b'2', 0o777, b"", "../../etc/passwd")]);
        fs::write(&p, bad_link).unwrap();
        assert!(matches!(extract_app_bundle(&p, &dir.path().join("out.app")), Err(Error::Corrupt)));

        let non_app = make_tgz(&[("NotAnApp/Contents/MacOS/deskpaw", b'0', 0o755, b"bin", "")]);
        fs::write(&p, non_app).unwrap();
        assert!(matches!(extract_app_bundle(&p, &dir.path().join("out.app")), Err(Error::Corrupt)));
    }

    #[test]
    fn app_bundle_install_confirm_and_rollback_lifecycle() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("DeskPaw.app");
        let exe = app.join("Contents/MacOS/deskpaw");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"old-binary-v1").unwrap();
        fs::write(app.join("Contents/Info.plist"), b"v1-plist").unwrap();

        let archive = make_tgz(&[
            ("DeskPaw.app/", b'5', 0o755, b"", ""),
            ("DeskPaw.app/Contents/", b'5', 0o755, b"", ""),
            ("DeskPaw.app/Contents/MacOS/", b'5', 0o755, b"", ""),
            ("DeskPaw.app/Contents/Info.plist", b'0', 0o644, b"v2-plist", ""),
            ("DeskPaw.app/Contents/MacOS/deskpaw", b'0', 0o755, b"new-binary-v2", ""),
        ]);

        let key = SigningKey::from_bytes(&[7; 32]);
        let sha256 = files::hex(&Sha256::digest(&archive));
        let payload = serde_json::json!({
            "app": "deskpaw-macos-arm64",
            "version": "1.1.0",
            "file": "deskpaw-macos-arm64-1.1.0.tar.gz",
            "size": archive.len(),
            "sha256": sha256,
        })
        .to_string();
        let sig = files::hex(&key.sign(payload.as_bytes()).to_bytes());
        let manifest = format!("{sig}\n{payload}").into_bytes();

        let http = MemHttp {
            files: vec![
                (crate::MACOS_ARM64_MANIFEST.into(), manifest),
                ("deskpaw-macos-arm64-1.1.0.tar.gz".into(), archive),
            ],
        };

        let make_updater = |current: Version| {
            Updater::new(Config {
                app: "deskpaw-macos-arm64".into(),
                exe: exe.clone(),
                current,
                base_url: "https://example.test/releases/latest/download".into(),
                public_key: key.verifying_key().to_bytes(),
                download_timeout: Duration::from_secs(30),
            })
            .unwrap()
            .with_manifest(crate::MACOS_ARM64_MANIFEST)
        };

        // 1. 检查、下载、安装
        let u1 = make_updater(Version(1, 0, 0));
        let Check::Available(update) = u1.check(&http).unwrap() else { panic!("expected update") };
        u1.download(&http, &update).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"old-binary-v1");
        assert_eq!(u1.ready().unwrap(), Some(Version(1, 1, 0)));
        assert_eq!(u1.install().unwrap(), Version(1, 1, 0));
        assert_eq!(fs::read(&exe).unwrap(), b"new-binary-v2");
        assert_eq!(fs::read(app.join("Contents/Info.plist")).unwrap(), b"v2-plist");

        // 2. recover 应报告 AwaitingConfirm
        assert_eq!(u1.recover().unwrap(), Startup::AwaitingConfirm(Version(1, 1, 0)));

        // 3. 回滚恢复旧版 .app 并标记跳过 1.1.0
        assert_eq!(u1.rollback().unwrap(), Version(1, 1, 0));
        assert_eq!(fs::read(&exe).unwrap(), b"old-binary-v1");
        assert_eq!(fs::read(app.join("Contents/Info.plist")).unwrap(), b"v1-plist");
        assert!(matches!(u1.check(&http).unwrap(), Check::Skipped(Version(1, 1, 0))));

        // 4. 清理 state 后再试一次完整确认流程
        let _ = fs::remove_dir_all(app.with_extension("update"));
        let Check::Available(update2) = u1.check(&http).unwrap() else { panic!() };
        u1.download(&http, &update2).unwrap();
        u1.install().unwrap();
        let u2 = make_updater(Version(1, 1, 0));
        u2.confirm().unwrap();
        assert_eq!(u2.recover().unwrap(), Startup::Normal);
        assert!(!app.with_extension("update").join("old.app").exists());
    }
}
