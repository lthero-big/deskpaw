//! 独立于软件更新的内容快照。后台完成全部校验后，主线程可以一次替换整个 Catalog。
use super::*;
use std::io::Read;
mod pack;
use pack::LIMIT;
pub use pack::{decode, pack, Catalog};

pub const URL: &str = "https://github.com/lthero-big/deskpaw/releases/download/content-v1";
pub const BUILTIN: Version = Version(0, 1, 0);
const PURPOSE: &str = "deskpaw-content";
const NAME: &str = "content.manifest";
const SLOTS: [&str; 2] = ["a.pack", "b.pack"];

pub struct Store {
    updater: Updater,
    builtin: Version,
}

#[derive(serde::Deserialize, serde::Serialize, Debug, Clone)]
pub struct Item {
    pub kind: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}
pub const SIDE: u32 = 56;
pub const ICON_LEN: usize = 128 + (SIDE * SIDE) as usize;
impl Item {
    pub fn pixels(&self) -> Result<Vec<u8>> {
        if self.icon.len() != ICON_LEN {
            return Err(Error::Corrupt);
        }
        let mut digits = self.icon.bytes().map(|b| (b as char).to_digit(16).map(|v| v as u8).ok_or(Error::Corrupt));
        let mut palette = [[0; 4]; 16];
        for byte in palette.iter_mut().flatten() {
            *byte = digits.next().unwrap()? * 16 + digits.next().unwrap()?;
        }
        let mut pixels = Vec::with_capacity((SIDE * SIDE * 4) as usize);
        for index in digits {
            pixels.extend(palette[index? as usize]);
        }
        Ok(pixels)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    pub size: u64,
    pub summary: String,
    pub total: usize,
    pub images: Vec<Vec<u8>>,
    pub first_kind: String,
}
impl Catalog {
    // 打包和跨版本比较共用同一套标识。声音按组统计，脚印的两种资源各有自己的命名空间。
    fn ids(&self) -> impl Iterator<Item = (&'static str, String)> + '_ {
        self.characters.iter().map(|c| ("animal", c.id.clone()))
            .chain(self.wardrobe.items().iter().map(|g| ("outfit", g.id.clone())))
            .chain(self.moves.items().iter().map(|m| ("move", m.id().into())))
            .chain(self.sets.items().iter().map(|s| ("set", s.id.clone())))
            .chain(self.sounds.groups().iter().map(|s| ("sound", s.id.clone())))
            .chain(self.toys.items().iter().map(|t| ("toy", t.id().into())))
            .chain(self.footprints.shapes().iter().map(|s| ("track", format!("shape:{}", s.id))))
            .chain(self.footprints.surfaces().iter().map(|s| ("track", format!("surface:{}", s.id))))
    }

    pub fn inventory(&self) -> Vec<Item> {
        let base: std::collections::HashSet<_> = Self::builtin().ids().collect();
        self.ids().filter(|key| !base.contains(key))
            .map(|(kind, id)| Item { kind: kind.into(), id, icon: String::new() }).collect()
    }
}

impl Offer {
    fn new(m: &Manifest, current: Option<&Catalog>) -> Result<Self> {
        let mut owned: std::collections::HashSet<_> = match current {
            Some(c) => c.ids().collect(),
            None => Catalog::builtin().ids().collect(),
        };
        let mut images = vec![];
        let mut parts = vec![];
        let mut total = 0;
        let mut first_kind = String::new();
        for (kind, label) in [
            ("animal", "个动物"),
            ("outfit", "件衣服"),
            ("move", "个小动作"),
            ("set", "套搭配"),
            ("sound", "个声音"),
            ("toy", "个玩具"),
            ("track", "种脚印"),
        ] {
            let mut n = 0;
            for item in m.inventory.iter().filter(|i| i.kind == kind) {
                if !owned.insert((kind, item.id.clone())) {
                    continue;
                }
                if first_kind.is_empty() {
                    first_kind = kind.into();
                }
                n += 1;
                if !item.icon.is_empty() && images.len() < 4 {
                    images.push(item.pixels()?);
                }
            }
            if n > 0 {
                parts.push(format!("{n} {label}"));
                total += n;
            }
        }
        let summary = if total == 0 {
            "内容修订".into()
        } else if parts.len() > 2 {
            format!("新增{}等 {total} 项", parts[0])
        } else {
            format!("新增 {}", parts.join("、"))
        };
        Ok(Self { version: m.version, size: m.size, summary, total, images, first_kind })
    }
}

pub enum Status {
    Available(Offer),
    /// 尚未发布过内容包（清单 404），不属于失败。
    NoRelease,
    Current,
    RequiresSoftware(Version),
    Installed(Catalog),
}

impl Store {
    /// config.current 是软件版本。内容版本单独比较。
    pub fn new(config: Config, builtin: Version) -> Result<Self> {
        let dir = config.exe.with_extension("content");
        Self::new_in(config, dir, builtin)
    }

    /// 指定独立的内容包存储目录（macOS 放在 `~/Library/Application Support/DeskPaw/content`，避免污染 `.app` 签名）。
    pub fn new_in(mut config: Config, dir: PathBuf, builtin: Version) -> Result<Self> {
        config.app = PURPOSE.into();
        let mut updater = Updater::new(config)?;
        updater.dir = dir;
        Ok(Self { updater, builtin })
    }

    fn minimum(m: &Manifest) -> Result<Version> {
        if m.size == 0 || m.size > LIMIT as u64 || m.file != format!("{PURPOSE}-{}.paw", m.version) {
            return Err(Error::Corrupt);
        }
        m.minimum.ok_or_else(|| Error::BadManifest("缺少最低软件版本".into()))
    }

    fn read(&self, slot: &str) -> Result<Catalog> {
        let mut file = File::open(self.updater.path(slot))?;
        let mut len = [0; 4];
        file.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        if len > MANIFEST_LIMIT {
            return Err(Error::Corrupt);
        }
        let mut signed = vec![0; len];
        file.read_exact(&mut signed)?;
        let m = Manifest::verify(&signed, &self.updater.key, PURPOSE)?;
        if Self::minimum(&m)? > self.updater.config.current {
            return Err(Error::Corrupt);
        }
        let mut data = Vec::new();
        file.take(m.size + 1).read_to_end(&mut data)?;
        if data.len() as u64 != m.size || files::hex(&Sha256::digest(&data)) != m.sha256 {
            return Err(Error::Corrupt);
        }
        decode(&data, m.version, self.builtin)
    }

    fn latest(&self) -> Option<(usize, Catalog)> {
        SLOTS
            .iter()
            .enumerate()
            .filter_map(|(i, name)| self.read(name).ok().map(|c| (i, c)))
            .max_by_key(|(_, c)| c.version)
    }

    /// 没有可用包时调用方沿用内置数据。启动时不联网、不创建目录。
    pub fn load(&self) -> Option<Catalog> {
        if !self.updater.dir.is_dir() {
            return None;
        }
        self.latest().map(|(_, c)| c)
    }

    /// 下载前先确认内容目录可写，避免目录不可写时反复下载。
    pub fn check_writable(&self) -> Result<()> {
        let target = if self.updater.dir.is_dir() {
            self.updater.dir.as_path()
        } else {
            self.updater.dir.parent().unwrap_or_else(|| self.updater.config.exe.parent().unwrap())
        };
        if !target.exists() {
            files::writable(fs::create_dir_all(target), target)?;
        }
        let probe = target.join(format!(".content-probe-{}", std::process::id()));
        let created = OpenOptions::new().write(true).create(true).truncate(true).open(&probe).map(drop);
        files::writable(created.and_then(|()| fs::remove_file(&probe)), target)
    }

    pub fn refresh(&self, http: &dyn Http) -> Result<Status> {
        self.refresh_with(http, |_| true, |_, _| true)
    }

    pub fn notified(&self, v: Version) -> bool {
        let mut saved = String::new();
        File::open(self.updater.path("notified")).and_then(|f| f.take(33).read_to_string(&mut saved)).is_ok()
            && saved == v.to_string()
    }
    pub fn mark_notified(&self, v: Version) -> Result<()> {
        let _lock = self.updater.lock()?;
        write_atomic(&self.updater.path("notified"), v.to_string().as_bytes())?;
        Ok(())
    }
    /// 验签和本地比较完成后才调用 approve。返回 false 只给出清单预览。
    /// progress 返回 false 时停止接收，提交前还会再检查一次。
    pub fn refresh_with(
        &self,
        http: &dyn Http,
        approve: impl FnOnce(&Offer) -> bool,
        mut progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<Status> {
        let u = &self.updater;
        let (signed, m) = match u.fetch_manifest(http, NAME) {
            Err(Error::Http(404)) => return Ok(Status::NoRelease),
            other => other?,
        };
        let minimum = Self::minimum(&m)?;
        let current = self.load();
        if current.as_ref().is_some_and(|c| c.version >= m.version) {
            return Ok(Status::Current);
        }
        if minimum > u.config.current {
            return Ok(Status::RequiresSoftware(minimum));
        }
        let offer = Offer::new(&m, current.as_ref())?;
        drop(current);
        if !approve(&offer) {
            return Ok(Status::Available(offer));
        }
        if !progress(0, m.size) {
            return Err(Error::Interrupted);
        }
        self.check_writable()?;

        let mut record = Vec::with_capacity(4 + signed.len() + m.size as usize);
        record.extend((signed.len() as u32).to_le_bytes());
        record.extend(signed);
        let start = record.len();
        u.fetch(http, &m.file, u.config.download_timeout, &mut |chunk| {
            if chunk.len() > m.size as usize - (record.len() - start) {
                return Err(Error::Corrupt);
            }
            record.extend(chunk);
            if !progress((record.len() - start) as u64, m.size) {
                return Err(Error::Interrupted);
            }
            Ok(())
        })?;
        let body = &record[start..];
        if body.len() as u64 != m.size {
            return Err(Error::Interrupted);
        }
        if files::hex(&Sha256::digest(body)) != m.sha256 {
            return Err(Error::Corrupt);
        }
        let catalog = decode(body, m.version, self.builtin)?;

        // 下载时不占锁。提交前重新检查，避免慢请求覆盖另一进程刚装的包。
        let _lock = u.lock()?;
        let target = match self.latest() {
            Some((_, c)) if c.version >= m.version => return Ok(Status::Current),
            Some((i, _)) => 1 - i,
            None => 0,
        };
        if !progress(m.size, m.size) {
            return Err(Error::Interrupted);
        }
        write_atomic(&u.path(SLOTS[target]), &record)?;
        Ok(Status::Installed(catalog))
    }
}
