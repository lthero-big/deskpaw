//! Open one Store per private application directory. Call flush before exit
//! to report write errors. Drop also attempts a synchronous flush.
pub mod migrate;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

fn valid_content_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Plaything {
    None,
    Any,
    #[default]
    Yarn,
    Mouse,
    Feather,
    Fish,
    Custom(String),
}

impl Plaything {
    pub const ALL: [Plaything; 6] = [
        Plaything::None,
        Plaything::Any,
        Plaything::Yarn,
        Plaything::Mouse,
        Plaything::Feather,
        Plaything::Fish,
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Plaything::None => "none",
            Plaything::Any => "any",
            Plaything::Yarn => "yarn",
            Plaything::Mouse => "mouse",
            Plaything::Feather => "feather",
            Plaything::Fish => "fish",
            Plaything::Custom(id) => id.as_str(),
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "none" => Plaything::None,
            "any" => Plaything::Any,
            "yarn" => Plaything::Yarn,
            "mouse" => Plaything::Mouse,
            "feather" => Plaything::Feather,
            "fish" => Plaything::Fish,
            other if valid_content_id(other) => Plaything::Custom(other.to_owned()),
            _ => Plaything::Yarn,
        }
    }
}

impl Serialize for Plaything {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Plaything {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(value.as_str().map(Self::parse).unwrap_or_default())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Track {
    Snow,
    Wet,
    Mud,
    Custom(String),
    #[default]
    Off,
}

impl Track {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Snow => "snow",
            Self::Wet => "wet",
            Self::Mud => "mud",
            Self::Custom(id) => id.as_str(),
            Self::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "snow" => Self::Snow,
            "wet" => Self::Wet,
            "mud" => Self::Mud,
            "off" => Self::Off,
            other if valid_content_id(other) => Self::Custom(other.to_owned()),
            _ => Self::Off,
        }
    }

    fn index(&self) -> Option<usize> {
        match self {
            Self::Snow => Some(0),
            Self::Wet => Some(1),
            Self::Mud => Some(2),
            Self::Custom(_) | Self::Off => None,
        }
    }
}

impl Serialize for Track {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Track {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(value.as_str().map(Self::parse).unwrap_or_default())
    }
}

/// “大小”最大能调到多少，100 是角色的标准大小。
pub const MAX_SIZE: f64 = 150.;

/// Windows modifier bits and virtual key. No scan codes or input history.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u8,
    pub vk: u8,
}
impl Hotkey {
    pub fn valid(self) -> bool {
        self.mods < 16
            && (self.mods & 0b1011 != 0 || (self.mods == 0 && (112..=123).contains(&self.vk)))
            && !matches!(self.vk, 0..=7 | 16..=18 | 27 | 91 | 92 | 160..=165 | 229 | 231 | 255)
    }
}
pub type Hotkeys = [Option<Hotkey>; 6];
pub const DEFAULT_KEYS: Hotkeys = [Some(Hotkey { mods: 7, vk: b'C' }), None, None, None, None, None];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub hotkeys: Hotkeys,
    pub follow_cursor: bool,
    /// Desktop ground point in core coordinates (y up).
    pub pet_position: Option<[f64; 2]>,
    /// Physical pixels per logical point when pet_position was saved.
    pub pet_dpi: f64,
    /// Versioned Outfit documents keyed by character id.
    pub outfits: Map<String, Value>,
    /// 每个角色修改过的毛色（角色 ID -> { 部位键: 六位十六进制 }）；只保存改过的项。
    #[serde(default, deserialize_with = "deserialize_coats", skip_serializing_if = "BTreeMap::is_empty")]
    pub coats: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    pub presets: Vec<Value>,
    pub selected: String,
    /// 角色页上次选择的分类筛选；"all" 表示全部。
    #[serde(default = "default_character_category", deserialize_with = "deserialize_character_category")]
    pub character_category: String,
    pub enabled: bool,
    pub size: f64,
    pub opacity: f64,
    pub follow_speed: f64,
    pub hide_pointer: bool,
    pub show_dot: bool,
    pub step_aside: bool,
    pub hide_fullscreen: bool,
    pub keyboard_interact: bool,
    pub sleep_wait: f64,
    pub fall_wait: f64,
    pub chase_limit: f64,
    pub bat_cursor: bool,
    pub idle_moves: bool,
    /// 单独关闭的闲置小动作 ID 列表；空列表表示全部开启，新增动作默认开启。
    #[serde(default, deserialize_with = "deserialize_disabled_idle_moves")]
    pub disabled_idle_moves: Vec<String>,
    pub naps: bool,
    pub toy: Plaything,
    pub track: Track,
    /// 雪地、湿、泥各自的保留秒数。
    pub track_seconds: [u8; 3],
    /// 内容包新增脚印地面类型的保留秒数（地面 ID -> 秒数）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_track_seconds: BTreeMap<String, u8>,
    pub sounds: bool,
    pub sound_volume: f64,
    pub click_sound: bool,
    /// 描边粗细倍率，0 表示无描边，1 为默认，最大 2。
    pub outline_width: f64,
    /// 自定义描边颜色（六位十六进制，如 "FAFAF7"）；None 表示使用角色自带颜色。
    #[serde(default, deserialize_with = "deserialize_outline_color")]
    pub outline_color: Option<String>,
    /// 自动检查、下载并在下次启动时换上新版本。关闭后只有手动检查才联网。
    pub auto_update: bool,
    #[serde(default)]
    pub auto_content: bool,
    /// 手动打开程序时一起打开设置窗口。
    pub open_settings_on_start: bool,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            follow_cursor: true,
            pet_position: None,
            pet_dpi: 1.,
            outfits: Map::new(),
            coats: BTreeMap::new(),
            presets: Vec::new(),
            selected: "midnight".into(),
            character_category: default_character_category(),
            enabled: true,
            size: 72.,
            opacity: 1.,
            follow_speed: 24.,
            // macOS 默认保留系统鼠标箭头，隐藏箭头作为可选功能由用户主动开启。
            hide_pointer: !cfg!(target_os = "macos"),
            show_dot: true,
            step_aside: false,
            hide_fullscreen: true,
            keyboard_interact: false,
            hotkeys: DEFAULT_KEYS,
            sleep_wait: 2.5,
            fall_wait: 1.5,
            chase_limit: 1600.,
            bat_cursor: true,
            idle_moves: true,
            disabled_idle_moves: Vec::new(),
            naps: true,
            toy: Plaything::Yarn,
            track: Track::Off,
            track_seconds: [8, 4, 10],
            custom_track_seconds: BTreeMap::new(),
            sounds: false,
            sound_volume: 0.5,
            click_sound: false,
            outline_width: 1.,
            outline_color: None,
            auto_update: true,
            auto_content: false,
            open_settings_on_start: true,
            extra: Map::new(),
        }
    }
}

impl Settings {
    pub fn drag_speed(&self) -> f64 {
        self.follow_speed * (40. / 24.)
    }
    pub fn parse_outline_hex(s: &str) -> Option<u32> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(hex, 16).ok()
    }
    pub fn outline_hex(&self) -> Option<u32> {
        self.outline_color.as_deref().and_then(Self::parse_outline_hex)
    }
    pub fn outline_rgb(&self) -> Option<[f32; 3]> {
        let n = self.outline_hex()?;
        Some(Self::hex_to_rgb(n))
    }
    pub fn hex_to_rgb(n: u32) -> [f32; 3] {
        [
            ((n >> 16) & 255) as f32 / 255.,
            ((n >> 8) & 255) as f32 / 255.,
            (n & 255) as f32 / 255.,
        ]
    }
    pub fn coat_hex(&self, character_id: &str, slot: &str) -> Option<u32> {
        self.coats
            .get(character_id)?
            .get(slot)
            .and_then(|s| Self::parse_outline_hex(s))
    }
    pub fn coat_colors(&self, character_id: &str) -> Vec<(&str, [f32; 3])> {
        let Some(map) = self.coats.get(character_id) else {
            return Vec::new();
        };
        map.iter()
            .filter_map(|(k, v)| Some((k.as_str(), Self::hex_to_rgb(Self::parse_outline_hex(v)?))))
            .collect()
    }
    pub fn has_coat_override(&self, character_id: &str) -> bool {
        self.coats.get(character_id).is_some_and(|m| !m.is_empty())
    }
    pub fn set_coat_color(&mut self, character_id: &str, slot: &str, color: Option<u32>) {
        let id = character_id.trim();
        let slot = slot.trim().to_ascii_lowercase();
        if id.is_empty() || slot.is_empty() {
            return;
        }
        match color {
            Some(hex) => {
                self.coats
                    .entry(id.to_owned())
                    .or_default()
                    .insert(slot, format!("{:06X}", hex & 0x00ff_ffff));
            }
            None => {
                if let Some(map) = self.coats.get_mut(id) {
                    map.remove(&slot);
                    if map.is_empty() {
                        self.coats.remove(id);
                    }
                }
            }
        }
    }
    pub fn reset_coat(&mut self, character_id: &str) {
        self.coats.remove(character_id);
    }
    pub fn track_seconds(&self) -> Option<u8> {
        match &self.track {
            Track::Off => None,
            Track::Custom(id) => Some(self.custom_track_seconds.get(id).copied().unwrap_or(8).clamp(2, 30)),
            other => other.index().map(|i| self.track_seconds[i].clamp(2, 30)),
        }
    }
    pub fn track_seconds_for(&self, id: &str, default_seconds: u8) -> u8 {
        match id {
            "snow" => self.track_seconds[0].clamp(2, 30),
            "wet" => self.track_seconds[1].clamp(2, 30),
            "mud" => self.track_seconds[2].clamp(2, 30),
            other => self.custom_track_seconds.get(other).copied().unwrap_or(default_seconds).clamp(2, 30),
        }
    }
    pub fn set_track_seconds(&mut self, seconds: u8) {
        let clamped = seconds.clamp(2, 30);
        match &self.track {
            Track::Off => {}
            Track::Custom(id) => {
                self.custom_track_seconds.insert(id.clone(), clamped);
            }
            other => {
                if let Some(i) = other.index() {
                    self.track_seconds[i] = clamped;
                }
            }
        }
    }
    pub fn idle_move_enabled(&self, id: &str) -> bool {
        !self.disabled_idle_moves.iter().any(|x| x == id)
    }
    pub fn set_idle_move_enabled(&mut self, id: &str, enabled: bool) {
        let key = id.trim().to_ascii_lowercase();
        self.disabled_idle_moves.retain(|x| x != &key);
        if !enabled && !key.is_empty() {
            self.disabled_idle_moves.push(key);
            self.disabled_idle_moves.sort();
            self.disabled_idle_moves.dedup();
        }
    }
    pub fn toggle_idle_move(&mut self, id: &str) {
        let next = !self.idle_move_enabled(id);
        self.set_idle_move_enabled(id, next);
    }
    /// Consume the retired character's keys once, keeping each existing Midnight override.
    fn migrate_santa(&mut self) -> bool {
        let selected = self.selected == "santa";
        let outfit = self.outfits.remove("santa");
        let coat = self.coats.remove("santa");
        if !selected && outfit.is_none() && coat.is_none() {
            return false;
        }
        if selected {
            self.selected = "midnight".into();
        }
        self.outfits.entry("midnight").or_insert_with(|| {
            outfit.unwrap_or_else(|| {
                serde_json::json!({
                    "schema_version": 1,
                    "head": {"item": "santa-hat", "colors": ["D8392F"]}
                })
            })
        });
        if let Some(coat) = coat {
            self.coats.entry("midnight".into()).or_insert(coat);
        }
        true
    }

    fn normalize(&mut self) {
        for i in 0..self.hotkeys.len() {
            if self.hotkeys[i].is_some_and(|k| !k.valid() || self.hotkeys[..i].contains(&Some(k))) {
                self.hotkeys[i] = None;
            }
        }
        fn bounded(x: f64, min: f64, max: f64, default: f64) -> f64 {
            if x.is_nan() {
                default
            } else {
                x.clamp(min, max)
            }
        }
        self.sleep_wait = (bounded(self.sleep_wait, 0., 5., 2.5) * 2.).round() / 2.;
        self.fall_wait = (bounded(self.fall_wait, 0., 5., 1.5) * 2.).round() / 2.;
        self.chase_limit = match bounded(self.chase_limit, 1200., 2400., 1600.) {
            x if x < 1400. => 1200.,
            x if x < 2000. => 1600.,
            _ => 2400.,
        };
        self.size = bounded(self.size, 36., MAX_SIZE, 72.);
        self.opacity = bounded(self.opacity, 0.3, 1., 1.);
        self.sound_volume = bounded(self.sound_volume, 0.05, 1., 0.5);
        self.outline_width = (bounded(self.outline_width, 0., 2., 1.) * 100.).round() / 100.;
        self.outline_color = self.outline_hex().map(|n| format!("{n:06X}"));
        self.coats = normalize_coats(&self.coats);
        if self.selected == "frog" || self.selected.trim().is_empty() {
            self.selected = "midnight".into();
        }
        self.character_category = normalize_character_category(&self.character_category);
        self.disabled_idle_moves = normalize_disabled_idle_moves(&self.disabled_idle_moves);
        if self.follow_speed <= 0. || !self.drag_speed().is_finite() {
            self.follow_speed = 24.;
        } else {
            self.follow_speed = self.follow_speed.clamp(1., 120.);
        }
    }
}

fn deserialize_outline_color<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(Settings::parse_outline_hex)
        .map(|n| format!("{n:06X}")))
}

fn normalize_coats(
    raw: &BTreeMap<String, BTreeMap<String, String>>,
) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (id, slots) in raw {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        let mut clean = BTreeMap::new();
        for (slot, hex) in slots {
            let slot = slot.trim().to_ascii_lowercase();
            if slot.is_empty() {
                continue;
            }
            if let Some(n) = Settings::parse_outline_hex(hex) {
                clean.insert(slot, format!("{n:06X}"));
            }
        }
        if !clean.is_empty() {
            out.insert(id.to_owned(), clean);
        }
    }
    out
}

fn deserialize_coats<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let Some(root) = value.as_object() else {
        return Ok(BTreeMap::new());
    };
    let mut out = BTreeMap::new();
    for (id, entry) in root {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        let Some(slots) = entry.as_object() else {
            continue;
        };
        let mut clean = BTreeMap::new();
        for (slot, color) in slots {
            let slot = slot.trim().to_ascii_lowercase();
            if slot.is_empty() {
                continue;
            }
            if let Some(n) = color.as_str().and_then(Settings::parse_outline_hex) {
                clean.insert(slot, format!("{n:06X}"));
            }
        }
        if !clean.is_empty() {
            out.insert(id.to_owned(), clean);
        }
    }
    Ok(out)
}

fn default_character_category() -> String {
    "all".into()
}

fn normalize_character_category(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cat" => "cat".into(),
        "dog" => "dog".into(),
        "other" => "other".into(),
        "duck" => "duck".into(),
        "custom" => "custom".into(),
        _ => "all".into(),
    }
}

fn deserialize_character_category<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .map(normalize_character_category)
        .unwrap_or_else(default_character_category))
}

fn normalize_disabled_idle_moves(items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = items
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn deserialize_disabled_idle_moves<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let Some(arr) = value.as_array() else {
        return Ok(Vec::new());
    };
    let raw: Vec<String> = arr.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    Ok(normalize_disabled_idle_moves(&raw))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Character {
    pub id: String,
    pub name: String,
    pub content: Value,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

const SETTINGS: &str = "settings.json";
const CHARACTERS: &str = "characters.json";

fn write_json(dir: &Path, file: &str, data: &impl Serialize) -> io::Result<()> {
    let mut tmp = NamedTempFile::new_in(dir)?;
    let bytes = serde_json::to_vec_pretty(data)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dir.join(file))?;
    Ok(())
}

fn read_local(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    fs::read(path)
}

fn load<T: Default + DeserializeOwned + Serialize>(dir: &Path, file: &str) -> io::Result<T> {
    let path = dir.join(file);
    let bytes = match read_local(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        result => result?,
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(value),
        Err(_) => {
            let mut backup = tempfile::Builder::new()
                .prefix(file)
                .suffix(".bak")
                .tempfile_in(dir)?;
            backup.write_all(&bytes)?;
            backup.as_file().sync_all()?;
            backup.keep()?;
            let value = T::default();
            write_json(dir, file, &value)?;
            Ok(value)
        }
    }
}

enum Change {
    Settings(Box<Settings>),
    Characters(Vec<Character>),
    Flush(Sender<io::Result<()>>),
}

const DEBOUNCE: Duration = Duration::from_millis(400);
const RETRY_MIN: Duration = Duration::from_millis(100);
const RETRY_MAX: Duration = Duration::from_secs(5);

fn writer(dir: PathBuf, rx: Receiver<Change>) {
    let mut settings = None;
    let mut characters = None;
    let mut wait: Option<Duration> = None;
    let mut retry = RETRY_MIN;
    loop {
        let event = match wait {
            Some(delay) => rx.recv_timeout(delay),
            None => rx.recv().map_err(Into::into),
        };
        let reply = match event {
            Ok(Change::Settings(s)) => {
                settings = Some(s);
                wait = Some(DEBOUNCE);
                retry = RETRY_MIN;
                continue;
            }
            Ok(Change::Characters(c)) => {
                characters = Some(c);
                wait = Some(DEBOUNCE);
                retry = RETRY_MIN;
                continue;
            }
            Ok(Change::Flush(reply)) => Some(reply),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => None,
        };
        // Keep failed snapshots and retry with backoff until saved or replaced.
        fn save<T: Serialize>(dir: &Path, file: &str, pending: &mut Option<T>) -> io::Result<()> {
            if let Some(data) = pending.as_ref() {
                write_json(dir, file, data)?;
                *pending = None;
            }
            Ok(())
        }
        let result =
            save(&dir, SETTINGS, &mut settings).and(save(&dir, CHARACTERS, &mut characters));
        if settings.is_some() || characters.is_some() {
            wait = Some(retry);
            retry = (retry * 2).min(RETRY_MAX);
        } else {
            wait = None;
            retry = RETRY_MIN;
        }
        if let Some(reply) = reply {
            let _ = reply.send(result);
        }
    }
}

pub struct Store {
    dir: PathBuf,
    settings: Settings,
    characters: Vec<Character>,
    tx: Sender<Change>,
}

impl Store {
    pub fn open(dir: impl AsRef<Path>) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let dir = dir.as_ref().canonicalize()?;
        let mut settings: Settings = load(&dir, SETTINGS)?;
        settings.normalize();
        if settings.migrate_santa() {
            write_json(&dir, SETTINGS, &settings)?;
        }
        let characters = load(&dir, CHARACTERS)?;
        let (tx, rx) = mpsc::channel();
        let root = dir.clone();
        thread::Builder::new().spawn(move || writer(root, rx))?;
        Ok(Self {
            dir,
            settings,
            characters,
            tx,
        })
    }
    pub fn settings(&self) -> &Settings {
        &self.settings
    }
    fn send(&self, msg: Change) -> io::Result<()> {
        self.tx.send(msg).map_err(|_| ErrorKind::BrokenPipe.into())
    }
    pub fn update(&mut self, edit: impl FnOnce(&mut Settings)) -> io::Result<()> {
        edit(&mut self.settings);
        self.settings.normalize();
        self.send(Change::Settings(Box::new(self.settings.clone())))
    }
    pub fn flush(&self) -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        self.send(Change::Flush(tx))?;
        rx.recv().map_err(|_| ErrorKind::BrokenPipe)?
    }
    pub fn characters(&self) -> &[Character] {
        &self.characters
    }
    fn index(&self, id: &str) -> io::Result<usize> {
        self.characters
            .iter()
            .position(|c| c.id == id)
            .ok_or(ErrorKind::NotFound.into())
    }
    fn check_name(&self, name: &str, except: Option<&str>) -> io::Result<()> {
        if name.trim().is_empty() || name.contains(['/', '\\', ':']) || matches!(name, "." | "..") {
            return Err(ErrorKind::InvalidInput.into());
        }
        if self
            .characters
            .iter()
            .any(|c| Some(c.id.as_str()) != except && c.name == name)
        {
            return Err(ErrorKind::AlreadyExists.into());
        }
        Ok(())
    }
    fn changed(&self) -> io::Result<()> {
        self.send(Change::Characters(self.characters.clone()))
    }
    pub fn add(&mut self, name: &str, content: Value) -> io::Result<String> {
        self.check_name(name, None)?;
        let id = Uuid::new_v4().to_string();
        self.characters.push(Character {
            id: id.clone(),
            name: name.into(),
            content,
            extra: Map::new(),
        });
        self.changed()?;
        Ok(id)
    }
    pub fn duplicate(&mut self, id: &str, name: &str) -> io::Result<String> {
        self.add(name, self.characters[self.index(id)?].content.clone())
    }
    pub fn rename(&mut self, id: &str, name: &str) -> io::Result<()> {
        let i = self.index(id)?;
        self.check_name(name, Some(id))?;
        self.characters[i].name = name.into();
        self.changed()
    }
    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        let i = self.index(id)?;
        self.characters.remove(i);
        if self.settings.selected == id {
            self.update(|s| s.selected = Settings::default().selected)?;
        }
        self.changed()
    }

    /// Only pass an explicit user selection here. Persist the returned key
    /// in the opaque character content. Copies may share the same image.
    pub fn import_image(&self, source: impl AsRef<Path>) -> io::Result<String> {
        let mut input = fs::File::open(source)?;
        let mut tmp = NamedTempFile::new_in(&self.dir)?;
        io::copy(&mut input, &mut tmp)?;
        tmp.as_file().sync_all()?;
        let key = Uuid::new_v4().to_string();
        tmp.persist_noclobber(self.dir.join(&key))?;
        Ok(key)
    }
    pub fn image(&self, key: &str) -> io::Result<Vec<u8>> {
        let id = key.parse::<Uuid>().map_err(|_| ErrorKind::InvalidInput)?;
        read_local(&self.dir.join(id.to_string()))
    }
}
impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}
