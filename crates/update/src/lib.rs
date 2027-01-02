//! 自动更新：检查、下载、校验、替换和换回旧版。用法见 `docs/update.md`。
//!
//! 所有工作文件都在程序旁边的 `<程序名>.update` 目录里，与程序同一个磁盘，替换只需改名。
//! 所有函数都会阻塞，请在后台线程调用。

pub mod bundle;
pub mod content;
mod error;
mod files;
#[cfg(target_os = "macos")]
mod macos_http;
mod manifest;
#[cfg(windows)]
mod winhttp;

pub use bundle::bundle_root;
pub use error::{Error, Result};
#[cfg(target_os = "macos")]
pub use macos_http::MacHttp;
pub use manifest::{parse_public_key, Version};
#[cfg(windows)]
pub use winhttp::WinHttp;

use ed25519_dalek::VerifyingKey;
use files::{digest, discard, step, swap, write_atomic};
use manifest::Manifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// 服务器上清单的文件名，由 `scripts/package-update.sh` 生成。
pub const MANIFEST: &str = "update.manifest";
/// macOS Apple Silicon 整包更新清单文件名，与 Windows `update.manifest` 隔离。
pub const MACOS_ARM64_MANIFEST: &str = "update-macos-arm64.manifest";
const MANIFEST_LIMIT: usize = 16 * 1024;
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(60);

/// 发一次匿名 GET 请求。Windows 上用 [`WinHttp`]，其他系统和测试可以自己实现。
pub trait Http {
    /// 跟随跳转，每收到一段内容就交给 `sink`，`sink` 出错时停止并返回该错误。
    /// 状态不是 200 时返回 [`Error::Http`]。
    fn get(&self, url: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>;
}

pub struct Config {
    /// 软件标识，必须与打包时的 `--app` 一致。
    pub app: String,
    /// 正在使用的程序文件。请在启动时取一次并保存，替换之后再取可能得到改名后的路径。
    pub exe: PathBuf,
    /// 正在运行的版本。
    pub current: Version,
    /// 清单和程序文件所在的网址，不含文件名。
    /// GitHub：`https://github.com/<用户>/<仓库>/releases/latest/download`。
    /// 必须是 https，只有本机测试地址可以用 http。
    pub base_url: String,
    pub public_key: [u8; 32],
    /// 下载程序文件的总时限。
    pub download_timeout: Duration,
}

/// 经过验签的新版本。
#[derive(Clone, Debug)]
pub struct Update {
    signed: Vec<u8>,
    manifest: Manifest,
}

impl Update {
    pub fn version(&self) -> Version {
        self.manifest.version
    }
    pub fn size(&self) -> u64 {
        self.manifest.size
    }
}

#[derive(Debug)]
pub enum Check {
    Available(Update),
    /// 服务器上的版本等于或低于当前版本。
    UpToDate,
    /// 这个版本曾经启动失败并被换回，不再安装。
    Skipped(Version),
    /// 已经换上这个版本，等待重启并确认。此时不会联网。
    AwaitingConfirm(Version),
}

/// `recover` 之后的状态。
#[derive(Debug, PartialEq, Eq)]
pub enum Startup {
    /// 没有未完成的更新，或中断的更新已经撤销。
    Normal,
    /// 已换上这个版本。正常运行后调用 `confirm`，启动失败则调用 `rollback`。
    AwaitingConfirm(Version),
    /// 上次换回旧版时中断，现已完成。程序文件是旧版。
    RolledBack { failed: Version },
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    skipped: Vec<Version>,
    pending: Option<Pending>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    to: Version,
    old_sha256: String,
    new_sha256: String,
    rolling_back: bool,
}

pub struct Updater {
    config: Config,
    key: VerifyingKey,
    dir: PathBuf,
    manifest_name: String,
    /// 若 `config.exe` 位于 macOS `<Name>.app/Contents/MacOS/<exe>` 内，则以整包 `.app` 方式替换与回滚。
    bundle: Option<PathBuf>,
}

impl Updater {
    pub fn new(config: Config) -> Result<Self> {
        let key = VerifyingKey::from_bytes(&config.public_key).map_err(|_| Error::BadConfig("公钥无效"))?;
        let local = ["http://127.0.0.1:", "http://localhost:"].iter().any(|p| config.base_url.starts_with(p));
        if !config.base_url.starts_with("https://") && !local {
            return Err(Error::BadConfig("下载地址必须是 https"));
        }
        if config.exe.file_name().is_none() || !config.exe.is_absolute() {
            return Err(Error::BadConfig("程序路径必须是绝对路径"));
        }
        let bundle = bundle::bundle_root(&config.exe);
        let dir = bundle.as_deref().unwrap_or(&config.exe).with_extension("update");
        Ok(Self { config, key, dir, manifest_name: MANIFEST.into(), bundle })
    }

    /// 指定远程清单文件名（例如 macOS 使用 `MACOS_ARM64_MANIFEST`）。
    pub fn with_manifest(mut self, name: impl Into<String>) -> Self {
        self.manifest_name = name.into();
        self
    }

    fn staged_file_name(&self) -> &'static str {
        if self.bundle.is_some() {
            "new.tar.gz"
        } else {
            "new.exe"
        }
    }

    fn exe_rel_in_bundle(&self) -> Option<PathBuf> {
        let app = self.bundle.as_deref()?;
        self.config.exe.strip_prefix(app).ok().map(Path::to_path_buf)
    }

    fn fetch_manifest(&self, http: &dyn Http, name: &str) -> Result<(Vec<u8>, Manifest)> {
        let mut signed = Vec::new();
        self.fetch(http, name, MANIFEST_TIMEOUT, &mut |chunk| {
            signed.extend_from_slice(chunk);
            if signed.len() > MANIFEST_LIMIT {
                return Err(Error::BadManifest("内容过长".into()));
            }
            Ok(())
        })?;
        let manifest = Manifest::verify(&signed, &self.key, &self.config.app)?;
        Ok((signed, manifest))
    }

    /// 查询是否有新版本。只发一个请求，不写磁盘。
    pub fn check(&self, http: &dyn Http) -> Result<Check> {
        let state = self.load()?;
        if let Some(pending) = state.pending {
            return Ok(Check::AwaitingConfirm(pending.to));
        }
        let (signed, manifest) = self.fetch_manifest(http, &self.manifest_name)?;
        Ok(if manifest.version <= self.config.current {
            Check::UpToDate
        } else if state.skipped.contains(&manifest.version) {
            Check::Skipped(manifest.version)
        } else {
            Check::Available(Update { signed, manifest })
        })
    }

    /// 下载并核对，不改动现有程序。已经下载好同一版本时直接返回，不联网。
    pub fn download(&self, http: &dyn Http, update: &Update) -> Result<()> {
        self.check_writable()?;
        let _lock = self.lock()?;
        if self.staged()?.is_some_and(|m| m.sha256 == update.manifest.sha256 && m.version == update.version()) {
            return Ok(());
        }
        self.discard_staged()?;
        let part = self.path("new.part");
        let result = self.download_to(&part, http, &update.manifest);
        if result.is_err() {
            let _ = discard(&part);
        }
        result?;
        files::rename(&part, &self.path(self.staged_file_name()))?;
        write_atomic(&self.path("new.manifest"), &update.signed)
    }

    fn download_to(&self, part: &Path, http: &dyn Http, manifest: &Manifest) -> Result<()> {
        step();
        let mut file = File::create(part)?;
        let (mut hash, mut size) = (Sha256::new(), 0);
        self.fetch(http, &manifest.file, self.config.download_timeout, &mut |chunk| {
            size += chunk.len() as u64;
            if size > manifest.size {
                return Err(Error::Corrupt);
            }
            hash.update(chunk);
            Ok(file.write_all(chunk)?)
        })?;
        if size < manifest.size {
            return Err(Error::Interrupted);
        }
        if files::hex(&hash.finalize()) != manifest.sha256 {
            return Err(Error::Corrupt);
        }
        #[cfg(unix)]
        if self.bundle.is_none() {
            file.set_permissions(fs::metadata(&self.config.exe)?.permissions())?;
        }
        Ok(file.sync_all()?)
    }

    /// 已下载好、可以安装的版本。重启程序后仍然有效。
    pub fn ready(&self) -> Result<Option<Version>> {
        Ok(self.staged()?.map(|m| m.version))
    }

    /// 用下载好的版本换下现有程序，返回新版本号。程序正在运行时也可以调用。
    ///
    /// 换完后需要重启才会用上新版本。旧文件保留到 `confirm`。
    pub fn install(&self) -> Result<Version> {
        self.check_writable()?;
        let _lock = self.lock()?;
        let mut state = self.load()?;
        // staged 会重新核对签名、版本、大小和内容，下载之后被改动的文件不会装上
        let manifest = self.staged()?.ok_or(Error::NothingToInstall)?;
        let exe = &self.config.exe;
        let (_, old_sha256) = digest(exe)?;
        if let Some(app_dir) = &self.bundle {
            let rel_exe = self.exe_rel_in_bundle().ok_or(Error::Corrupt)?;
            let staged_app = self.path("staged.app");
            bundle::extract_app_bundle(&self.path(self.staged_file_name()), &staged_app)?;
            let new_exe = staged_app.join(&rel_exe);
            if !new_exe.is_file() {
                let _ = bundle::discard_dir(&staged_app);
                return Err(Error::Corrupt);
            }
            let (_, new_sha256) = digest(&new_exe)?;
            state.pending = Some(Pending { to: manifest.version, old_sha256, new_sha256, rolling_back: false });
            self.save(&state)?;
            if let Err(error) = bundle::swap_dirs(&staged_app, app_dir, &self.path("old.app")) {
                let _ = bundle::discard_dir(&staged_app);
                if app_dir.exists() {
                    state.pending = None;
                    self.save(&state)?;
                }
                return Err(error);
            }
            let _ = discard(&self.path("new.manifest"));
            let _ = discard(&self.path(self.staged_file_name()));
            return Ok(manifest.version);
        }
        state.pending =
            Some(Pending { to: manifest.version, old_sha256, new_sha256: manifest.sha256, rolling_back: false });
        self.save(&state)?;
        if let Err(error) = swap(&self.path("new.exe"), exe, &self.path("old.exe")) {
            // 退不回去时保留记录，留给 recover 处理
            if exe.exists() {
                state.pending = None;
                self.save(&state)?;
            }
            return Err(error);
        }
        let _ = discard(&self.path("new.manifest"));
        Ok(manifest.version)
    }

    /// 处理上次没做完的更新。程序启动时、守护进程发现程序异常退出时，都应先调用它。
    ///
    /// 返回后程序路径上一定是完整的旧版或新版。没有更新过时不写磁盘。
    pub fn recover(&self) -> Result<Startup> {
        if !self.dir.exists() {
            return Ok(Startup::Normal);
        }
        let _lock = self.lock()?;
        let mut state = self.load()?;
        let (exe, old) = (&self.config.exe, self.path("old.exe"));
        if let Some(pending) = state.pending.clone() {
            if pending.rolling_back {
                return Ok(match self.finish_rollback(&mut state, &pending)? {
                    true => Startup::RolledBack { failed: pending.to },
                    false => Startup::Normal,
                });
            }
            if exe.exists() && digest(exe)?.1 == pending.new_sha256 {
                return Ok(Startup::AwaitingConfirm(pending.to));
            }
        }
        // 替换没有完成，或用户自己换了程序文件：留下现有的，没有就放回旧版
        if let Some(app_dir) = &self.bundle {
            let old_app = self.path("old.app");
            if !app_dir.exists() && old_app.exists() {
                files::rename(&old_app, app_dir)?;
            }
        } else if !exe.exists() && old.exists() {
            files::rename(&old, exe)?;
        }
        if state.pending.take().is_some() {
            self.save(&state)?;
        }
        self.clean();
        Ok(Startup::Normal)
    }

    /// 确认新版本启动成功，删除旧文件。没有待确认的更新时什么也不做。
    ///
    /// 必须由新版本调用。返回 [`Error::WrongVersion`] 说明新程序的版本号与发布的不一致，应当换回旧版，
    /// 否则会反复更新。
    pub fn confirm(&self) -> Result<()> {
        if !self.dir.exists() {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut state = self.load()?;
        let Some(pending) = state.pending.take() else { return Ok(()) };
        let running = self.config.current;
        if pending.to != running {
            return Err(Error::WrongVersion { expected: pending.to, running });
        }
        state.skipped.retain(|v| *v > running);
        self.save(&state)?;
        self.clean();
        Ok(())
    }

    /// 换回旧版，并记住不再安装这个新版本。返回被换下的版本号。
    ///
    /// 新版或旧版正在运行时都可以调用，换完后需要重启。
    pub fn rollback(&self) -> Result<Version> {
        if !self.dir.exists() {
            return Err(Error::NothingToRollBack);
        }
        let _lock = self.lock()?;
        let mut state = self.load()?;
        let Some(mut pending) = state.pending.clone() else { return Err(Error::NothingToRollBack) };
        let old_exe = if let Some(rel) = self.exe_rel_in_bundle() {
            self.path("old.app").join(rel)
        } else {
            self.path("old.exe")
        };
        if !pending.rolling_back {
            if !old_exe.exists() {
                return Err(Error::NothingToRollBack);
            }
            if digest(&old_exe)?.1 != pending.old_sha256 {
                return Err(Error::Corrupt);
            }
            pending.rolling_back = true;
            state.pending = Some(pending.clone());
            if !state.skipped.contains(&pending.to) {
                state.skipped.push(pending.to);
            }
            self.save(&state)?;
        }
        match self.finish_rollback(&mut state, &pending)? {
            true => Ok(pending.to),
            false => Err(Error::NothingToRollBack),
        }
    }

    /// 旧文件已经不在、而程序文件被用户换成别的时，保留现有程序并返回 `false`。
    fn finish_rollback(&self, state: &mut State, pending: &Pending) -> Result<bool> {
        let exe = &self.config.exe;
        let is_old = |path: &Path| Ok::<_, Error>(path.exists() && digest(path)?.1 == pending.old_sha256);
        let mut restored = is_old(exe)?;
        if let Some(app_dir) = &self.bundle {
            let old_app = self.path("old.app");
            let old_exe = old_app.join(self.exe_rel_in_bundle().ok_or(Error::Corrupt)?);
            if !restored && is_old(&old_exe)? {
                bundle::swap_dirs(&old_app, app_dir, &files::unused_trash(&self.dir))?;
                restored = true;
            }
            if !restored && !app_dir.exists() {
                return Err(Error::Corrupt);
            }
        } else {
            let old = self.path("old.exe");
            if !restored && is_old(&old)? {
                swap(&old, exe, &files::unused_trash(&self.dir))?;
                restored = true;
            }
            if !restored && !exe.exists() {
                return Err(Error::Corrupt);
            }
        }
        state.pending = None;
        self.save(state)?;
        self.clean();
        Ok(restored)
    }

    /// 能否自动更新。不能时返回 [`Error::NotWritable`]，应提示用户手动下载。
    pub fn check_writable(&self) -> Result<()> {
        let parent = self.bundle.as_deref().unwrap_or(&self.config.exe).parent().unwrap();
        let probe = parent.join(format!(".update-probe-{}", std::process::id()));
        let created = OpenOptions::new().write(true).create(true).truncate(true).open(&probe).map(drop);
        files::writable(created.and_then(|()| fs::remove_file(&probe)), parent)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn lock(&self) -> Result<File> {
        files::writable(fs::create_dir_all(&self.dir), &self.dir)?;
        let file = OpenOptions::new().write(true).create(true).truncate(false).open(self.path("lock"));
        let file = file.map_err(|e| files::writable(Err(e), &self.dir).unwrap_err())?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(Error::Busy),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    fn load(&self) -> Result<State> {
        match fs::read(self.path("state.json")) {
            // 记录总是整份写入，读不懂只可能是被外部改坏，按没有记录处理
            Ok(data) => Ok(serde_json::from_slice(&data).unwrap_or_default()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, state: &State) -> Result<()> {
        write_atomic(&self.path("state.json"), &serde_json::to_vec(state).unwrap())
    }

    fn fetch(
        &self,
        http: &dyn Http,
        file: &str,
        timeout: Duration,
        sink: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        let started = Instant::now();
        let url = format!("{}/{file}", self.config.base_url.trim_end_matches('/'));
        http.get(&url, &mut |chunk| {
            // 防止对方一点一点地发，永远不触发空闲超时
            if started.elapsed() > timeout {
                return Err(Error::Timeout);
            }
            sink(chunk)
        })
    }

    /// 核对已下载的文件。任何一项不符都当作没有下载。
    fn staged(&self) -> Result<Option<Manifest>> {
        let state = self.load()?;
        if let Some(pending) = state.pending {
            return Err(Error::AwaitingConfirm(pending.to));
        }
        let signed = match fs::read(self.path("new.manifest")) {
            Ok(signed) => signed,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let Ok(manifest) = Manifest::verify(&signed, &self.key, &self.config.app) else { return Ok(None) };
        if manifest.version <= self.config.current || state.skipped.contains(&manifest.version) {
            return Ok(None);
        }
        match digest(&self.path(self.staged_file_name())) {
            Ok(found) if found == (manifest.size, manifest.sha256.clone()) => Ok(Some(manifest)),
            Ok(_) => Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn discard_staged(&self) -> Result<()> {
        discard(&self.path("new.manifest"))?;
        Ok(discard(&self.path(self.staged_file_name()))?)
    }

    /// 删掉用不到的文件。删不掉的（例如旧程序还在运行）留到下次。
    fn clean(&self) {
        let _ = discard(&self.path("old.exe"));
        let _ = bundle::discard_dir(&self.path("old.app"));
        let _ = bundle::discard_dir(&self.path("staged.app"));
        let _ = discard(&self.path("new.part"));
        if matches!(self.staged(), Ok(None)) {
            let _ = self.discard_staged();
        }
        files::empty_trash(&self.dir);
        bundle::empty_trash_dirs(&self.dir);
    }
}

#[cfg(test)]
mod tests;
