//! 自动更新的接入：何时检查、把结果告诉主循环，以及看护刚换上的新版本。
//! 下载、验签和替换在 `cat-update`，说明见 `docs/update.md` 和 `docs/content.md`。
use cat_update::content::{self, Catalog, Store as ContentStore};
use cat_update::{Check, Config, Error, Http, Updater, Version};
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 正式的下载地址。仓库改名或搬家时只改这里。
const OFFICIAL_URL: &str = "https://github.com/lthero-big/deskpaw/releases/latest/download";
/// 正式签名密钥的公钥，`scripts/package-update.sh --public-key` 的输出。
/// 已发布的程序只认它，换掉后旧版本就收不到更新。
const OFFICIAL_KEY: &str = "afbceaf1e02ec603c6fd26855544bc8a1eb2063160a20aa799fd187fb880b1a2";

/// 编译时可用环境变量改写，供本地测试。
const BASE_URL: &str = match option_env!("DESKPAW_UPDATE_URL") {
    Some(url) => url,
    None => OFFICIAL_URL,
};
/// 内容包下载地址，编译时可用环境变量改写，供本地测试。
const CONTENT_URL: &str = match option_env!("DESKPAW_CONTENT_URL") {
    Some(url) => url,
    None => content::URL,
};
/// 编译时可用环境变量改写，供本地测试；改写为空时没有更新功能，也不联网。
const PUBLIC_KEY: &str = match option_env!("DESKPAW_UPDATE_KEY") {
    Some(key) => key,
    None => OFFICIAL_KEY,
};
/// 本程序的版本号，打包时的 `--version` 必须与它相同。
pub const VERSION: &str = env!("DESKPAW_VERSION");

/// 新版本运行这么久才算启动成功。
pub const HEALTHY_AFTER: Duration = Duration::from_secs(10);
/// 新版本最多用这么久确认，超过就换回旧版。慢电脑上第一帧可能要好几秒。
const CONFIRM_LIMIT: Duration = Duration::from_secs(90);
const POLL: Duration = Duration::from_millis(200);
/// 存档用到扩展角色或扩展服装时，首帧显示前最多等待后台加载内容包的时间。
pub const CONTENT_STARTUP_WAIT: Duration = Duration::from_millis(500);

/// 公钥被改写为空时返回 `None`。
pub fn updater(exe: PathBuf) -> Option<Result<Updater, Error>> {
    if PUBLIC_KEY.is_empty() {
        return None;
    }
    let config = || {
        let is_macos_bundle = cfg!(target_os = "macos") && cat_update::bundle_root(&exe).is_some();
        let app = if is_macos_bundle { "deskpaw-macos-arm64" } else { "deskpaw" };
        let updater = Updater::new(Config {
            app: app.into(),
            exe,
            current: VERSION.parse().map_err(|_| Error::BadConfig("版本号应为 x.y.z"))?,
            base_url: BASE_URL.into(),
            public_key: cat_update::parse_public_key(PUBLIC_KEY).ok_or(Error::BadConfig("公钥无效"))?,
            download_timeout: Duration::from_secs(1800),
        })?;
        Ok(if is_macos_bundle {
            updater.with_manifest(cat_update::MACOS_ARM64_MANIFEST)
        } else {
            updater
        })
    };
    Some(config())
}

/// 衣服与动物内容包存储。公钥被改写为空时返回 `None`。
pub fn content_store(exe: PathBuf) -> Option<Result<ContentStore, Error>> {
    if PUBLIC_KEY.is_empty() {
        return None;
    }
    let config = || {
        Ok(Config {
            app: "deskpaw-content".into(),
            exe,
            current: VERSION.parse().map_err(|_| Error::BadConfig("版本号应为 x.y.z"))?,
            base_url: CONTENT_URL.into(),
            public_key: cat_update::parse_public_key(PUBLIC_KEY).ok_or(Error::BadConfig("公钥无效"))?,
            download_timeout: Duration::from_secs(300),
        })
    };
    Some(config().and_then(|c| ContentStore::new(c, content::BUILTIN)))
}

/// 指定内容包目录的存储（macOS 放在 `~/Library/Application Support/DeskPaw/content`，避免破坏 `.app` 签名）。
#[cfg(any(target_os = "macos", test))]
pub fn content_store_in(exe: PathBuf, dir: PathBuf) -> Option<Result<ContentStore, Error>> {
    if PUBLIC_KEY.is_empty() {
        return None;
    }
    let config = || {
        Ok(Config {
            app: "deskpaw-content".into(),
            exe,
            current: VERSION.parse().map_err(|_| Error::BadConfig("版本号应为 x.y.z"))?,
            base_url: CONTENT_URL.into(),
            public_key: cat_update::parse_public_key(PUBLIC_KEY).ok_or(Error::BadConfig("公钥无效"))?,
            download_timeout: Duration::from_secs(300),
        })
    };
    Some(config().and_then(|c| ContentStore::new_in(c, dir, content::BUILTIN)))
}

/// 手动下载的网页。
pub fn page() -> &'static str {
    BASE_URL.strip_suffix("/download").unwrap_or(BASE_URL)
}

#[derive(Clone, Copy)]
pub struct Timing {
    /// 启动后多久第一次检查。
    pub first: Duration,
    pub every: Duration,
    /// 检查或下载失败后多久再试。
    pub retry: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        let hours = |n: u64| Duration::from_secs(n * 3600);
        Self { first: Duration::from_secs(30), every: hours(24), retry: hours(1) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// 没有更新功能。
    Off,
    Idle,
    Checking,
    Downloading(Version),
    /// 已下载并核对，重启即可换上。
    Ready(Version),
    UpToDate,
    /// GitHub 尚未发布过正式版（404），不属于检查失败。
    NoRelease,
    /// 曾经启动失败，不再安装。
    Skipped(Version),
    /// 程序所在目录不可写，只能手动下载。
    Manual(Version),
    Failed(String),
    /// 刚换上的新版本已确认。
    Updated(Version),
    /// 新程序的版本号不对，应当退出，由旧版本换回。
    Broken(String),
}

impl Status {
    /// 值得弹出的提示。自动检查没有结果或失败时保持安静。
    fn notice(&self, manual: bool) -> Option<String> {
        Some(match self {
            Self::Ready(v) => format!("新版本 {v} 已就绪，点此重启"),
            Self::Manual(v) => format!("新版本 {v}：程序所在文件夹不可写，点此手动下载"),
            Self::Updated(v) => format!("已更新到 {v}"),
            Self::UpToDate if manual => format!("已是最新版本 {VERSION}"),
            Self::NoRelease if manual => "还没有发布正式版".into(),
            Self::Skipped(v) if manual => format!("新版本 {v} 曾经启动失败，已跳过"),
            Self::Failed(why) if manual => format!("检查更新失败：{why}"),
            _ => return None,
        })
    }

    /// 真正失败时的简短原因，供设置页直接显示。
    pub fn short_reason(&self) -> Option<String> {
        let Self::Failed(why) = self else { return None };
        shorten_reason(why)
    }

    /// 设置页「软件」一行的状态文字和色调。
    pub fn row_label(&self) -> (String, Tone) {
        match self {
            Self::Off => ("此版本不支持".into(), Tone::Muted),
            Self::Idle => ("未检查".into(), Tone::Muted),
            Self::Checking => ("正在检查…".into(), Tone::Muted),
            Self::Downloading(v) => (format!("正在下载 {v}…"), Tone::Normal),
            Self::Ready(v) => (format!("新版本 {v} 已就绪"), Tone::Normal),
            Self::Manual(v) => (format!("新版本 {v} 需手动下载"), Tone::Normal),
            Self::UpToDate => ("已是最新".into(), Tone::Muted),
            Self::NoRelease => ("还没有发布正式版".into(), Tone::Muted),
            Self::Skipped(v) => (format!("已跳过 {v}"), Tone::Muted),
            Self::Updated(v) => (format!("已更新到 {v}"), Tone::Ok),
            Self::Failed(_) => {
                let why = self.short_reason().unwrap_or_else(|| "未知错误".into());
                (format!("失败：{why}"), Tone::Error)
            }
            Self::Broken(_) => ("新版本校验失败".into(), Tone::Error),
        }
    }
}

fn shorten_reason(why: &str) -> Option<String> {
    let line = why.lines().next().unwrap_or(why).trim();
    let mut out = String::new();
    for (i, ch) in line.chars().enumerate() {
        if i == 28 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    (!out.is_empty()).then_some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Normal,
    Ok,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContentStatus {
    Available(Arc<content::Offer>),
    Downloading(u8),
    Cancelled,
    /// 没有更新功能。
    Off,
    Idle,
    Checking,
    /// 尚未发布过内容包（404），不算失败。
    NoRelease,
    UpToDate,
    /// 内容包要求的最低软件版本高于当前程序。
    RequiresSoftware(Version),
    /// 新内容包已下载并生效。
    Updated(Version),
    /// 内容目录不可写，无法安装，不再反复下载。
    NotWritable,
    Failed(String),
}

impl ContentStatus {
    pub fn action(&self) -> Option<&'static str> {
        Some(match self {
            Self::Available(_) => "更新内容",
            Self::Downloading(_) => "取消",
            Self::Failed(_) | Self::NotWritable => "重试",
            Self::Cancelled => "重新下载",
            Self::Updated(_) => "查看新内容",
            _ => return None,
        })
    }
    pub fn short_reason(&self) -> Option<String> {
        let Self::Failed(why) = self else { return None };
        shorten_reason(why)
    }

    /// 设置页「衣服与动物」一行的状态文字和色调。
    pub fn row_label(&self) -> (String, Tone) {
        match self {
            Self::Off => ("此版本不支持".into(), Tone::Muted),
            Self::Idle => ("未检查".into(), Tone::Muted),
            Self::Checking => ("正在检查…".into(), Tone::Muted),
            Self::Available(o) => (format!("{}，约 {} KB", o.summary, o.size.div_ceil(1024)), Tone::Normal),
            Self::Downloading(p) => (format!("正在下载 {p}%"), Tone::Normal),
            Self::Cancelled => ("已取消，原有内容仍可使用".into(), Tone::Muted),
            Self::NoRelease => ("暂无新内容".into(), Tone::Muted),
            Self::UpToDate => ("已是最新".into(), Tone::Muted),
            Self::RequiresSoftware(v) => (format!("先更新软件才能用新内容（需 {v}）"), Tone::Normal),
            Self::Updated(v) => (format!("已更新到 {v}，已生效"), Tone::Ok),
            Self::NotWritable => ("文件夹不可写，无法安装".into(), Tone::Error),
            Self::Failed(_) => {
                let why = self.short_reason().unwrap_or_else(|| "未知错误".into());
                (format!("失败：{why}"), Tone::Error)
            }
        }
    }
}

/// 设置页「更新」一栏需要展示的软件与内容包快照。
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateInfo {
    pub software: Status,
    pub content: ContentStatus,
    pub content_version: Version,
}

impl UpdateInfo {
    pub fn off() -> Self {
        Self { software: Status::Off, content: ContentStatus::Off, content_version: content::BUILTIN }
    }

    /// 任一项启用更新功能时，自动更新开关和检查入口才有效。
    pub fn enabled(&self) -> bool {
        self.software != Status::Off || self.content != ContentStatus::Off
    }

    /// 共用按钮的文字、是否可点击，以及点击后是否执行重启安装。
    pub fn button(&self) -> (String, bool, bool) {
        if !self.enabled() {
            return ("此版本不支持".into(), false, false);
        }
        if let Status::Downloading(v) = self.software {
            return (format!("正在下载 {v}…"), false, false);
        }
        if self.software == Status::Checking || self.content == ContentStatus::Checking {
            return ("正在检查…".into(), false, false);
        }
        match self.software {
            Status::Ready(v) => (format!("重启更新 {v}"), true, true),
            Status::Manual(_) => ("手动下载…".into(), true, false),
            _ => ("检查更新".into(), true, false),
        }
    }
}

enum Ask {
    Download(Option<Arc<content::Offer>>),
    Seen(Version),
    Check,
    /// 开关变了，重新计算等多久。
    Auto,
    Confirm,
}

enum News {
    Offer(Arc<content::Offer>, bool),
    Software(Status, bool),
    Content(ContentStatus, bool),
    /// 启动时后台首次加载内容包的结果；没有可用包或加载失败也会发送 `None`。
    InitialLoad(Option<Arc<Catalog>>),
    Catalog {
        catalog: Arc<Catalog>,
        version: Version,
    },
    Summary(String),
}

/// 主循环这一侧。所有方法都立即返回，联网和读写磁盘都在后台线程。
pub struct Updates {
    ask: Option<Sender<Ask>>,
    news: Receiver<News>,
    auto: Arc<AtomicBool>,
    automatic: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    pub offer: Option<Arc<content::Offer>>,
    pub show_card: bool,
    seen: Option<Version>,
    status: Status,
    content: ContentStatus,
    content_version: Version,
    pending_catalog: Option<Arc<Catalog>>,
    initial_load_done: bool,
    /// 已经提示过要手动下载的版本，避免每天提示一次。
    told: Option<Version>,
    /// 已经提示过需要更新软件的内容包最低版本。
    told_requires: Option<Version>,
    /// 已经提示过内容目录不可写。
    told_content_unwritable: bool,
}

impl Updates {
    pub fn off() -> Self {
        Self {
            ask: None,
            news: channel().1,
            auto: Default::default(),
            automatic: Default::default(),
            cancel: Default::default(),
            offer: None,
            show_card: false,
            seen: None,
            status: Status::Off,
            content: ContentStatus::Off,
            content_version: content::BUILTIN,
            pending_catalog: None,
            initial_load_done: true,
            told: None,
            told_requires: None,
            told_content_unwritable: false,
        }
    }

    /// `http` 在后台线程里调用。
    #[cfg(test)]
    pub fn start(
        updater: Updater,
        http: impl FnOnce() -> Box<dyn Http> + Send + 'static,
        auto: bool,
        timing: Timing,
        log: fn(&str),
    ) -> Self {
        Self::start_with_content(updater, None, http, auto, timing, log)
    }

    /// 同时管理软件更新与衣服/动物内容包，启动时在后台加载已安装的内容快照。
    pub fn start_with_content(
        updater: Updater,
        content: Option<ContentStore>,
        http: impl FnOnce() -> Box<dyn Http> + Send + 'static,
        auto: bool,
        timing: Timing,
        log: fn(&str),
    ) -> Self {
        let (ask, asked) = channel();
        let (tell, news) = channel();
        let auto = Arc::new(AtomicBool::new(auto));
        let flag = auto.clone();
        let automatic = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let (download, stop) = (automatic.clone(), cancel.clone());
        let has_content = content.is_some();
        let content_initial = if has_content { ContentStatus::Idle } else { ContentStatus::Off };
        std::thread::spawn(move || {
            Worker { updater, content, http: http(), auto: flag, automatic: download, cancel: stop, tell, timing, log }
                .run(&asked)
        });
        Self {
            ask: Some(ask),
            news,
            auto,
            automatic,
            cancel,
            offer: None,
            show_card: false,
            seen: None,
            status: Status::Idle,
            content: content_initial,
            content_version: content::BUILTIN,
            pending_catalog: None,
            initial_load_done: !has_content,
            told: None,
            told_requires: None,
            told_content_unwritable: false,
        }
    }

    fn ask(&self, ask: Ask) {
        if let Some(sender) = &self.ask {
            let _ = sender.send(ask);
        }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn content_status(&self) -> &ContentStatus {
        &self.content
    }

    #[cfg(test)]
    pub fn content_version(&self) -> Version {
        self.content_version
    }

    pub fn info(&self) -> UpdateInfo {
        UpdateInfo {
            software: self.status.clone(),
            content: self.content.clone(),
            content_version: self.content_version,
        }
    }

    /// 启动时后台首次加载内容包是否已经结束（无论有没有可用包）。
    pub fn initial_load_done(&self) -> bool {
        self.initial_load_done
    }

    /// 取出后台新加载或新安装好的目录。
    pub fn take_catalog(&mut self) -> Option<Arc<Catalog>> {
        self.pending_catalog.take()
    }

    pub fn auto_content(&self, on: bool) {
        self.automatic.store(on, Ordering::SeqCst);
    }
    pub fn shown(&mut self) {
        if let Some(o) = &self.offer {
            if self.seen.replace(o.version) != Some(o.version) {
                self.ask(Ask::Seen(o.version))
            }
        }
    }
    pub fn content_action(&mut self) {
        match self.content {
            ContentStatus::Downloading(_) => self.cancel.store(true, Ordering::SeqCst),
            ContentStatus::Available(_)
            | ContentStatus::Failed(_)
            | ContentStatus::Cancelled
            | ContentStatus::NotWritable => {
                self.cancel.store(false, Ordering::SeqCst);
                self.show_card = true;
                self.content = ContentStatus::Checking;
                self.ask(Ask::Download(self.offer.clone()));
            }
            _ => {}
        }
    }
    /// 手动检查，关闭自动更新时也有效。
    pub fn check(&self) {
        self.ask(Ask::Check);
    }

    /// 关闭后，正在进行的自动检查和下载也会停下。
    pub fn set_auto(&self, on: bool) {
        self.auto.store(on, Ordering::SeqCst);
        self.ask(Ask::Auto);
    }

    /// 新版本已正常运行，删除旧版本。
    pub fn confirm(&self) {
        self.ask(Ask::Confirm);
    }

    /// 每帧调用，处理后台消息并返回需要弹出的提示。
    pub fn poll(&mut self) -> Option<String> {
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::Software(status, manual) => {
                    self.status = status;
                    if let Status::Manual(v) = self.status {
                        if self.told.replace(v) == Some(v) && !manual {
                            continue;
                        }
                    }
                    if let Some(msg) = self.status.notice(manual) {
                        return Some(msg);
                    }
                }
                News::Offer(o, notify) => {
                    if notify && self.seen != Some(o.version) {
                        self.show_card = true;
                    }
                    self.offer = Some(o.clone());
                    self.content = ContentStatus::Available(o);
                }
                News::Content(status, manual) => {
                    if matches!(
                        status,
                        ContentStatus::Cancelled | ContentStatus::NotWritable | ContentStatus::Failed(_)
                    ) && matches!(self.content, ContentStatus::Downloading(_))
                    {
                        self.show_card = true;
                    }
                    if matches!(
                        status,
                        ContentStatus::UpToDate
                            | ContentStatus::NoRelease
                            | ContentStatus::RequiresSoftware(_)
                            | ContentStatus::Idle
                    ) {
                        self.show_card = false;
                        self.offer = None;
                    }
                    self.content = status;
                    match &self.content {
                        ContentStatus::NotWritable if !manual && !self.show_card => {
                            if !std::mem::replace(&mut self.told_content_unwritable, true) {
                                return Some("发现新的衣服与动物，但程序所在文件夹不可写".into());
                            }
                        }
                        ContentStatus::RequiresSoftware(min) if !manual => {
                            let min = *min;
                            if self.told_requires.replace(min) != Some(min)
                                && !matches!(self.status, Status::Ready(_) | Status::Manual(_))
                            {
                                return Some(format!("先更新软件到 {min} 才能用新内容"));
                            }
                        }
                        _ => {}
                    }
                }
                News::InitialLoad(catalog) => {
                    self.initial_load_done = true;
                    if let Some(catalog) = catalog {
                        self.content_version = catalog.version.max(content::BUILTIN);
                        self.pending_catalog = Some(catalog);
                    }
                }
                News::Catalog { catalog, version } => {
                    self.content_version = version.max(content::BUILTIN);
                    self.pending_catalog = Some(catalog);
                    self.content = ContentStatus::Updated(version);
                    self.show_card = true;
                }
                News::Summary(msg) => return Some(msg),
            }
        }
        None
    }
}

struct Worker {
    updater: Updater,
    content: Option<ContentStore>,
    http: Box<dyn Http>,
    auto: Arc<AtomicBool>,
    automatic: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    tell: Sender<News>,
    timing: Timing,
    log: fn(&str),
}

impl Worker {
    fn run(&self, asked: &Receiver<Ask>) {
        let mut next = Instant::now() + self.timing.first;
        // 上次下载好的。之后不再检查，重启后才会找更新的版本
        let mut ready = false;
        if let Ok(Some(version)) = self.updater.ready() {
            ready = true;
            self.tell_software(Status::Ready(version), false);
        }
        // 在后台线程加载已安装的内容快照，绝不阻塞主线程首帧；无论有没有结果都通知主循环一次。
        if let Some(store) = &self.content {
            let loaded = store.load().map(Arc::new);
            let _ = self.tell.send(News::InitialLoad(loaded));
        }
        let mut content_unwritable = false;
        loop {
            let need_auto = self.auto.load(Ordering::SeqCst)
                && (!ready || (self.content.is_some() && !content_unwritable));
            let ask = if need_auto {
                asked.recv_timeout(next.saturating_duration_since(Instant::now()))
            } else {
                asked.recv().map_err(Into::into)
            };
            let manual = match ask {
                Ok(Ask::Seen(v)) => {
                    if let Some(store) = &self.content {
                        let _ = store.mark_notified(v);
                    }
                    continue;
                }
                Ok(Ask::Download(selected)) => {
                    if let Some(store) = &self.content {
                        let http = Gate { http: &*self.http, auto: &self.auto, manual: true };
                        self.check_content(store, &http, true, selected);
                    }
                    continue;
                }
                Ok(Ask::Auto) => continue,
                Ok(Ask::Confirm) => {
                    self.confirm();
                    continue;
                }
                Ok(Ask::Check) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if ready && self.content.is_none() {
                continue;
            }
            if manual {
                content_unwritable = false;
            }
            let sw = if ready {
                // 已有就绪的软件版本时不再重复检查软件。
                self.updater.ready().ok().flatten().map_or(Status::Idle, Status::Ready)
            } else {
                let s = self.check_software(manual);
                ready = matches!(s, Status::Ready(_));
                // 有内容包时手动检查由末尾统一发一条汇总提示，避免两条气泡互相顶掉。
                self.tell_software(s.clone(), manual && self.content.is_none());
                s
            };
            let ct = if let Some(store) = &self.content {
                let http = Gate { http: &*self.http, auto: &self.auto, manual };
                if http.closed() {
                    ContentStatus::Idle
                } else if !manual && content_unwritable {
                    ContentStatus::NotWritable
                } else {
                    let c = self.check_content(store, &http, manual, None);
                    if c == ContentStatus::NotWritable {
                        content_unwritable = true;
                    }
                    c
                }
            } else {
                ContentStatus::Off
            };
            if manual
                && self.content.is_some()
                && !matches!(ct, ContentStatus::Available(_) | ContentStatus::Updated(_) | ContentStatus::Cancelled)
                && !matches!(sw, Status::Ready(_))
            {
                let _ = self.tell.send(News::Summary(manual_summary(&sw, &ct)));
            }
            let failed = matches!(sw, Status::Failed(_)) || matches!(ct, ContentStatus::Failed(_));
            next = Instant::now() + if failed { self.timing.retry } else { self.timing.every };
        }
    }

    fn tell_software(&self, status: Status, manual: bool) {
        if let Status::Failed(why) = &status {
            (self.log)(&format!("检查更新失败：{why}"));
        }
        let _ = self.tell.send(News::Software(status, manual));
    }

    fn check_software(&self, manual: bool) -> Status {
        let http = Gate { http: &*self.http, auto: &self.auto, manual };
        self.tell_software(Status::Checking, false);
        self.fetch(&http, manual).unwrap_or_else(|error| match error {
            _ if http.closed() => Status::Idle,
            // GitHub 上还没有发布过正式版，404 单独处理，不归为失败
            Error::Http(404) => Status::NoRelease,
            error => Status::Failed(error.to_string()),
        })
    }

    fn check_content(
        &self,
        store: &ContentStore,
        http: &Gate,
        manual: bool,
        approved: Option<Arc<content::Offer>>,
    ) -> ContentStatus {
        let _ = self.tell.send(News::Content(ContentStatus::Checking, false));
        let mut last = None;
        let mut began = false;
        let result = store.refresh_with(
            http,
            |o| {
                let auto = self.automatic.load(Ordering::SeqCst) && self.auto.load(Ordering::SeqCst);
                let accepted = approved.as_deref().map_or(auto, |selected| selected == o);
                if accepted {
                    began = true;
                    self.cancel.store(false, Ordering::SeqCst);
                    let _ = self.tell.send(News::Offer(Arc::new(o.clone()), false));
                }
                accepted
            },
            |n, total| {
                if self.cancel.load(Ordering::SeqCst) || http.closed() {
                    return false;
                }
                let pct = ((100 * n / total).min(99)) as u8;
                if last != Some(pct) {
                    last = Some(pct);
                    let _ = self.tell.send(News::Content(ContentStatus::Downloading(pct), manual));
                }
                true
            },
        );
        match result {
            Ok(content::Status::Available(o)) => {
                let notify = !store.notified(o.version);
                let o = Arc::new(o);
                let _ = self.tell.send(News::Offer(o.clone(), notify));
                ContentStatus::Available(o)
            }
            Err(_) if began && self.cancel.swap(false, Ordering::SeqCst) => {
                let _ = self.tell.send(News::Content(ContentStatus::Cancelled, manual));
                ContentStatus::Cancelled
            }
            Ok(content::Status::NoRelease) => {
                let _ = self.tell.send(News::Content(ContentStatus::NoRelease, manual));
                ContentStatus::NoRelease
            }
            Ok(content::Status::Current) => {
                let _ = self.tell.send(News::Content(ContentStatus::UpToDate, manual));
                ContentStatus::UpToDate
            }
            Ok(content::Status::RequiresSoftware(min)) => {
                let status = ContentStatus::RequiresSoftware(min);
                let _ = self.tell.send(News::Content(status.clone(), manual));
                status
            }
            Ok(content::Status::Installed(catalog)) => {
                let version = catalog.version;
                let _ = self.tell.send(News::Catalog { catalog: Arc::new(catalog), version });
                ContentStatus::Updated(version)
            }
            Err(_) if http.closed() => {
                let _ = self.tell.send(News::Content(ContentStatus::Idle, false));
                ContentStatus::Idle
            }
            Err(Error::NotWritable(dir)) => {
                (self.log)(&format!("内容包目录不可写，跳过安装：{}", dir.display()));
                let _ = self.tell.send(News::Content(ContentStatus::NotWritable, manual));
                ContentStatus::NotWritable
            }
            Err(error) => {
                let why = error.to_string();
                (self.log)(&format!("检查内容包更新失败：{why}"));
                let status = ContentStatus::Failed(why);
                let _ = self.tell.send(News::Content(status.clone(), manual));
                status
            }
        }
    }

    fn fetch(&self, http: &Gate, manual: bool) -> Result<Status, Error> {
        let update = match self.updater.check(http)? {
            Check::Available(update) => update,
            Check::UpToDate => return Ok(Status::UpToDate),
            Check::Skipped(version) => return Ok(Status::Skipped(version)),
            Check::AwaitingConfirm(version) => return Err(Error::AwaitingConfirm(version)),
        };
        let version = update.version();
        self.tell_software(Status::Downloading(version), manual);
        match self.updater.download(http, &update) {
            Ok(()) => Ok(Status::Ready(version)),
            Err(Error::NotWritable(_)) => Ok(Status::Manual(version)),
            Err(error) => Err(error),
        }
    }

    fn confirm(&self) {
        for _ in 0..30 {
            match self.updater.confirm() {
                Ok(()) => {
                    // 编译时已检查过版本号格式，见 `updater`
                    let version = VERSION.parse().unwrap_or(Version(0, 0, 0));
                    return self.tell_software(Status::Updated(version), false);
                }
                Err(error @ Error::WrongVersion { .. }) => {
                    return self.tell_software(Status::Broken(error.to_string()), false);
                }
                // 磁盘忙或被杀毒软件占用，稍后再试；一直不成功时由旧版本换回
                Err(error) => (self.log)(&format!("确认更新失败：{error}")),
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

fn manual_summary(sw: &Status, ct: &ContentStatus) -> String {
    match (sw, ct) {
        (Status::Ready(sv), ContentStatus::Updated(cv)) => {
            format!("新版本 {sv} 已就绪（重启生效）；衣服与动物已更新到 {cv}")
        }
        (Status::Ready(sv), _) => format!("新版本 {sv} 已就绪，点此重启"),
        (_, ContentStatus::Updated(cv)) => format!("衣服与动物已更新到 {cv}，已生效"),
        (Status::Manual(sv), _) => format!("新版本 {sv}：程序所在文件夹不可写，点此手动下载"),
        (_, ContentStatus::RequiresSoftware(min)) => format!("先更新软件到 {min} 才能用新内容"),
        (_, ContentStatus::NotWritable) => "程序所在文件夹不可写，无法安装新内容".into(),
        (Status::Failed(why), _) => format!("检查更新失败：{why}"),
        (_, ContentStatus::Failed(why)) => format!("衣服与动物检查更新失败：{why}"),
        (Status::NoRelease, ContentStatus::NoRelease) => "还没有发布正式版，暂无新内容".into(),
        (Status::UpToDate, ContentStatus::NoRelease) => format!("已是最新版本 {VERSION}，暂无新内容"),
        (Status::NoRelease, ContentStatus::UpToDate) => "还没有发布正式版，衣服与动物已是最新".into(),
        (Status::Skipped(sv), _) => format!("新版本 {sv} 曾经启动失败，已跳过"),
        _ => format!("软件 {VERSION} 与衣服和动物均已是最新"),
    }
}

/// 自动更新被关掉时，不再发出请求，也不再接收内容。手动检查不受影响。
struct Gate<'a> {
    http: &'a dyn Http,
    auto: &'a AtomicBool,
    manual: bool,
}

impl Gate<'_> {
    fn closed(&self) -> bool {
        !self.manual && !self.auto.load(Ordering::SeqCst)
    }
}

impl Http for Gate<'_> {
    fn get(&self, url: &str, sink: &mut dyn FnMut(&[u8]) -> Result<(), Error>) -> Result<(), Error> {
        if self.closed() {
            return Err(Error::Interrupted);
        }
        self.http.get(url, &mut |chunk| if self.closed() { Err(Error::Interrupted) } else { sink(chunk) })
    }
}

/// 换上新版本之后由旧版本的进程调用：启动新版本，等它确认。
///
/// 新版本启动不了、提前出错退出或迟迟不确认时换回旧版，并返回换下的版本号，由调用方启动旧版。
/// `ending` 表示系统正在关机，这时进程退出不算新版本的错。
pub fn supervise(
    updater: &Updater,
    spawn: impl FnOnce() -> std::io::Result<Child>,
    ending: impl Fn() -> bool,
    log: fn(&str),
) -> Result<Option<Version>, Error> {
    supervise_for(CONFIRM_LIMIT, updater, spawn, ending, log)
}

fn supervise_for(
    limit: Duration,
    updater: &Updater,
    spawn: impl FnOnce() -> std::io::Result<Child>,
    ending: impl Fn() -> bool,
    log: fn(&str),
) -> Result<Option<Version>, Error> {
    let problem = match spawn() {
        Err(error) => format!("无法启动：{error}"),
        Ok(mut child) => {
            // 按次数累计，电脑睡眠的时间不算在内
            let mut waited = Duration::ZERO;
            loop {
                // 还没确认时这里返回 AwaitingConfirm
                if updater.ready().is_ok() {
                    return Ok(None);
                }
                if let Some(status) = child.try_wait()? {
                    // 正常退出是用户关掉了它，或者又启动了一个来接替；下次启动时会继续等待确认
                    if status.success() || ending() {
                        return Ok(None);
                    }
                    break format!("提前退出（{status}）");
                }
                if waited >= limit {
                    let _ = child.kill();
                    let _ = child.wait();
                    break "没有按时完成启动".into();
                }
                std::thread::sleep(POLL);
                waited += POLL;
            }
        }
    };
    log(&format!("新版本{problem}，换回旧版"));
    let mut tries = 50;
    loop {
        tries -= 1;
        match updater.rollback() {
            Err(Error::Busy) if tries > 0 => std::thread::sleep(Duration::from_millis(100)),
            // 刚好在退出前确认了
            Err(Error::NothingToRollBack) => return Ok(None),
            result => return result.map(Some),
        }
    }
}

#[cfg(test)]
#[path = "../../update/tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::common::server::{Fault, Server};
    use super::*;
    use std::fs;

    const SOON: Timing =
        Timing { first: Duration::ZERO, every: Duration::from_secs(3600), retry: Duration::from_millis(100) };

    struct Setup {
        home: tempfile::TempDir,
        site: tempfile::TempDir,
        server: Server,
    }

    impl Setup {
        fn new(fault: Fault) -> Self {
            let (home, site) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            fs::write(home.path().join("deskpaw.exe"), "old").unwrap();
            let server = Server::start(site.path(), 0, fault).unwrap();
            Self { home, site, server }
        }
        fn publish(&self, version: &str, program: &str) {
            common::publish(self.site.path(), "deskpaw", version, program.as_bytes(), &common::key());
        }
        fn exe(&self) -> PathBuf {
            self.home.path().join("deskpaw.exe")
        }
        fn updater(&self, current: &str) -> Updater {
            self.updater_with(current, common::key().verifying_key().to_bytes())
        }
        fn updater_with(&self, current: &str, public_key: [u8; 32]) -> Updater {
            Updater::new(Config {
                app: "deskpaw".into(),
                exe: self.exe(),
                current: current.parse().unwrap(),
                base_url: self.server.base_url.clone(),
                public_key,
                download_timeout: Duration::from_secs(20),
            })
            .unwrap()
        }
        fn start(&self, auto: bool, timing: Timing) -> Updates {
            Updates::start(self.updater("0.1.0"), || common::client(Duration::from_secs(5)), auto, timing, |_| ())
        }
        fn requests(&self) -> usize {
            self.server.requests.lock().unwrap().len()
        }
    }

    /// 等到指定状态，返回途中弹出的提示。
    #[track_caller]
    fn wait(updates: &mut Updates, what: &str, done: impl Fn(&Status) -> bool) -> Vec<String> {
        let (start, mut notices) = (Instant::now(), Vec::new());
        while !done(updates.status()) {
            assert!(start.elapsed() < Duration::from_secs(20), "没有等到 {what}：{:?}", updates.status());
            notices.extend(updates.poll());
            std::thread::sleep(Duration::from_millis(1));
        }
        notices
    }

    #[test]
    fn official_key_and_address_are_usable() {
        assert!(OFFICIAL_URL.starts_with("https://"));
        let key = cat_update::parse_public_key(OFFICIAL_KEY).expect("公钥无效");
        let setup = Setup::new(Fault::None);
        // 用别的密钥签名的更新
        setup.publish("0.2.0", "new");
        let error = setup.updater_with("0.1.0", key).check(&*common::client(Duration::from_secs(5))).unwrap_err();
        assert!(matches!(error, Error::BadSignature), "{error}");
        // 程序实际使用的配置
        assert!(matches!(updater(setup.exe()), Some(Ok(_))));
    }

    #[test]
    fn checks_and_downloads_by_itself() {
        let setup = Setup::new(Fault::None);
        setup.publish("0.2.0", "new");
        let version = Version(0, 2, 0);
        let mut updates = setup.start(true, SOON);
        let notices = wait(&mut updates, "Ready", |s| *s == Status::Ready(version));
        assert_eq!(notices, ["新版本 0.2.0 已就绪，点此重启"]);
        assert_eq!(updates.status().row_label().0, "新版本 0.2.0 已就绪");
        assert_eq!(fs::read(setup.exe()).unwrap(), b"old", "不重启就不替换");

        // 重启后不联网也知道已经下载好
        let before = setup.requests();
        let mut updates = setup.start(true, SOON);
        wait(&mut updates, "Ready", |s| *s == Status::Ready(version));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(setup.requests(), before);
    }

    #[test]
    fn no_requests_when_turned_off() {
        let setup = Setup::new(Fault::None);
        setup.publish("0.2.0", "new");
        let mut updates = setup.start(false, SOON);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(setup.requests(), 0);
        // 手动检查仍可用
        updates.check();
        wait(&mut updates, "Ready", |s| matches!(s, Status::Ready(_)));

        // 等待期间关掉，到时间也不检查；重新打开后继续
        let setup = Setup::new(Fault::None);
        let mut updates = setup.start(true, Timing { first: Duration::from_millis(300), ..SOON });
        updates.set_auto(false);
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(setup.requests(), 0);
        updates.set_auto(true);
        wait(&mut updates, "NoRelease", |s| *s == Status::NoRelease);
    }

    #[test]
    fn turning_off_stops_a_running_download() {
        let setup = Setup::new(Fault::Drip);
        setup.publish("0.2.0", &"new".repeat(1000));
        let mut updates = setup.start(true, SOON);
        wait(&mut updates, "Downloading", |s| matches!(s, Status::Downloading(_)));
        updates.set_auto(false);
        let notices = wait(&mut updates, "Idle", |s| *s == Status::Idle);
        assert!(notices.is_empty(), "{notices:?}");
        let before = setup.requests();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(setup.requests(), before);
    }

    #[test]
    fn failures_retry_quietly() {
        let setup = Setup::new(Fault::Tamper);
        setup.publish("0.2.0", "new");
        let mut updates = setup.start(true, SOON);
        let start = Instant::now();
        while setup.requests() < 9 {
            assert!(start.elapsed() < Duration::from_secs(20), "没有重试");
            assert_eq!(updates.poll(), None, "自动检查失败时不应提示");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(fs::read(setup.exe()).unwrap(), b"old");
    }

    #[test]
    fn manual_check_always_answers() {
        let setup = Setup::new(Fault::None);
        let mut updates = setup.start(false, SOON);
        let answer = |updates: &mut Updates, expected: &str| {
            updates.check();
            let start = Instant::now();
            loop {
                if let Some(text) = updates.poll() {
                    assert_eq!(text, expected);
                    return;
                }
                assert!(start.elapsed() < Duration::from_secs(20), "没有回答：{expected}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        answer(&mut updates, "还没有发布正式版");
        assert_eq!(updates.status(), &Status::NoRelease);
        assert_eq!(updates.status().row_label().0, "还没有发布正式版");
        assert_eq!(updates.status().short_reason(), None);
        setup.publish("0.1.0", "same");
        answer(&mut updates, &format!("已是最新版本 {VERSION}"));
        setup.publish("0.2.0", "new");
        answer(&mut updates, "新版本 0.2.0 已就绪，点此重启");
    }

    #[test]
    fn real_failures_report_short_reason() {
        let setup = Setup::new(Fault::Tamper);
        setup.publish("0.2.0", "new");
        let mut updates = setup.start(false, SOON);
        updates.check();
        let notices = wait(&mut updates, "Failed", |s| matches!(s, Status::Failed(_)));
        assert!(notices.iter().any(|n| n.starts_with("检查更新失败：")), "{notices:?}");
        assert!(updates.status().row_label().0.starts_with("失败："));
        assert!(updates.status().short_reason().is_some_and(|r| !r.is_empty()));

        for err in [Error::Offline, Error::Timeout, Error::BadSignature, Error::Http(503)] {
            let status = Status::Failed(err.to_string());
            assert_eq!(status.row_label().0, format!("失败：{err}"));
            assert_eq!(status.short_reason().as_deref(), Some(err.to_string().as_str()));
        }
        let long = Status::Failed("a".repeat(50));
        let short = long.short_reason().unwrap();
        assert!(short.ends_with('…') && short.chars().count() == 29);
    }

    /// 服务器不响应时，主循环的每次调用仍然立即返回。
    #[test]
    fn never_blocks_the_main_loop() {
        let setup = Setup::new(Fault::Stall);
        setup.publish("0.2.0", &"new".repeat(100_000));
        let mut updates = setup.start(true, SOON);
        wait(&mut updates, "Downloading", |s| matches!(s, Status::Downloading(_)));
        let start = Instant::now();
        for _ in 0..10_000 {
            updates.poll();
        }
        updates.check();
        updates.set_auto(true);
        let spent = start.elapsed();
        println!("一万帧共用 {spent:?}");
        // 一万帧合计也不到一帧的时间，留足余量给繁忙的 CI
        assert!(spent < Duration::from_millis(100), "{spent:?}");
    }

    #[test]
    fn manual_download_is_announced_once() {
        let (tell, news) = channel();
        let mut updates = Updates { news, ..Updates::off() };
        for _ in 0..2 {
            tell.send(News::Software(Status::Manual(Version(0, 2, 0)), false)).unwrap();
        }
        assert!(updates.poll().unwrap().contains("手动下载"));
        assert_eq!(updates.poll(), None);
        assert_eq!(updates.status().row_label().0, "新版本 0.2.0 需手动下载");
    }

    fn pack_entry(name: &str, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for f in [name.as_bytes(), data] {
            out.extend((f.len() as u32).to_le_bytes());
            out.extend(f);
        }
        out
    }

    fn publish_content(site: &std::path::Path, version: &str, minimum: &str, data: &[u8]) {
        use ed25519_dalek::Signer;
        use sha2::{Digest, Sha256};
        let file = format!("deskpaw-content-{version}.paw");
        let payload = serde_json::json!({
            "app": "deskpaw-content",
            "minimum": minimum,
            "version": version,
            "file": file,
            "size": data.len(),
            "sha256": common::hex(&Sha256::digest(data)),
        })
        .to_string();
        let sig = common::hex(&common::key().sign(payload.as_bytes()).to_bytes());
        fs::write(site.join(file), data).unwrap();
        fs::write(site.join("content.manifest"), format!("{sig}\n{payload}")).unwrap();
    }

    #[test]
    fn content_updates_share_auto_switch_and_handle_404_and_minimum() {
        let setup = Setup::new(Fault::None);
        let store = |current: &str| {
            ContentStore::new(
                Config {
                    app: "deskpaw-content".into(),
                    exe: setup.exe(),
                    current: current.parse().unwrap(),
                    base_url: setup.server.base_url.clone(),
                    public_key: common::key().verifying_key().to_bytes(),
                    download_timeout: Duration::from_secs(20),
                },
                content::BUILTIN,
            )
            .unwrap()
        };
        // 关闭自动更新时，软件和内容包都不发任何请求。
        let mut updates = Updates::start_with_content(
            setup.updater("0.1.0"),
            Some(store("0.1.0")),
            || common::client(Duration::from_secs(5)),
            false,
            SOON,
            |_| (),
        );
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(setup.requests(), 0);

        // 手动检查：未发布正式版与内容包时均为 404，不算失败。
        updates.check();
        let start = Instant::now();
        let mut notices = Vec::new();
        while updates.content_status() != &ContentStatus::NoRelease || updates.status() != &Status::NoRelease {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", updates.info());
            notices.extend(updates.poll());
            std::thread::sleep(Duration::from_millis(1));
        }
        while let Some(n) = updates.poll() {
            notices.push(n);
        }
        assert_eq!(updates.content_status().row_label().0, "暂无新内容");
        assert!(notices.iter().any(|n| n.contains("暂无新内容")), "{notices:?}");

        // 最低软件版本不满足时，不安装并提示先更新软件。
        let cat = include_str!("../../core/characters/01-midnight.json").replace("midnight", "pack-cat");
        let hat = include_str!("../../core/outfits/11-santa-hat.json").replace("santa-hat", "pack-hat");
        let mut data = pack_entry("characters/pack.json", cat.as_bytes());
        data.extend(pack_entry("outfits/pack.json", hat.as_bytes()));
        publish_content(setup.site.path(), "1.0.0", "0.2.0", &data);
        updates.check();
        let start = Instant::now();
        while *updates.content_status() != ContentStatus::RequiresSoftware(Version(0, 2, 0)) {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", updates.info());
            updates.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(updates.content_status().row_label().0.contains("先更新软件才能用新内容"));
        assert!(updates.take_catalog().is_none());

        // 手动检查只取清单。
        publish_content(setup.site.path(), "1.0.0", "0.1.0", &data);
        updates.check();
        let start = Instant::now();
        while !matches!(updates.content_status(), ContentStatus::Available(_)) {
            assert!(start.elapsed() < Duration::from_secs(20));
            updates.poll();
        }
        assert!(updates.show_card);
        assert!(updates.take_catalog().is_none());
        updates.shown();
        updates.show_card = false;
        let before = setup.requests();
        updates.check();
        updates.content = ContentStatus::Checking;
        while !matches!(updates.content_status(), ContentStatus::Available(_)) {
            assert!(start.elapsed() < Duration::from_secs(20));
            updates.poll();
        }
        assert!(!updates.show_card);
        assert!(setup.server.requests.lock().unwrap()[before..].iter().all(|r| !r.contains(".paw")));
        // 已确认后发布了另一个版本，必须重新征求同意。
        publish_content(setup.site.path(), "2.0.0", "0.1.0", &data);
        updates.content_action();
        while !matches!(updates.content_status(), ContentStatus::Available(_)) {
            assert!(start.elapsed() < Duration::from_secs(20));
            updates.poll();
        }
        assert!(updates.show_card);
        assert!(updates.take_catalog().is_none());
        updates.content_action();
        let mut got_catalog = None;
        while got_catalog.is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", updates.info());
            updates.poll();
            got_catalog = updates.take_catalog();
            std::thread::sleep(Duration::from_millis(1));
        }
        let catalog = got_catalog.unwrap();
        assert_eq!(catalog.version, Version(2, 0, 0));
        assert_eq!(catalog.selected("pack-cat").id, "pack-cat");
        assert!(catalog.wardrobe.get("pack-hat").is_some());
        assert_eq!(updates.content_version(), Version(2, 0, 0));

        // 重启后关闭自动更新：后台线程仍自动加载本地已安装的内容快照，且不联网。
        let before = setup.requests();
        let mut restarted = Updates::start_with_content(
            setup.updater("0.1.0"),
            Some(store("0.1.0")),
            || common::client(Duration::from_secs(5)),
            false,
            SOON,
            |_| (),
        );
        let start = Instant::now();
        while !restarted.initial_load_done() {
            assert!(start.elapsed() < Duration::from_secs(20));
            restarted.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        let loaded = restarted.take_catalog().expect("应收到后台加载的目录");
        assert_eq!(loaded.version, Version(2, 0, 0));
        assert_eq!(restarted.content_version(), Version(2, 0, 0));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(setup.requests(), before, "后台加载本地内容包不应联网");

        publish_content(setup.site.path(), "3.0.0", "0.1.0", &data);
        restarted.auto_content(true);
        restarted.set_auto(true);
        while restarted.content_version() != Version(3, 0, 0) {
            assert!(start.elapsed() < Duration::from_secs(20));
            restarted.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(restarted.show_card);
        assert!(matches!(restarted.content_status(), ContentStatus::Updated(_)));
        // 没有内容包或内容包损坏时，后台首次加载结束后同样通知主循环，避免启动白等超时。
        let empty = Setup::new(Fault::None);
        let empty_store = ContentStore::new(
            Config {
                app: "deskpaw-content".into(),
                exe: empty.exe(),
                current: Version(0, 1, 0),
                base_url: empty.server.base_url.clone(),
                public_key: common::key().verifying_key().to_bytes(),
                download_timeout: Duration::from_secs(20),
            },
            content::BUILTIN,
        )
        .unwrap();
        let mut empty_updates = Updates::start_with_content(
            empty.updater("0.1.0"),
            Some(empty_store),
            || common::client(Duration::from_secs(5)),
            false,
            SOON,
            |_| (),
        );
        let start = Instant::now();
        while !empty_updates.initial_load_done() {
            assert!(start.elapsed() < Duration::from_secs(5), "无内容包时也应立即通知主循环");
            empty_updates.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(empty_updates.take_catalog().is_none());
        assert_eq!(empty.requests(), 0);

        // 只有真正失败才使用 Error 红色，就绪/需更新软件使用普通正文色。
        assert_eq!(Status::Ready(Version(0, 2, 0)).row_label().1, Tone::Normal);
        assert_eq!(ContentStatus::RequiresSoftware(Version(0, 2, 0)).row_label().1, Tone::Normal);
        assert_eq!(Status::Failed("err".into()).row_label().1, Tone::Error);
        assert_eq!(ContentStatus::NotWritable.row_label().1, Tone::Error);
    }

    /// 下载并换上 `new`，相当于用户点了重启。
    #[cfg(unix)]
    fn install(setup: &Setup, new: &str) -> Updater {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(setup.exe(), fs::Permissions::from_mode(0o755)).unwrap();
        setup.publish("0.2.0", new);
        let updater = setup.updater("0.1.0");
        let http = common::client(Duration::from_secs(5));
        let Check::Available(update) = updater.check(&*http).unwrap() else { panic!() };
        updater.download(&*http, &update).unwrap();
        updater.install().unwrap();
        updater
    }

    /// 其他测试同时启动进程时，刚写好的文件可能短暂不能执行。
    #[cfg(unix)]
    fn spawn(exe: PathBuf) -> std::io::Result<Child> {
        loop {
            match std::process::Command::new(&exe).spawn() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => std::thread::sleep(POLL),
                result => return result,
            }
        }
    }

    #[cfg(unix)]
    fn run(setup: &Setup, new: &str, limit: Duration, ending: bool) -> Option<Version> {
        let updater = install(setup, new);
        let spawn = || spawn(setup.exe());
        supervise_for(limit, &updater, spawn, || ending, |_| ()).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn broken_versions_are_replaced_by_the_old_one() {
        let long = Duration::from_secs(20);
        for (new, limit) in
            [("not a program", long), ("#!/bin/sh\nexit 3", long), ("#!/bin/sh\nexec sleep 60", Duration::from_secs(1))]
        {
            let setup = Setup::new(Fault::None);
            assert_eq!(run(&setup, new, limit, false), Some(Version(0, 2, 0)), "{new}");
            assert_eq!(fs::read(setup.exe()).unwrap(), b"old", "{new}");
            // 不再安装同一个版本
            let mut updates = setup.start(true, SOON);
            wait(&mut updates, "Skipped", |s| *s == Status::Skipped(Version(0, 2, 0)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn good_versions_stay() {
        // 用户在确认之前正常关掉，或者正在关机：不换回，下次启动继续等待确认
        for (new, ending) in [("#!/bin/sh\nexit 0", false), ("#!/bin/sh\nexit 1", true)] {
            let setup = Setup::new(Fault::None);
            assert_eq!(run(&setup, new, Duration::from_secs(20), ending), None);
            let pending = cat_update::Startup::AwaitingConfirm(Version(0, 2, 0));
            assert_eq!(setup.updater("0.2.0").recover().unwrap(), pending);
        }

        // 新版本确认后，旧版本的进程就可以结束
        let setup = Setup::new(Fault::None);
        let updater = install(&setup, "#!/bin/sh\nexec sleep 5");
        let new = setup.updater("0.2.0");
        let spawn = || {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(500));
                new.confirm().unwrap();
            });
            spawn(setup.exe())
        };
        let done = supervise_for(Duration::from_secs(20), &updater, spawn, || false, |_| ()).unwrap();
        assert_eq!(done, None);
        assert!(fs::read(setup.exe()).unwrap().starts_with(b"#!"), "确认后保留新版本");
    }
}
